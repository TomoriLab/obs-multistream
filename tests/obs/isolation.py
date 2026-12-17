"""ST-01. Preserve one primary and one shared RTMP destination through sequential faults.

Use tests/obs/run.sh isolation PLUGIN [--seconds 300 --blackout 60]
[--protocols rtmp rtmps srt] [--markers]. A single OBS process keeps the primary and all
unaffected destinations running, including recovered destinations. A failed
destination may close before its fault window expires. The monitor still checks
every healthy receiver for the full window. This test checks receiver progress,
wire gaps and decoded clips. With --markers it also compares primary and healthy
source frame IDs and synchronized tones during each failure phase.
"""

import argparse
from contextlib import ExitStack
import json
import os
from pathlib import Path
import resource
import shutil
import socket
import subprocess
import tempfile
import time

import markers
from cycles import finish_process
from endurance import (
    EncoderLog,
    MonitoredSession,
    capture_samples,
    emit,
    sample_nvenc,
    sealed_segment,
    verify_clip,
)
from endurance_metrics import sample_process
from isolation_wires import Bridge, BYTES_PER_SECOND, Continuity, Ring, bind, endpoint
from load import environment, stage
from loopback import fixture, targets, wait_for, xdo
from rtmps import TestCA, obs_pid


class Session(MonitoredSession):
    """Audit every FIFO status before a newer snapshot can replace it."""

    audit = None

    @property
    def last(self):
        return self._snapshot

    @last.setter
    def last(self, snapshot):
        if self.audit is not None:
            self.audit.observe(snapshot)
        self._snapshot = snapshot


def primary(profile, server):
    (profile / "service.json").write_text(
        json.dumps({"type": "rtmp_custom", "settings": {"server": server, "key": "test"}})
    )
    with (profile / "basic.ini").open("a") as out:
        out.write(
            "[Output]\nMode=Advanced\n[AdvOut]\nApplyServiceSettings=false\n"
            "Encoder=obs_nvenc_h264_tex\nAudioEncoder=ffmpeg_aac\nTrack1Bitrate=128\nTrackIndex=1\n"
        )
    (profile / "streamEncoder.json").write_text(
        json.dumps(
            dict(
                bitrate=3000,
                rate_control="cbr",
                keyint_sec=1,
                bf=0,
                lookahead=False,
                preset="p4",
                multipass="disabled",
            )
        )
    )


def toggle_main(client):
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


def report(peer):
    return dict(
        **peer.rx.report(),
        wire_bytes=peer.flow.positive_bytes,
        max_gap_s=round(peer.flow.max_gap, 3),
    )


MARKED_SEGMENT_SECONDS = 10


def paired_clips(first, second):
    """Choose two sealed ring files whose end times differ by less than half a segment."""
    older, newer = sorted((first, second), key=lambda path: path.stat().st_mtime_ns)
    if newer.stat().st_mtime - older.stat().st_mtime < MARKED_SEGMENT_SECONDS / 2:
        return first, second
    # Only one receiver has rotated. Its predecessor is still sealed in the four-file ring.
    slot = int(newer.stem.removeprefix("sample-"))
    prior = newer.with_name(f"sample-{(slot - 1) % 4}.mkv")
    if (
        not prior.is_file()
        or abs(prior.stat().st_mtime - older.stat().st_mtime) >= MARKED_SEGMENT_SECONDS / 2
    ):
        raise RuntimeError("The primary and healthy receivers did not seal overlapping media")
    return (prior, second) if first == newer else (first, prior)


