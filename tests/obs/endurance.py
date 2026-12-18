"""Measure an isolated synthetic OBS multistream session on Linux.

Run via tests/obs/run.sh endurance PLUGIN --seconds 28800 --record.
Use the loopback-only launcher without xvfb-run. This script creates its own
Xvfb and D-Bus. An active run emits JSON lines to stdout. Signal the monitor PID
in a progress row with SIGTERM to abort the test and reap its children.
It requires FFmpeg, OpenSSL, prlimit, nvidia-smi and OBS 33 with NVENC.
"""

from __future__ import annotations
import argparse
import contextlib
from collections import deque
from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import runpy
import shutil
import signal
import socket
import subprocess
import io
import threading
import tempfile
import time
from unittest.mock import patch

from joins import JOIN_ID, DockControl, JoinProbe, join_target
from load import stage
from pressure import Peer
from loopback import Session, fixture, targets, validate_audio, wait_for, xdo
from rtmps import RTMPSRelay, TestCA, obs_pid
from endurance_metrics import Progress, Telemetry, sample_process


def emit(event, **data):
    print(json.dumps({"event": event, **data}, ensure_ascii=False, separators=(",", ":")), flush=True)


def validate_snapshot(snapshot, generation, *, with_joins=False):
    if (snapshot["epoch"], snapshot["serial"]) != generation:
        raise RuntimeError("OBS profile or broadcast generation changed")
    rows = snapshot["rows"]
    expected = ["local-0", "local-1", "local-2"] + ([JOIN_ID] if with_joins else [])
    if not snapshot["main_live"] or [row["id"] for row in rows] != expected:
        raise RuntimeError("Main broadcast stopped or destination set changed")
    for row in rows[:3]:
        if row["state"] != "live":
            raise RuntimeError(f"{row['id']} left Live state: {row['state']}")
    return rows[:3]


class MonitoredSession(Session):
    """Consume the fixture helper's report stream without an append-only disk log."""

    def __enter__(self):
        path = self.module / "reports"
        os.mkfifo(path, mode=0o600)
        self.fifo = os.open(path, os.O_RDONLY | os.O_NONBLOCK)
        self.events = deque(maxlen=32)
        self.generation = None
        self.snapshots = 0
        self.last_snapshot = 0.0
        self.with_joins = False
        self.expected_join_stop = False
        self.max_gap = 0.0
        self.buffer = b""
        return self

    def __exit__(self, *args):
        os.close(self.fifo)

    def audit_status(self, snapshot):
        # Group::stop revokes outstanding start approvals even on a single-row stop.
        epoch, serial = self.generation
        if (
            self.with_joins
            and self.expected_join_stop
            and snapshot["rows"]
            and snapshot["rows"][-1]["state"] in ("stopping", "idle")
            and snapshot["serial"] == serial + 1
        ):
            validate_snapshot(snapshot, (epoch, serial + 1), with_joins=True)
            self.generation = (epoch, serial + 1)
            self.expected_join_stop = False
            return
        validate_snapshot(snapshot, self.generation, with_joins=self.with_joins)

    def poll(self):
        if self.process.poll() is not None:
            raise RuntimeError(f"OBS exited early: {self.process.returncode}")
        while True:
            try:
                raw = os.read(self.fifo, 65536)
            except BlockingIOError:
                break
            if not raw:
                break
            self.buffer += raw
            while b"\n" in self.buffer:
                frame, self.buffer = self.buffer.split(b"\n", 1)
                payload = json.loads(frame)["payload"]
                if "status" not in payload:
                    self.events.append(payload)
                    continue
                self.last = payload["status"]
                now = time.monotonic()
                if self.generation:
                    self.audit_status(self.last)
                    self.max_gap = max(self.max_gap, now - self.last_snapshot)
                self.last_snapshot = now
                self.snapshots += 1
            if len(self.buffer) > 131072:
                raise RuntimeError("Companion exceeded the report limit")
        return self.last


