"""Real OBS integration using a synthetic scene, no production accounts or servers."""

import argparse
import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
import sys
import tempfile
import time
from contextlib import ExitStack

from load import environment, stage
from platform_media import PROFILES, profiles_for
from rtmps import RTMPSRelay, TestCA, obs_pid


def wait_for(condition, why, timeout=15):
    until = time.monotonic() + timeout
    while time.monotonic() < until:
        result = condition()
        if result:
            return result
        time.sleep(0.1)
    raise RuntimeError(why)


def xdo(*args, check=True):
    return subprocess.run(
        ["xdotool", *args], capture_output=True, text=True, check=check
    ).stdout.strip()


def targets(protocols):
    items = []
    for i, protocol in enumerate(protocols):
        kind = socket.SOCK_DGRAM if protocol == "srt" else socket.SOCK_STREAM
        with socket.socket(type=kind) as s:
            s.bind(("127.0.0.1", 0))
            port = s.getsockname()[1]
        server = f"{protocol}://127.0.0.1:{port}" + ("" if protocol == "srt" else "/live")
        enc = dict(
            encoder="auto",
            device=None,
            width=640 if protocol == "srt" else 1280,
            height=360 if protocol == "srt" else 720,
            video_kbps=1600 if protocol == "srt" else 3000,
            audio_kbps=128,
            track=2 if protocol == "srt" else 1,
            keyframe_sec=1,
            b_frames=0,
            fps_divisor=1,
        )
        items.append(
            dict(
                id=f"local-{i}",
                name=f"Local {i}",
                protocol=protocol,
                endpoint=server,
                control="independent",
                auto_start=False,
                platform="custom",
                encoding=enc,
                preset_id=None,
                retry_limit=1,
                allow_plaintext=protocol != "rtmps",
                srt_encrypted=False,
                srt_latency_ms=120,
                srt_connect_timeout_ms=3000,
            )
        )
    return items


def fixture(home):
    video = home / "fixture.mkv"
    subprocess.run(
        [
            "ffmpeg",
            "-nostdin",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=1280x720:rate=30",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000",
            "-t",
            "5",
            "-c:v",
            "libx264",
            "-threads",
            "3",
            "-preset",
            "ultrafast",
            "-c:a",
            "pcm_s16le",
            str(video),
        ],
        check=True,
    )
    tone = home / "tone.wav"
    subprocess.run(
        [
            "ffmpeg",
            "-nostdin",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=880:sample_rate=48000",
            "-t",
            "5",
            str(tone),
        ],
        check=True,
    )
    extra = dict(
        name="Track2",
        id="ffmpeg_source",
        versioned_id="ffmpeg_source",
        mixers=2,
        volume=0.5,
        settings=dict(is_local_file=True, local_file=str(tone), looping=True),
    )
    source = dict(
        name="Fixture",
        id="ffmpeg_source",
        versioned_id="ffmpeg_source",
        mixers=1,
        volume=0.5,
        settings=dict(is_local_file=True, local_file=str(video), looping=True),
    )
    scene = dict(
        name="Test",
        id="scene",
        versioned_id="scene",
        settings=dict(
            items=[dict(name="Fixture", id=1, visible=True), dict(name="Track2", id=2, visible=True)]
        ),
    )
    file = home / ".config/obs-studio/basic/scenes/Test.json"
    obj = json.loads(file.read_text())
    obj["sources"] = [source, extra, scene]
    file.write_text(json.dumps(obj))