class Monitor:
    def __init__(self, stack, client, ca, *, with_markers=False):
        self.with_markers = with_markers
        self.pairs = []
        self.stack = stack
        self.client = client
        self.ca = ca
        self.pid = obs_pid(client.process)
        self.stable = []
        self.clips = []
        self.wire_checks = []

    def attach(self, name, front, protocol):
        seconds = MARKED_SEGMENT_SECONDS if self.with_markers and name in ("main", "healthy") else 4
        rx = self.stack.enter_context(
            Ring(self.client.home, name, protocol == "srt", segment_seconds=seconds)
        )
        return self.stack.enter_context(Bridge(front, rx, self.ca if protocol == "rtmps" else None))

    def tick(self):
        snapshot = self.client.poll()
        now = time.monotonic()
        if now - self.client.last_snapshot > 5:
            raise RuntimeError("OBS status updates stalled")
        for peer in self.stable:
            peer.check(now)
        return snapshot["rows"]

    def ready(self, peer, index):
        def received():
            rows = self.tick()
            if peer.error:
                raise peer.error
            if peer.closed.is_set() or peer.rx.process.poll() is not None:
                raise RuntimeError(f"{peer.rx.name} receiver closed before the first clip")
            if peer.published and peer.flow.positive_bytes > 300_000:
                peer.rx.poll(time.monotonic())
                if rows[index]["state"] == "live" and (rows[index]["kbps"] or 0) > 0:
                    return sealed_segment(peer.rx.folder, peer.rx.process.pid)
            return None

        wait_for(received, f"{peer.rx.name} failed to publish a valid segment", 18)

    def capture(self, name, peers):
        destination = self.client.home / name
        if not self.with_markers or len(peers) != 2:
            self.clips.extend(capture_samples(destination, [peer.rx for peer in peers], None))
            return
        # Freeze the matched pair now. Decode after OBS exits to avoid measurement overhead.
        sources = [sealed_segment(p.rx.folder, p.rx.process.pid) for p in peers]
        if None in sources:
            raise RuntimeError("No sealed marker clip")
        destination.mkdir()
        pair = {}
        for source, peer in zip(paired_clips(*sources), peers, strict=True):
            path = destination / (peer.rx.name + ".mkv")
            shutil.copyfile(source, path)
            pair[peer.rx.name] = path
            self.clips.append((path, peer.rx.width, peer.rx.track))
        self.pairs.append((name, pair))

    def window(self, target, index, peer, seconds, blackout):
        protocol = target["protocol"]
        before = [(p.rx.progress.frame, p.rx.progress.media_us) for p in self.stable]
        start = time.monotonic()
        peer.policy.limit(start)
        failed = paused = None
        next_report = start + 30
        emit(
            "limit",
            protocol=protocol,
            seconds=seconds,
            bytes_per_second=BYTES_PER_SECOND,
        )
        while True:
            rows = self.tick()
            now = time.monotonic()
            if peer.error:
                raise peer.error
            if not peer.rx.udp or peer.closed.is_set():
                peer.no_retry()
            # A receiver can exit under packet loss. Drain its bounded progress pipe while it runs.
            if peer.rx.process.poll() is None:
                while peer.rx.process.stdout.read(65536):
                    pass
            if failed is None and rows[index]["state"] == "failed":
                failed = now - start
                emit(
                    "isolated",
                    during="blackout" if paused else "limit",
                    effective_bytes_per_second=round(
                        peer.policy.limited / min(failed, (paused or now) - start)
                    ),
                    protocol=protocol,
                    after_s=round(failed, 3),
                    reason=rows[index]["detail"],
                    limited_bytes=peer.policy.limited,
                )
            if paused is None and now - start >= seconds:
                peer.policy.blackout()
                paused = time.monotonic()
                capped = peer.policy.limited
                self.capture(protocol + "-limited", self.stable[:2])
                emit(
                    "blackout",
                    protocol=protocol,
                    seconds=blackout,
                    limited_bytes=capped,
                )
            if now >= next_report or paused is not None and now - paused >= blackout:
                sample = sample_process(self.pid)
                emit(
                    "progress",
                    protocol=protocol,
                    elapsed_s=round(now - start, 2),
                    status=rows[index]["state"],
                    snapshots=self.client.snapshots,
                    receivers={p.rx.name: report(p) for p in self.stable},
                    rss_kib=sample.rss_kib,
                    handles=sample.handles,
                    limited_bytes=peer.policy.limited,
                )
                next_report += 30
            if paused is not None and now - paused >= blackout:
                break
            time.sleep(0.1)

        assert failed is not None, f"{protocol} did not self-isolate"
        assert peer.policy.limited == capped, "Payload escaped during the blackout"
        assert 0 < capped <= BYTES_PER_SECOND * (paused - start) + 4096
        if protocol == "srt":
            assert peer.policy.suppressed > 0 and peer.policy.discarded > 0
            active = min(failed, paused - start)
            emit("srt_ingress", **peer.policy.srt_report(active))
            self.wire_checks.append((peer.policy, active))
        span = now - start
        for receiver, (frames, media) in zip(self.stable, before, strict=True):
            progress = receiver.rx.progress
            assert abs((progress.media_us - media) / 1e6 - span) < 3, (
                "Media clock did not track the wall clock"
            )
            # FFmpeg reports are quantized to roughly one second, including on short pilot runs.
            assert progress.frame - frames >= 27 * (progress.media_us - media) / 1e6 - 2, (
                "Healthy receiver lost sustained frame progress"
            )
        self.capture(protocol + "-blackout", self.stable[:2])
        emit(
            "fault_observed",
            protocol=protocol,
            isolation_s=round(failed, 3),
            window_s=round(span, 3),
            ack_nak_suppressed=peer.policy.suppressed,
            data_dropped=peer.policy.discarded,
        )
        # Only retire the old receiver after OBS has stopped this attempt independently.
        peer.retire()
        finish_process(peer.rx.process)
        peer.no_retry()

    def exercise(self, front, target, index, seconds, blackout):
        protocol = target["protocol"]
        for recovery in (False, True):
            if protocol != "srt" and not self.tick()[index]["has_key"]:
                self.client.enter_key(target)
            name = protocol + ("-recovered" if recovery else "-before")
            peer = self.attach(name, front, protocol)
            if recovery:
                self.client.audit.recover(target["id"])
            self.client.command({"start": [target["id"]]})
            self.ready(peer, index)
            self.capture(name + "-clip", [peer])
            if recovery:
                self.client.audit.protect(target["id"])
                self.stable.append(peer)
                emit("recovered", protocol=protocol, **report(peer))
            else:
                self.window(target, index, peer, seconds, blackout)