class Receiver:
    """Stream copy to a four-file ring, independently bounded per file."""

    def __init__(self, home, name, source, width, track, *, encrypted=False):
        self.encrypted = encrypted
        self.name = name
        self.folder = home / name
        self.folder.mkdir()
        self.source = source
        self.width = width
        self.track = track
        self.progress = Progress()
        self.process = None

    def start(self, args, *, segment_seconds=4):
        command = [
            "prlimit",
            "--fsize=16777216:16777216",
            "--",
            "ffmpeg",
            "-nostdin",
            "-y",
            "-nostats",
            "-v",
            "error",
            "-stats_period",
            "1",
            "-progress",
            "pipe:1",
            *args,
            "-map",
            "0:v:0",
            "-map",
            "0:a:0",
            "-c",
            "copy",
            "-f",
            "segment",
            "-segment_time",
            str(segment_seconds),
            "-segment_wrap",
            "4",
            "-reset_timestamps",
            "1",
            "-segment_format",
            "matroska",
            str(self.folder / "sample-%d.mkv"),
        ]
        process = subprocess.Popen(
            command, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL
        )
        os.set_blocking(process.stdout.fileno(), False)
        self.process = process

    def __enter__(self):
        if self.name != "rtmps":
            self.start(
                [
                    "-i",
                    self.source
                    + "?mode=listener&latency=120000"
                    + (
                        "&passphrase=synthetic-passphrase&enforced_encryption=1"
                        if self.encrypted
                        else ""
                    ),
                ]
                if self.name == "srt"
                else ["-listen", "1", "-i", self.source + "/test"]
            )
        return self

    def __exit__(self, *args):
        if self.process is not None:
            if self.process.poll() is None:
                self.process.kill()
            self.process.wait(timeout=6)
            self.process.stdout.close()

    def poll(self, now):
        if self.process is None or self.process.poll() is not None:
            raise RuntimeError(f"{self.name} receiver is not running")
        while data := self.process.stdout.read(65536):
            self.progress.feed(data, now)
        self.progress.check(now, timeout=10)

    def report(self):
        return dict(
            frames=self.progress.frame,
            media_s=round(self.progress.media_us / 1e6, 3),
            samples=self.progress.reports,
            max_lag_s=round(self.progress.max_lag, 3),
        )


class RingRelay(RTMPSRelay):
    def __init__(self, ca, receiver):
        self.receiver = receiver
        super().__init__(ca, receiver.folder / "unused.flv")

    def _capture(self, tls):
        with socket.socket() as probe:
            probe.bind(("127.0.0.1", 0))
            port = probe.getsockname()[1]
        self.receiver.start(["-listen", "1", "-i", f"rtmp://127.0.0.1:{port}/live/test"])
        process = self.receiver.process
        with self._connect(port, process) as upstream:
            self._forward(tls, upstream)
        self.receiver_status = process.wait(timeout=5)
        if self.receiver_status:
            raise RuntimeError("TLS stream receiver failed")


def sealed_segment(directory, pid):
    # Matroska close and the next open can share a timestamp on tmpfs, especially on wrap.
    # Use the receiver's active descriptor as the cursor, not the most recently modified path.
    for descriptor in Path(f"/proc/{pid}/fd").iterdir():
        try:
            path = descriptor.readlink()
        except FileNotFoundError:
            continue
        if path.parent == directory and path.match("sample-?.mkv"):
            index = int(path.stem.removeprefix("sample-"))
            previous = directory / f"sample-{(index - 1) % 4}.mkv"
            if previous.is_file() and previous.stat().st_size:
                return previous
    return None