class Session:
    def __init__(self, home, module, process):
        self.home = home
        self.module = module
        self.process = process
        self.number = 0
        self.events = []
        self.last = None
        self.seen = 0

    def poll(self):
        if self.process.poll() is not None:
            raise RuntimeError(f"OBS exited early: {self.process.returncode}")
        reports = self.module / "reports"
        if reports.exists():
            with reports.open() as file:
                file.seek(self.seen)
                while raw := file.readline():
                    if not raw.endswith("\n"):
                        break
                    self.seen = file.tell()
                    obj = json.loads(raw)["payload"]
                    if "status" in obj:
                        self.last = obj["status"]
                    self.events.append(obj)
        return self.last

    def command(self, request, *, accepted=True):
        self.number += 1
        cmd = self.module / "commands" / str(self.number)
        tmp = cmd.with_suffix(".tmp")
        tmp.write_text(json.dumps(request))
        tmp.replace(cmd)
        if request == "exit":
            return

        def reply():
            self.poll()
            return next(
                (
                    m["reply"]
                    for m in self.events
                    if isinstance(m, dict) and m.get("reply", {}).get("id") == self.number
                ),
                None,
            )

        response = wait_for(reply, "no reply to settings command")
        if response["ok"] != accepted:
            raise RuntimeError("Unexpected command status: " + response["detail"])

    def open_settings(self):
        def main():
            self.poll()
            return xdo(
                "search",
                "--all",
                "--onlyvisible",
                "--pid",
                str(obs_pid(self.process)),
                "--name",
                "Profile: Synthetic",
                check=False,
            )

        self.window = wait_for(main, "no isolated OBS window").splitlines()[0]
        time.sleep(0.8)
        xdo("windowfocus", self.window, "key", "--clearmodifiers", "alt+t", "sleep", "0.25", "key", "m")
        wait_for(self.poll, "no parent IPC snapshot", 6)
        return self.last

    def save(self, items, limits=None):
        previous = self.last["config"]["revision"]
        config = dict(schema_version=1, revision=previous, targets=items, presets=[])
        if limits is not None:
            config["limits"] = limits
        self.command({"save": config})
        wait_for(lambda: self.poll()["config"]["revision"] == previous + 1, "settings not saved")

    def enter_key(self, target):
        self.command({"credential": target["id"]})

        def prompt():
            return xdo(
                "search",
                "--onlyvisible",
                "--all",
                "--pid",
                str(obs_pid(self.process)),
                "--name",
                "Stream credentials",
                check=False,
            )

        wid = wait_for(prompt, "native credential prompt not shown", 6)
        xdo("windowfocus", wid)
        xdo("type", "--delay", "15", "test")
        if target["protocol"] == "srt":
            xdo("key", "Tab", "Tab")
            xdo("type", "--delay", "15", "synthetic-passphrase")
        xdo("key", "Tab", "Tab", "space", "Tab")
        time.sleep(0.15)
        xdo("key", "space")
        wait_for(
            lambda: any(row["id"] == target["id"] and row["has_key"] for row in self.poll()["rows"]),
            "session-only test key not accepted",
            4,
        )

    def wait_live(self, count):
        wait_for(
            lambda: sum(row["state"] == "live" for row in self.poll()["rows"]) == count,
            "outputs not live",
        )


def validate_audio(path, track):
    import array

    raw = subprocess.check_output(
        [
            "ffmpeg",
            "-v",
            "error",
            "-i",
            str(path),
            "-ss",
            "1",
            "-t",
            "1",
            "-map",
            "0:a:0",
            "-ac",
            "1",
            "-ar",
            "48000",
            "-f",
            "s16le",
            "-",
        ]
    )
    pcm = array.array("h", raw)
    assert len(pcm) > 45000
    # Compare narrowband power in 100 ms windows. AAC artifacts and a source
    # loop boundary can create extra zero crossings without changing the track.
    import math

    def power(hz):
        factor = 2 * math.cos(2 * math.pi * hz / 48000)
        total = 0
        for i in range(0, len(pcm) - 4799, 4800):
            a = b = 0.0
            for value in pcm[i : i + 4800]:
                a, b = value + factor * a - b, a
            total += a * a + b * b - factor * a * b
        return total

    expected = 440 if track == 1 else 880
    ratio = power(expected) / max(1, power(1320 - expected))
    print(
        f"Audio track {track}: {expected} Hz vs other track {10 * math.log10(max(ratio, 1e-8)):.1f} dB",
        flush=True,
    )
    assert ratio > 100, (track, ratio)