def run(plugin, protocols, seconds, blackout, *, with_markers=False):
    with ExitStack() as stack:
        home = Path(stack.enter_context(tempfile.TemporaryDirectory(prefix="oms-isolate-")))
        module, profile = stage(home, plugin)
        helper = module / "obs-multistream-settings"
        shutil.copy(Path(__file__).with_name("companion.py"), helper)
        helper.chmod(0o700)
        (module / "commands").mkdir()
        fixture(home)
        if with_markers:
            markers.fixture(home / "fixture.mkv")
        ca = TestCA(home / "test-ca")
        main = stack.enter_context(bind("rtmp"))
        primary(profile, endpoint(main, "rtmp"))
        items = targets(["rtmp", *protocols])
        fronts = []
        for target in items:
            front = stack.enter_context(bind(target["protocol"]))
            fronts.append(front)
            target.update(
                endpoint=endpoint(front, target["protocol"]),
                retry_limit=0,
                encoding=items[0]["encoding"].copy(),
            )

        args = ca.wrap(
            [
                "/usr/bin/obs",
                "--multi",
                "--disable-updater",
                "--disable-missing-files-check",
                "--verbose",
            ],
            home,
        )
        process = stack.enter_context(
            subprocess.Popen(
                args,
                env=environment(home),
                stdout=subprocess.PIPE,
                stderr=subprocess.STDOUT,
                stdin=subprocess.DEVNULL,
            )
        )
        stack.callback(finish_process, process)
        encoders = EncoderLog(process.stdout)
        client = stack.enter_context(Session(home, module, process))
        client.open_settings()
        client.save(items, dict(max_video_sessions=1, max_kbps=3128 * len(items)))
        client.enter_key(items[0])
        monitor = Monitor(stack, client, ca, with_markers=with_markers)
        main_peer = monitor.attach("main", main, "rtmp")
        healthy = monitor.attach("healthy", fronts[0], "rtmp")
        toggle_main(client)
        wait_for(lambda: client.poll()["main_live"], "Main broadcast did not start")
        client.command({"start": [items[0]["id"]]})
        client.wait_live(1)
        client.audit = Continuity(client.last["epoch"], items[0]["id"])
        monitor.ready(main_peer, 0)
        monitor.ready(healthy, 0)
        monitor.stable.extend((main_peer, healthy))
        monitor.capture("initial", monitor.stable)
        emit(
            "retained",
            nvenc=sample_nvenc(monitor.pid, 2),
            protocols=protocols,
            seconds=seconds,
            blackout=blackout,
            primary=report(main_peer),
            healthy=report(healthy),
        )

        for index, target in enumerate(items[1:], 1):
            monitor.exercise(fronts[index], target, index, seconds, blackout)
        monitor.tick()
        emit(
            "observed",
            snapshots=client.snapshots,
            nvenc=sample_nvenc(monitor.pid, 2),
            receivers={p.rx.name: report(p) for p in monitor.stable},
        )
        client.audit = None
        serial = client.last["serial"]
        xdo(
            "windowfocus",
            client.window,
            "key",
            "--clearmodifiers",
            "alt+t",
            "sleep",
            ".25",
            "key",
            "Up",
            "sleep",
            ".15",
            "key",
            "Return",
        )
        wait_for(
            lambda: client.poll()["serial"] > serial
            and all(row["state"] == "idle" for row in client.last["rows"]),
            "Stop All did not drain",
            8,
        )
        assert client.last["main_live"]
        toggle_main(client)
        wait_for(lambda: not client.poll()["main_live"], "Main broadcast did not stop")
        # OBS reports StreamingStopping before the main receiver and native output actually close.
        wait_for(
            lambda: encoders.outputs_stopped(False) and main_peer.closed.is_set(),
            "OBS did not finish closing the primary stream",
            18,
        )
        emit("primary_closed")
        client.command("exit")
        xdo("windowfocus", client.window, "key", "--clearmodifiers", "ctrl+q")
        try:
            assert process.wait(timeout=12) == 0
        except subprocess.TimeoutExpired:
            windows = xdo(
                "search",
                "--onlyvisible",
                "--pid",
                str(monitor.pid),
                "getwindowname",
                "%@",
                check=False,
            )
            emit("quit_timeout", windows=windows.splitlines())
            raise
        encoders.check(1)
        emit("obs_closed", shared_encoders=encoders.created)
        for peer in monitor.stable:
            assert peer.rx.process.wait(timeout=8) == 0, f"{peer.rx.name} receiver failed"
            peer.retire()
            peer.no_retry()
        for path, width, track in monitor.clips:
            emit(
                "decoded",
                sample=f"{path.parent.name}/{path.name}",
                **verify_clip(path, width, track),
            )
        for name, pair in monitor.pairs:
            decoded = {key: markers.inspect_media(path, looped=True) for key, path in pair.items()}
            emit("markers", sample=name, receivers=markers.compare(decoded, looped=True))
        # Preserve all independent continuity and decode evidence when the bandwidth gate fails.
        for policy, active in monitor.wire_checks:
            policy.check_srt(active)
        emit(
            "passed",
            protocols=protocols,
            seconds=seconds,
            blackout=blackout,
            decoded_clips=len(monitor.clips),
            shared_encoders=encoders.created,
        )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("plugin", type=Path)
    parser.add_argument(
        "--protocols",
        choices=["rtmp", "rtmps", "srt"],
        nargs="+",
        default=["rtmp", "rtmps", "srt"],
    )
    parser.add_argument("--seconds", type=int, default=300)
    parser.add_argument("--blackout", type=int, default=60)
    parser.add_argument(
        "--markers", action="store_true", help="Compare decoded A/V clocks during the faults"
    )
    args = parser.parse_args()
    if args.seconds < 1 or args.blackout < 1 or len(set(args.protocols)) != len(args.protocols):
        parser.error("Positive durations and distinct protocols are required")
    if (
        not __debug__
        or os.environ.get("OMS_ISOLATED") != "1"
        or {name for _, name in socket.if_nameindex()} != {"lo"}
        or not os.environ.get("DISPLAY")
        or not os.environ.get("DBUS_SESSION_BUS_ADDRESS")
    ):
        raise RuntimeError("Use the isolated OBS launcher with Python assertions enabled")
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
    run(args.plugin, args.protocols, args.seconds, args.blackout, with_markers=args.markers)