def decode_av(path):
    # Require both streams to produce frames, including the short final recording after Stop.
    result = subprocess.run(
        [
            "ffmpeg",
            "-nostdin",
            "-v",
            "error",
            "-xerror",
            "-err_detect",
            "explode",
            "-abort_on",
            "empty_output_stream",
            "-threads",
            "1",
            "-filter_threads",
            "1",
            "-i",
            str(path),
            "-map",
            "0:v:0",
            "-map",
            "0:a:0",
            "-f",
            "null",
            "-",
        ],
        capture_output=True,
        timeout=12,
    )
    # Some Matroska demuxer errors are logged even when FFmpeg exits successfully.
    if result.returncode or result.stderr.strip():
        raise RuntimeError(
            f"Failed to decode {path.name}: {result.stderr[:256].decode(errors='replace')}"
        )
    return path


def verify_clip(path, width, track):
    decode_av(path)
    directory = path.parent
    data = json.loads(
        subprocess.check_output(
            [
                "ffprobe",
                "-v",
                "error",
                "-show_entries",
                "stream=codec_name,width,height,nb_read_packets:format=duration,size",
                "-count_packets",
                "-of",
                "json",
                str(path),
            ],
            timeout=10,
        )
    )
    tracks = {item["codec_name"]: item for item in data["streams"]}
    duration = float(data["format"]["duration"])
    if set(tracks) != {"h264", "aac"} or duration < 2.5:
        raise RuntimeError(f"{directory.name}: invalid media format or duration")
    video = tracks["h264"]
    if (video["width"], video["height"]) != (width, width * 9 // 16):
        raise RuntimeError(f"{directory.name}: wrong resolution")
    frames = int(video["nb_read_packets"])
    if frames < 25 * duration or int(tracks["aac"]["nb_read_packets"]) < 30 * duration:
        raise RuntimeError(f"{directory.name}: insufficient video or audio packets")
    with contextlib.redirect_stdout(io.StringIO()):
        validate_audio(path, track)
    return dict(
        resolution=f"{width}x{video['height']}",
        h264_frames=frames,
        aac_packets=int(tracks["aac"]["nb_read_packets"]),
        tone_hz=440 * track,
        clip_kbps=round(int(data["format"]["size"]) * 8 / duration / 1000),
    )


def configure_recording(home, profile, folder):
    # Match OBS's own stream encoder instead of allocating another hardware session.
    folder.mkdir()
    for filename in ("user.ini", "global.ini"):
        config = home / ".config/obs-studio" / filename
        with config.open("a") as out:
            out.write("RecordWhenStreaming=true\nKeepRecordingWhenStreamStops=false\n")
    with (profile / "basic.ini").open("a") as out:
        out.write(f"""[Output]
Mode=Advanced
[AdvOut]
ApplyServiceSettings=false
Encoder=obs_nvenc_h264_tex
AudioEncoder=ffmpeg_aac
Track1Bitrate=128
TrackIndex=1
RecType=Standard
RecEncoder=none
RecAudioEncoder=none
RecFilePath={folder}
RecFormat2=mkv
RecTracks=1
RecSplitFile=true
RecSplitFileType=Size
RecSplitFileSize=4
""")
    (profile / "streamEncoder.json").write_text(
        json.dumps(
            {
                "bitrate": 3000,
                "rate_control": "cbr",
                "keyint_sec": 1,
                "bf": 0,
                "lookahead": False,
                "preset": "p4",
                "multipass": "disabled",
            }
        )
    )


class RecordingAudit:
    """Verify every OBS recording before retiring it from the bounded test directory."""

    def __init__(self, folder, worker):
        self.folder = folder
        self.worker = worker
        self.pending = None
        self.decoded = 0

    def collect(self):
        # Only the monitoring thread removes files, so storage accounting sees a stable set.
        self.pending.result().unlink()
        self.pending = None
        self.decoded += 1

    def poll(self):
        if self.pending and self.pending.done():
            self.collect()
        clips = sorted(self.folder.glob("*.mkv"))
        if len(clips) > 6 or any(p.stat().st_size > 12 * 1024 * 1024 for p in clips):
            raise RuntimeError("OBS recording split or verification fell behind")
        # Leave the active file and the three latest segments available for sampling.
        if len(clips) > 4 and self.pending is None:
            self.pending = self.worker.submit(decode_av, clips[0])
        return clips[-1] if len(clips) >= 2 else None

    def finish(self):
        # The caller waits for the OBS recording stop and process exit before reading the tail.
        if self.pending:
            self.collect()
        for path in sorted(self.folder.glob("*.mkv")):
            decode_av(path)
            self.decoded += 1
        return self.decoded


def nvenc_sessions(pid, expected):
    # Stop before the next report. Repeated rows would combine sessions from different times.
    with subprocess.Popen(
        ["stdbuf", "-oL", "nvidia-smi", "encodersessions", "-l", "5"],
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        stdin=subprocess.DEVNULL,
    ) as status:
        try:
            stdout, _ = status.communicate(timeout=1.5)
            if status.returncode != 0:
                raise RuntimeError("The NVENC session query failed")
        except subprocess.TimeoutExpired:
            status.kill()
            stdout, _ = status.communicate(timeout=3)

    if not stdout.isascii() or not stdout.endswith(b"\n"):
        raise RuntimeError("Empty or incomplete NVENC session query")
    rows = [line.split() for line in stdout.decode("ascii").splitlines() if line.strip()]
    if rows[:2] != [
        "# GPU Session Process Codec H V Average Average".split(),
        "# Idx Id Id Type Res Res FPS Latency(us)".split(),
    ]:
        raise RuntimeError("Missing or unsupported NVENC session header")

    # Cross-check every GPU so cutting the stream exactly at a line boundary cannot hide a row.
    counts = subprocess.check_output(
        ["nvidia-smi", "--query-gpu=index,encoder.stats.sessionCount", "--format=csv,noheader,nounits"],
        timeout=4,
    )
    totals = {}
    for line in counts.splitlines():
        index, _, count = (value.strip() for value in line.partition(b","))
        if not index.isdigit() or not count.isdigit() or index.decode() in totals:
            raise RuntimeError("Invalid NVENC session count")
        totals[index.decode()] = int(count)

    devices = {}
    sessions = {}
    for row in rows[2:]:
        if len(row) != 8 or not row[0].isdecimal():
            raise RuntimeError("Incomplete NVENC session row")
        gpu, session, process = row[:3]
        if row[1:] == ["-"] * 7:
            if gpu in devices:
                raise RuntimeError("Repeated NVENC device row")
            devices[gpu] = set()
            continue
        if not all(v.isdecimal() for v in (session, process, row[4], row[5])) or any(
            v != "-" and not v.isdecimal() for v in row[6:]
        ):
            raise RuntimeError("Invalid NVENC session data")
        if gpu in devices and (not devices[gpu] or session in devices[gpu]):
            raise RuntimeError("Repeated NVENC session row")
        devices.setdefault(gpu, set()).add(session)
        if process == str(pid):
            sessions[gpu, session] = row[3:6]
    if not totals or totals != {gpu: len(ids) for gpu, ids in devices.items()}:
        raise RuntimeError("NVENC session report disagrees with device totals")
    if len(sessions) != expected or not all(row[0] == "H.264" for row in sessions.values()):
        raise RuntimeError(f"Expected {expected} OBS NVENC H.264 sessions, got {sessions}")
    return sessions


def sample_nvenc(pid, expected):
    return list(nvenc_sessions(pid, expected).values())


def desktop(home):
    return runpy.run_path(str(Path(__file__).with_name("native-settings.py")))["desktop"](home)


def helper_pid(pid, module):
    expected = os.fsencode(str(module / "obs-multistream-settings"))
    for path in Path(f"/proc/{pid}/task").glob("*/children"):
        try:
            for child in path.read_text().split():
                if expected in Path(f"/proc/{child}/cmdline").read_bytes().split(b"\0"):
                    return int(child)
        except FileNotFoundError:
            continue
    raise RuntimeError("Test companion not found")


class EncoderLog:
    """Consume verbose OBS output continuously while retaining only aggregate counts."""

    def __init__(self, output):
        self.created = 0
        self.destroyed = 0
        self.audio_created = 0
        self.audio_destroyed = 0
        self.outputs_created = 0
        self.outputs_destroyed = 0
        self.stream_stopped = threading.Event()
        self.record_stopped = threading.Event()
        self.worker = threading.Thread(target=self.drain, args=(output,), daemon=True)
        self.worker.start()

    def drain(self, output):
        while line := output.readline(16384):
            if b"==== Streaming Stop" in line:
                self.stream_stopped.set()
            if b"==== Recording Stop" in line:
                self.record_stopped.set()
            if b"encoder 'oms-v-" in line:
                self.created += int(b"created" in line)
                self.destroyed += int(b"destroyed" in line)
            elif b"encoder 'oms-a-" in line:
                self.audio_created += int(b"created" in line)
                self.audio_destroyed += int(b"destroyed" in line)
            elif b"output 'oms-output-" in line:
                self.outputs_created += int(b"created" in line)
                self.outputs_destroyed += int(b"destroyed" in line)

    def outputs_stopped(self, recording):
        return self.stream_stopped.is_set() and (not recording or self.record_stopped.is_set())

    def check(self, expected, *, audio=None, outputs=None):
        self.worker.join(timeout=5)
        expected_audio = expected if audio is None else audio
        video_ok = self.created == expected and self.destroyed == expected
        audio_ok = self.audio_created == self.audio_destroyed == expected_audio
        outputs_ok = self.outputs_created == self.outputs_destroyed and (
            outputs is None or self.outputs_created == outputs
        )
        if self.worker.is_alive() or not (video_ok and audio_ok and outputs_ok):
            expected_outputs = "balanced" if outputs is None else str(outputs)
            raise RuntimeError(
                "Encoder lifecycle mismatch: "
                f"video {self.created} created/{self.destroyed} destroyed (expected {expected}), "
                f"audio {self.audio_created} created/{self.audio_destroyed} destroyed (expected {expected_audio}), "
                f"outputs {self.outputs_created} created/{self.outputs_destroyed} destroyed (expected {expected_outputs})"
                + (", drain thread still alive" if self.worker.is_alive() else "")
            )


def capture_samples(destination, receivers, recording):
    # Freeze bounded copies before the four-slot rings wrap. Decode after OBS exits to avoid
    # attributing test-only CPU spikes and delayed progress reads to the running plugin.
    destination.mkdir()
    clips = []
    for rx in receivers:
        closed = wait_for(
            lambda: sealed_segment(rx.folder, rx.process.pid), "No sealed segment in " + rx.name, 3
        )
        path = destination / (rx.name + ".mkv")
        shutil.copyfile(closed, path)
        clips.append((path, rx.width, rx.track))
    if recording:
        completed = sorted(recording.folder.glob("*.mkv"))[-2]
        path = destination / "obs_recording.mkv"
        shutil.copyfile(completed, path)
        clips.append((path, 1280, 1))
    return clips


def monitor(session, receivers, relay, recording, seconds, period, expected_nvenc, probe=None):
    pid = obs_pid(session.process)
    wait_for(lambda: all(rx.process is not None for rx in receivers), "Missing receiver", 5)
    pids = {"obs": pid, "helper": helper_pid(pid, session.module), "monitor": os.getpid()}
    pids.update({rx.name: rx.process.pid for rx in receivers})
    telemetry = Telemetry(pids)
    started = time.monotonic()
    last_status = started
    next_sample = started
    next_report = started
    windows = telemetry.windows
    first_clips = None
    last_recording = None
    rotation_at = started
    rotations = 0
    session.with_joins = probe is not None
    session.generation = (session.last["epoch"], session.last["serial"])
    session.max_gap = 0
    initial_sessions = nvenc_sessions(pid, expected_nvenc)
    emit("live", generation=session.generation, seconds=seconds, nvenc=list(initial_sessions.values()))
    while True:
        now = time.monotonic()
        elapsed = now - started
        snapshot = session.poll()
        steady = validate_snapshot(snapshot, session.generation, with_joins=session.with_joins)
        if probe:
            prior = probe.completed
            probe.tick(snapshot["rows"][-1], elapsed, seconds - elapsed)
            if probe.completed != prior:
                emit("join_recovered", elapsed=round(elapsed, 2), **probe.finish())
        if all((row["kbps"] or 0) > 0 for row in steady):
            last_status = now
        if now - session.last_snapshot > 8 or now - last_status > 12:
            raise RuntimeError("Companion, output or media counters stalled")
        if not relay.published or relay.plaintext or relay.attempts != 1 or relay.closed.is_set():
            raise RuntimeError("TLS receiver disconnected or failed verification")
        for rx in receivers:
            rx.poll(now)
            if rx.progress.max_lag > 5:
                raise RuntimeError(f"{rx.name} media lag exceeds five seconds")
        if any((row["drops"] or 0) > 0 for row in snapshot["rows"]):
            raise RuntimeError("Unexpected loopback frame drops")
        if recording is not None:
            newest = recording.poll()
            if newest and last_recording != newest:
                rotation_at = now
                last_recording = newest
                rotations += 1
            if now - rotation_at > 30:
                raise RuntimeError("OBS recording failed to rotate")
        if elapsed >= windows.next_at:
            windows.add(elapsed, sample_process(pid))
        if now >= next_sample or now >= next_report or elapsed >= seconds:
            metrics = telemetry.sample(now)
            stored = sum(p.stat().st_size for p in session.home.rglob("*") if p.is_file())
            if stored > 384 * 1024 * 1024:
                raise RuntimeError("Scratch file budget exceeded")
            next_sample = now + min(30, period)
            if now >= next_report or elapsed >= seconds:
                emit(
                    "progress",
                    elapsed=round(elapsed, 2),
                    snapshots=session.snapshots,
                    status_gap_s=round(session.max_gap, 3),
                    generation=session.generation,
                    storage_mib=round(stored / 2**20, 2),
                    kbps=[r["kbps"] for r in snapshot["rows"]],
                    drops=[r["drops"] for r in snapshot["rows"]],
                    receivers={rx.name: rx.report() for rx in receivers},
                    processes=metrics,
                    obs_peak_kib=telemetry.peak_rss,
                    obs_peak_fds=telemetry.peak_fds,
                    recording_rotations=rotations,
                    obs_median_change=windows.delta(),
                )
                next_report = now + period
        if not first_clips and elapsed >= 10 and (recording is None or last_recording is not None):
            first_clips = capture_samples(session.home / "early", receivers, recording)
        if elapsed >= seconds:
            break
        time.sleep(min(0.25, seconds - elapsed))
    if not first_clips:
        raise RuntimeError("Missing initial media sample")
    late = capture_samples(session.home / "late", receivers, recording)
    final_sessions = nvenc_sessions(pid, expected_nvenc)
    if final_sessions != initial_sessions:
        raise RuntimeError("NVENC sessions changed during the endurance test")
    emit("end_live", nvenc=list(final_sessions.values()), obs_median_change=windows.delta())
    windows.check()
    if probe:
        emit("joins_observed", **probe.finish())
    session.generation = None
    return first_clips, late


def configure_destinations(*, encrypted, reuse_main):
    items = targets(["rtmp", "rtmps", "srt"])
    for target in items[:2]:
        target.update(control="linked", auto_start=True)
        if reuse_main:
            target["encoding"]["encoder"] = "main"
    if encrypted:
        items[2].update(srt_encrypted=True, allow_plaintext=False)
    return items


def run(plugin, seconds, period, record, encrypted, reuse_main, join_interval=None, captures=None):
    if not __debug__:
        raise RuntimeError("This integration test requires assertions")
    if {name for _, name in socket.if_nameindex()} != {"lo"}:
        raise RuntimeError("Run in a private loopback-only network namespace")
    with contextlib.ExitStack() as stack:
        home = Path(stack.enter_context(tempfile.TemporaryDirectory(prefix="oms-endurance-")))
        module, profile = stage(home, plugin)
        helper = module / "obs-multistream-settings"
        shutil.copy(Path(__file__).with_name("companion.py"), helper)
        helper.chmod(0o700)
        (module / "commands").mkdir()
        env = stack.enter_context(desktop(home))
        ca = TestCA(home / "test-ca")
        args = ca.wrap(
            [
                "prlimit",
                "--fsize=67108864:67108864",
                "--",
                "/usr/bin/obs",
                "--multi",
                "--disable-updater",
                "--disable-missing-files-check",
                "--verbose",
            ],
            home,
        )
        stack.enter_context(patch.dict(os.environ, env, clear=True))
        fixture(home)
        items = configure_destinations(encrypted=encrypted, reuse_main=reuse_main)
        primary = targets(["rtmp"])[0]["endpoint"]
        (profile / "service.json").write_text(
            json.dumps({"type": "rtmp_custom", "settings": {"server": primary, "key": "test"}})
        )
        recording = home / "recording" if record else None
        if record:
            configure_recording(home, profile, recording)
            recording = RecordingAudit(
                recording, stack.enter_context(ThreadPoolExecutor(max_workers=1))
            )
        else:
            with (profile / "basic.ini").open("a") as out:
                out.write(
                    "[Output]\nMode=Simple\n[SimpleOutput]\nStreamEncoder=nvenc\nVBitrate=3000\nABitrate=128\n"
                )
        receivers = [stack.enter_context(Receiver(home, "main", primary, 1280, 1))]
        receivers.extend(
            stack.enter_context(
                Receiver(
                    home,
                    item["protocol"],
                    item["endpoint"],
                    item["encoding"]["width"],
                    item["encoding"]["track"],
                    encrypted=item["protocol"] == "srt" and encrypted,
                )
            )
            for item in items
        )
        relay = stack.enter_context(RingRelay(ca, receivers[2]))
        items[1]["endpoint"] = relay.server
        if join_interval:
            peer = stack.enter_context(Peer(home, "late-join"))
            items.append(join_target(items[0], peer.server))
        obs = stack.enter_context(
            subprocess.Popen(
                args,
                env=env,
                stdout=subprocess.PIPE,
                stderr=subprocess.STDOUT,
                stdin=subprocess.DEVNULL,
                start_new_session=True,
            )
        )

        def terminate():
            if obs.poll() is None:
                with contextlib.suppress(ProcessLookupError):
                    os.killpg(obs.pid, signal.SIGKILL)
                obs.wait(timeout=8)

        stack.callback(terminate)
        encoder_log = EncoderLog(obs.stdout)
        client = stack.enter_context(MonitoredSession(home, module, obs))
        try:
            client.open_settings()
            client.save(items)
            for target in items:
                if target["protocol"] == "srt" and not encrypted:
                    continue
                client.enter_key(target)
            client.command({"start": [items[2]["id"]]})
            client.wait_live(1)
            if client.last["main_live"]:
                raise RuntimeError("Independent test started OBS main")

            def toggle():
                xdo(
                    "windowfocus",
                    client.window,
                    "mousemove",
                    "--window",
                    client.window,
                    "1178",
                    "716",
                    "click",
                    "1",
                )

            toggle()
            wait_for(lambda: client.poll()["main_live"], "Main output did not activate")
            client.wait_live(3)
            probe = None
            if join_interval:
                stop = DockControl(client, captures)
                probe = JoinProbe(client, peer, items[-1], interval=join_interval, stop=stop)
            samples = monitor(
                client, receivers, relay, recording, seconds, period, 2 if reuse_main else 3, probe
            )
            relay.expect_stop()
            toggle()
            wait_for(lambda: not client.poll()["main_live"], "Main output did not stop")
            wait_for(
                lambda: all(r["state"] == "idle" for r in client.poll()["rows"][:2]),
                "Linked outputs did not stop",
            )
            client.wait_live(1)
            if client.last["rows"][2]["state"] != "live":
                raise RuntimeError("SRT did not survive main stop")
            # STREAMING_STOPPING retires linked outputs while OBS is still finalizing the
            # recording. Opening Tools too early lets that UI transition dismiss the menu.
            wait_for(lambda: encoder_log.outputs_stopped(record), "OBS did not finish stopping", 18)
            last_samples = client.snapshots
            wait_for(
                lambda: client.poll()["rows"][2]["state"] == "live"
                and client.snapshots >= last_samples + 2,
                "Independent SRT stopped before the next two status reports",
                6,
            )
            serial = client.last["serial"]
            emit("stop_requested", serial=serial)
            xdo(
                "windowfocus",
                client.window,
                "key",
                "--clearmodifiers",
                "alt+t",
                "sleep",
                "0.25",
                "key",
                "Up",
                "sleep",
                "0.2",
                "key",
                "Return",
            )
            wait_for(
                lambda: client.poll()["serial"] > serial
                and all(r["state"] == "idle" for r in client.last["rows"]),
                "Plugin outputs did not drain",
            )
            client.command("exit")
            xdo("windowfocus", client.window, "key", "ctrl+q")
            if obs.wait(timeout=20) != 0:
                raise RuntimeError("OBS did not exit cleanly")
            relay.finish()
            for rx in receivers:
                if rx.process.wait(timeout=8) != 0:
                    raise RuntimeError(f"{rx.name} receiver did not exit cleanly")
            expected_outputs = 3 + (probe.peer.published if probe else 0)
            encoder_log.check(1 if reuse_main else 2, outputs=expected_outputs)
            if probe:
                emit(
                    "probe_clips",
                    sample={
                        path.stem: verify_clip(path, width, track)
                        for path, width, track in probe.clips()
                    },
                )
            for label, clips in zip(("first_clips", "last_clips"), samples, strict=True):
                emit(
                    label,
                    sample={path.stem: verify_clip(path, width, track) for path, width, track in clips},
                )
            emit(
                "passed",
                seconds=seconds,
                snapshots=client.snapshots,
                video_encoders=encoder_log.created,
                destroyed=encoder_log.destroyed,
                audio_encoders=encoder_log.audio_created,
                audio_destroyed=encoder_log.audio_destroyed,
                outputs=encoder_log.outputs_created,
                outputs_destroyed=encoder_log.outputs_destroyed,
                recording=record,
                recordings_decoded=recording.finish() if recording else 0,
                encrypted_srt=encrypted,
                reuse_main=reuse_main,
                tls_published=relay.published,
            )
        except BaseException:
            terminate()
            if client.last:
                emit("last_status", serial=client.last["serial"], rows=client.last["rows"])
            raise


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("plugin", type=Path)
    parser.add_argument("--seconds", type=int, default=60)
    parser.add_argument("--report-every", type=int, default=60)
    parser.add_argument("--record", action="store_true")
    parser.add_argument("--srt-encrypted", action="store_true")
    parser.add_argument("--reuse-main", action="store_true")
    parser.add_argument(
        "--join-interval",
        type=int,
        help="Repeat a fourth destination's recovery and individual dock stop at this interval in seconds",
    )
    parser.add_argument(
        "--captures", type=Path, help="Optional path for synthetic dock images inside the test mount"
    )
    args = parser.parse_args()
    if args.join_interval is not None and (args.join_interval < 45 or args.seconds < 60):
        parser.error("Repeated joins require at least 60 seconds and a 45 second interval")
    if args.seconds < 30 or args.report_every <= 0:
        parser.error("Use --seconds >= 30 and a positive reporting interval")

    def interrupted(signum, frame):
        raise InterruptedError("Endurance test interrupted")

    signal.signal(signal.SIGTERM, interrupted)
    run(
        args.plugin.resolve(strict=True),
        args.seconds,
        args.report_every,
        args.record,
        args.srt_encrypted,
        args.reuse_main,
        args.join_interval,
        args.captures,
    )