def run(plugin, protocols, scenario, captures=None):
    if not os.environ.get("DISPLAY") or not os.environ.get("DBUS_SESSION_BUS_ADDRESS"):
        raise RuntimeError("Run inside dbus-run-session and xvfb-run")
    with ExitStack() as stack:
        home = Path(stack.enter_context(tempfile.TemporaryDirectory(prefix="oms-loop-")))
        module, profile = stage(home, plugin)
        helper = module / "obs-multistream-settings"
        shutil.copy(Path(__file__).with_name("companion.py"), helper)
        helper.chmod(0o700)
        (module / "commands").mkdir()
        fixture(home)
        if scenario == "markers":
            import markers

            markers.fixture(home / "fixture.mkv")
        if scenario in ("cancel", "bad-cert"):
            protocols = ["rtmps"]
        linked = scenario in ("linked", "shared-main", "delay", "markers")
        pooled = scenario in ("shared-all", "limits", "audio", "markers", "fanout")
        if scenario == "fanout":
            # Every TLS connection has its own receiver. The source and mixer are identical.
            protocols = ["rtmps"] * 32
        elif linked or pooled:
            protocols = ["rtmp", "rtmps", "srt"]
        if scenario == "encrypted":
            protocols = ["srt"]
        if scenario == "handoff":
            protocols = ["rtmp", "rtmps"]
        expected = profiles_for(scenario)
        size = (1280, 720)
        fps = 30
        if expected:
            protocols = ["rtmps"] * len(expected)
            source = expected[0]
            size = source.width, source.height
            fps = source.fps
            source.configure_source(profile / "basic.ini")
        items = targets(protocols)
        if expected:
            for mode, target in zip(expected, items, strict=True):
                mode.configure_target(target)
        if scenario == "handoff":
            items[0]["retry_limit"] = 0
        limits = None
        if len(expected) > 1:
            limits = dict(
                max_kbps=sum(p.video + p.audio for p in expected), max_video_sessions=len(expected)
            )
        if scenario == "shared-main":
            limits = dict(max_kbps=8200, max_video_sessions=1)
        if pooled:
            common = dict(items[0]["encoding"], keyframe_sec=2, b_frames=2)
            for target in items:
                target["encoding"] = common.copy()
            limits = dict(max_kbps=3128 * len(items), max_video_sessions=1)
            if scenario == "limits":
                items[2]["encoding"]["video_kbps"] = 2900
            if scenario == "audio":
                items[2]["encoding"]["track"] = 2
            if scenario == "markers":
                items[2].update(srt_encrypted=True, allow_plaintext=False)
        if linked:
            with socket.socket() as available:
                available.bind(("127.0.0.1", 0))
                main_port = available.getsockname()[1]
            main_server = f"rtmp://127.0.0.1:{main_port}/live"
            (profile / "service.json").write_text(
                json.dumps({"type": "rtmp_custom", "settings": {"server": main_server, "key": "test"}})
            )
            with (profile / "basic.ini").open("a") as profile_file:
                profile_file.write(
                    "[Output]\nMode=Simple\nDelaySec=2\nDelayEnable="
                    + ("true" if scenario == "delay" else "false")
                    + "\n[SimpleOutput]\nStreamEncoder=nvenc\nVBitrate=3000\nABitrate=128\n"
                )

            main_file = home / "primary.mkv"
            main_rx = subprocess.Popen(
                [
                    "ffmpeg",
                    "-nostdin",
                    "-v",
                    "error",
                    "-listen",
                    "1",
                    "-i",
                    main_server + "/test",
                    "-c",
                    "copy",
                    str(main_file),
                ],
                stderr=stack.enter_context((home / "primary.log").open("w")),
            )
            stack.callback(main_rx.wait)
            stack.callback(main_rx.kill)
            for t in items[:2]:
                t["control"] = "linked"
                t["auto_start"] = True
                if scenario == "shared-main":
                    t["encoding"]["encoder"] = "main"
        if scenario == "encrypted":
            items[0]["srt_encrypted"] = True
            items[0]["allow_plaintext"] = False
        outputs = []
        ca = TestCA(home / "test-ca") if "rtmps" in protocols else None
        for i, t in enumerate(items):
            incoming = home / f"stream-{i}.mkv"
            if t["protocol"] == "rtmps":
                relay = stack.enter_context(
                    RTMPSRelay(
                        ca,
                        incoming.with_suffix(".flv"),
                        hold=scenario in ("cancel", "handoff"),
                        mismatch=scenario == "bad-cert",
                        app="app" if t.get("platform") == "twitch" else "live",
                    )
                )
                t["endpoint"] = relay.server
                outputs.append((relay, relay.output))
            else:
                url = t["endpoint"]
                args = (
                    ["-listen", "1", "-i", url + "/test"]
                    if t["protocol"] == "rtmp"
                    else [
                        "-i",
                        url
                        + "?mode=listener&latency=120000"
                        + (
                            "&passphrase=synthetic-passphrase&enforced_encryption=1"
                            if t["srt_encrypted"]
                            else ""
                        ),
                    ]
                )
                sink_log = stack.enter_context((home / f"receiver-{i}.log").open("w"))
                rx = subprocess.Popen(
                    [
                        "ffmpeg",
                        "-nostdin",
                        "-v",
                        "warning",
                        *args,
                        "-map",
                        "0:v:0",
                        "-map",
                        "0:a:0",
                        "-c",
                        "copy",
                        "-f",
                        "matroska",
                        str(incoming),
                    ],
                    stdout=subprocess.DEVNULL,
                    stderr=sink_log,
                )
                stack.callback(rx.wait)
                stack.callback(rx.kill)
                outputs.append((rx, incoming))
        log = home / "run.log"
        output = stack.enter_context(log.open("w"))
        command = [
            "/usr/bin/obs",
            "--multi",
            "--disable-updater",
            "--disable-missing-files-check",
            "--verbose",
        ]
        if ca:
            command = ca.wrap(command, home)
        process = stack.enter_context(
            subprocess.Popen(command, env=environment(home), stdout=output, stderr=subprocess.STDOUT)
        )
        client = Session(home, module, process)
        try:
            client.open_settings()
            program = client.last.get("program")
            assert program is not None, "No OBS program format supplied for platform recommendations"
            assert (program["width"], program["height"]) == size
            assert program["fps_num"] == fps * program["fps_den"] and not program["hdr"], program
            assert program["channels"] == 2 and program["sample_rate"] == 48000
            print("Settings helper connected.", program, flush=True)
            for target in items:
                if target["protocol"] == "rtmp":
                    # The receiver is IPv4-only, so exercise native name resolution as well.
                    target["endpoint"] = target["endpoint"].replace("127.0.0.1", "localhost")
            if scenario == "gpu":
                wait_for(
                    lambda: not client.poll().get("probing", False), "GPU probe did not finish", 12
                )
                devices = client.last.get("devices", [])
                nvenc = [item for item in devices if item["encoder"] == "nvenc"]
                assert nvenc, "NVENC is registered but no named NVIDIA adapter was detected"
                assert all(item["name"] and "NVIDIA" in item["name"] for item in nvenc)
                assert all(
                    set(item) == {"id", "name", "encoder"} and item["id"].startswith("nv-")
                    for item in nvenc
                )
                print("Detected NVENC:", [item["name"] for item in nvenc], flush=True)
                client.command("refresh_devices")
                wait_for(lambda: not client.poll()["probing"], "Device refresh remained busy")
                assert client.last["devices"] == devices, "Stable device enumeration changed"
                items[0]["encoding"].update(encoder="nvenc", device=nvenc[0]["id"])
            client.save(items, limits)
            print("Settings committed.", flush=True)
            for t in items:
                if t["protocol"] != "srt" or t["srt_encrypted"]:
                    client.enter_key(t)
            if len(expected) > 1:
                # Admit the first profile separately and verify it survives all new sessions.
                client.command({"start": [items[0]["id"]]})
                client.wait_live(1)
                time.sleep(1)
                client.command({"start": [item["id"] for item in items[1:]]})
            elif scenario == "handoff":
                # Stop the last active consumer after a second consumer initialized the pair.
                client.command({"start": [items[0]["id"]]})
                client.wait_live(1)
                client.command({"start": [items[1]["id"]]})
                assert relay.hello.wait(4), "second output never tried to connect"
                assert client.poll()["rows"][0]["state"] == "live"
                outputs[0][0].kill()
                outputs[0][0].wait(timeout=3)
                wait_for(
                    lambda: client.poll()["rows"][0]["state"] == "failed", "first output not drained", 4
                )
                assert client.last["rows"][1]["state"] == "starting"
                relay.release()
                wait_for(
                    lambda: client.poll()["rows"][1]["state"] == "live",
                    "Delayed destination never sent video after the previous encoder consumer stopped",
                    8,
                )
            else:
                client.command({"start": [t["id"] for t in items if t["control"] == "independent"]})
            if linked:
                client.wait_live(1)
                assert not client.last["main_live"]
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
                wait_for(lambda: client.poll()["main_live"], "main did not start")
                assert client.last["delayed"] == (scenario == "delay")
            if scenario == "cancel":
                assert relay.hello.wait(8)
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
                    lambda: client.poll()["rows"][0]["state"] in ("stopping", "idle"),
                    "stop not acknowledged",
                    6,
                )
                relay.release()
                assert relay.closed.wait(15)
                wait_for(
                    lambda: client.poll()["rows"][0]["state"] == "idle", "old attempt never drained", 6
                )
                print(
                    "Cancellation:",
                    relay.publish_requested,
                    relay.published,
                    relay.received,
                    flush=True,
                )
                assert not relay.publish_requested and not relay.published, (
                    "cancelled output published after stop"
                )
            if scenario == "bad-cert":
                wait_for(
                    lambda: client.poll()["rows"][0]["state"] == "failed",
                    "TLS failure was not reported",
                    12,
                )
                assert relay.rejected and not relay.plaintext and not relay.received
                assert relay.attempts == 1
                print("TLS hostname mismatch rejected without fallback.", flush=True)
            if scenario in ("cancel", "bad-cert"):
                client.command("exit")
                xdo("windowfocus", client.window, "key", "ctrl+q")
                assert process.wait(timeout=20) == 0
                return
            if scenario == "limits":
                client.wait_live(2)
                row = client.last["rows"][2]
                assert row["state"] == "failed" and "session limit" in row["detail"]
                items[2]["encoding"] = items[0]["encoding"].copy()
                client.save(items, dict(max_kbps=9383, max_video_sessions=1))
                client.command({"start": ["local-2"]}, accepted=False)
                wait_for(
                    lambda: "upload limit" in client.poll()["rows"][2]["detail"],
                    "missing bandwidth refusal",
                )
                assert all(row["state"] == "live" for row in client.last["rows"][:2])
                client.save(items, limits)
                client.command({"start": ["local-2"]})
                print(
                    "Both refusals preserved the first two outputs. Retry at exactly 9384 kbps.",
                    flush=True,
                )
            if scenario == "shared-main":
                print("Nominal main rate:", client.last.get("main_kbps"), flush=True)
            client.wait_live(1 if scenario in ("delay", "handoff") else len(items))
            print("All outputs running", client.last["encoders"], flush=True)
            time.sleep(36 if scenario == "markers" else 6)
            rows = client.poll()["rows"]
            if scenario == "fanout":
                from endurance_metrics import sample_process

                sample = sample_process(obs_pid(process))
                print(
                    "Concurrent RTMPS receivers",
                    len(rows),
                    "RSS KiB",
                    sample.rss_kib,
                    "threads",
                    sample.threads,
                    flush=True,
                )
                assert len(rows) == 32 and all(row["drops"] == 0 for row in rows)
                assert all(
                    peer.attempts == 1 and peer.published and not peer.plaintext for peer, _ in outputs
                )
            else:
                print(rows, flush=True)
            assert all(
                r["state"] == "live" and (r["kbps"] or 0) > 0
                for r in client.last["rows"]
                if (scenario != "delay" or r["id"] == "local-2")
                and (scenario != "handoff" or r["id"] == "local-1")
            )
            if linked:
                if scenario == "delay":
                    assert relay.attempts == 0
                    assert all(t["state"] == "idle" for t in client.last["rows"][:2])
                else:
                    relay.expect_stop()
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
                if scenario == "delay":
                    xdo("sleep", "0.3", "key", "Down", "Return")
                wait_for(lambda: not client.poll()["main_live"], "main did not stop")
                client.wait_live(1)
                wait_for(
                    lambda: all(row["state"] == "idle" for row in client.poll()["rows"][:2]),
                    "linked outputs still active",
                )
                time.sleep(2)
                assert client.poll()["rows"][2]["state"] == "live"
                assert client.last["rows"][2]["kbps"] > 0
                print("Independent SRT continued through native main start/stop.", flush=True)
            serial = client.last["serial"]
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
            )
            if not linked:
                for sink, _ in outputs:
                    if isinstance(sink, RTMPSRelay):
                        sink.expect_stop()
            xdo("key", "Return")
            wait_for(
                lambda: client.poll()["serial"] > serial
                and all(t["state"] == "idle" for t in client.last["rows"]),
                "stop all did not drain outputs",
            )
            assert all(not r["has_key"] for r in client.last["rows"])
            client.command("exit")
            xdo("windowfocus", client.window, "key", "ctrl+q")
            assert process.wait(timeout=20) == 0
            for index, ((sink, path), target) in enumerate(zip(outputs, items, strict=True)):
                if scenario == "handoff" and target["id"] == "local-0":
                    continue
                if scenario == "delay" and target["control"] == "linked":
                    assert not path.exists()
                    continue
                if isinstance(sink, RTMPSRelay):
                    sink.finish()
                    if sink.reset_after_stop:
                        print(
                            "TLS socket closed by explicit Stop. Checking received media.", flush=True
                        )
                else:
                    sink.wait(timeout=10)
                probe = subprocess.check_output(
                    [
                        "ffprobe",
                        "-v",
                        "error",
                        "-count_packets",
                        "-show_entries",
                        "stream=codec_name,profile,width,height,nb_read_packets,r_frame_rate,sample_rate,channels",
                        "-of",
                        "json",
                        str(path),
                    ]
                )
                tracks = json.loads(probe)["streams"]
                print(target["protocol"], tracks, flush=True)
                assert {t["codec_name"] for t in tracks} == {"h264", "aac"}
                assert all(int(t["nb_read_packets"]) > 60 for t in tracks)
                video = next(t for t in tracks if t["codec_name"] == "h264")
                if expected:
                    expected[index].check_media(path, tracks)
                    assert sink.attempts == 1 and sink.published and not sink.plaintext
                assert (
                    video["width"] == target["encoding"]["width"]
                    and video["height"] == target["encoding"]["height"]
                )
                subprocess.run(
                    ["ffmpeg", "-v", "error", "-xerror", "-i", str(path), "-f", "null", "-"],
                    check=True,
                    timeout=15,
                )
                if scenario != "markers":
                    validate_audio(path, target["encoding"]["track"])
            if linked:
                main_rx.wait(timeout=10)
                if scenario == "markers":
                    paths = {"main": main_file}
                    for (_, path), item in zip(outputs, items, strict=True):
                        paths[item["protocol"]] = path
                    if captures:
                        # Keep only synthetic receiver clips from this private network namespace.
                        captures.mkdir(exist_ok=True, parents=True)
                        for label, path in paths.items():
                            with (
                                path.open("rb") as src,
                                (captures / (label + path.suffix)).open("xb") as dest,
                            ):
                                shutil.copyfileobj(src, dest)
                    results = {name: markers.inspect_media(path) for name, path in paths.items()}
                    print("Decoded A/V markers:", json.dumps(markers.compare(results)), flush=True)
                else:
                    validate_audio(main_file, 1)
            native_log = log.read_text(errors="replace")
            assert "synthetic-passphrase" not in native_log
            for mode in expected:
                mode.check_encoder(native_log)
            count = sum(
                "encoder 'oms-v-" in line and "created" in line for line in native_log.splitlines()
            )
            print(f"Additional HW encoders created: {count}", flush=True)
            if expected:
                assert count == len(expected)
                audio_count = sum(
                    "encoder 'oms-a-" in line and "created" in line for line in native_log.splitlines()
                )
                assert audio_count == len({p.audio for p in expected})
                print("Additional AAC encoders created:", audio_count, flush=True)
            elif linked:
                assert count == (2 if scenario == "linked" else 1)
            elif pooled:
                audio_count = sum(
                    "encoder 'oms-a-" in line and "created" in line for line in native_log.splitlines()
                )
                print(f"Additional AAC encoders created: {audio_count}", flush=True)
                assert (count, audio_count) == (1, 2 if scenario == "audio" else 1)
            elif protocols == ["rtmp", "rtmps", "srt"]:
                assert count == 2
        except BaseException:
            process.kill()
            for line in log.read_text(errors="replace").splitlines():
                if any(
                    mark in line.lower()
                    for mark in [
                        "obs-multistream",
                        "nvenc",
                        "error",
                        "warn",
                        "stream",
                        "srt",
                        "oms-",
                        "failed",
                        "fixture",
                    ]
                ):
                    print(line, file=sys.stderr)
            for raw in home.glob("receiver*.log"):
                print(raw.read_text(errors="replace")[-500:], file=sys.stderr)
            if client.last:
                print(client.last["rows"], file=sys.stderr)
            raise


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("plugin", type=Path)
    parser.add_argument("--protocols", choices=["rtmp", "rtmps", "srt"], nargs="+", default=["srt"])
    parser.add_argument(
        "--scenario",
        choices=[
            "receive",
            "cancel",
            "bad-cert",
            "linked",
            "shared-main",
            "delay",
            "encrypted",
            "shared-all",
            "fanout",
            "limits",
            "audio",
            "markers",
            "handoff",
            *PROFILES,
            "platforms",
            "twitch-youtube",
            "gpu",
        ],
        default="receive",
    )
    parser.add_argument("--captures", type=Path, help="Optional directory for synthetic marker clips")
    options = parser.parse_args()
    if options.captures and options.scenario != "markers":
        parser.error("--captures only applies to markers")
    run(options.plugin, options.protocols, options.scenario, options.captures)
