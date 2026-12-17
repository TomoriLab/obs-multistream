"""Compare native OBS control + shared and split H.264 output costs on an isolated loopback.

The window is closed during measurement. No systemwide CPU or GPU counter is
attributed to OBS; resource readings always refer to its PID.
"""

import argparse
from contextlib import ExitStack
from itertools import pairwise
import json
import os
from pathlib import Path
import shutil
import socket
from statistics import median, quantiles
import subprocess
import tempfile
import time

from cycles import finish_process
from endurance import Receiver, emit, sealed_segment, verify_clip
from endurance_metrics import ProcessSample, cpu_percent, sample_process
from load import environment, stage
from loopback import Session, fixture, targets, wait_for, xdo

CASES = {"base": 0, "idle": 0, "single": 1, "shared": 2, "split": 2}


def measurement_summary(readings: list[tuple[float, ProcessSample]], clock_ticks: int):
    """Report the original per-interval statistics and a duration-weighted whole-run mean."""
    if len(readings) < 3:
        raise ValueError("Two complete measurement intervals are required")
    samples = []
    rss = []
    for (before, previous), (now, current) in pairwise(readings):
        if now <= before or current.ticks < previous.ticks:
            raise ValueError("Measurement clock or process CPU counter moved backwards")
        samples.append(cpu_percent(previous, current, now - before, clock_ticks))
        rss.append(current.rss_kib)
    # The endpoints avoid the one-tick quantization of each one-second CPU sample.
    started, first = readings[0]
    stopped, last = readings[-1]
    return dict(
        samples=len(samples),
        sample_seconds=round(stopped - started, 3),
        cpu=round(median(samples), 3),
        mean_cpu=round(cpu_percent(first, last, stopped - started, clock_ticks), 3),
        p95=round(quantiles(samples, n=100, method="inclusive")[94], 3),
        rss_kib=median(rss),
        peak_rss_kib=max(sample.rss_kib for _, sample in readings),
        peak_handles=max(sample.handles for _, sample in readings),
        peak_threads=max(sample.threads for _, sample in readings),
    )


def compare(runs):
    def delta(current, base):
        def diff(key):
            right = [r[key] for r in runs if r["case"] == current]
            left = [r[key] for r in runs if r["case"] == base]
            if not left or not right:
                raise ValueError("incomplete native sample")
            return round(median(right) - median(left), 3)

        return dict(cpu_points=diff("cpu"), rss_kib=diff("rss_kib"), nvenc=diff("nvenc"))

    return dict(
        idle_delta=delta("idle", "base"),
        additional_destination=delta("shared", "single"),
        sharing_vs_split=delta("shared", "split"),
    )


def nvenc(pid):
    with subprocess.Popen(
        ["stdbuf", "-oL", "nvidia-smi", "encodersessions"],
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        stdin=subprocess.DEVNULL,
    ) as process:
        try:
            output, _ = process.communicate(timeout=0.75)
        except subprocess.TimeoutExpired:
            process.kill()
            output, _ = process.communicate(timeout=5)
    return sum(
        1
        for row in (line.split() for line in output.decode().splitlines())
        if len(row) == 8 and row[2] == str(pid) and row[3] == "H.264"
    )


def measure(plugin, case, warmup, seconds):
    with ExitStack() as stack:
        home = Path(stack.enter_context(tempfile.TemporaryDirectory(prefix="oms-benchmark-")))
        module, profile = stage(home, plugin)
        if case == "base":
            (module / "obs-multistream.so").unlink()
        else:
            helper = module / "obs-multistream-settings"
            shutil.copy(Path(__file__).with_name("companion.py"), helper)
            helper.chmod(0o700)
            (module / "commands").mkdir()
        fixture(home)
        all_targets = targets(["rtmp"] * (CASES[case] + 1))
        receivers = [
            stack.enter_context(Receiver(home, f"rx-{i}", target["endpoint"], 1280, 1))
            for i, target in enumerate(all_targets)
        ]
        primary = all_targets.pop()
        (profile / "service.json").write_text(
            json.dumps(
                {"type": "rtmp_custom", "settings": {"server": primary["endpoint"], "key": "test"}}
            )
        )
        with (profile / "basic.ini").open("a") as out:
            out.write(
                "[Output]\nMode=Simple\n[SimpleOutput]\nStreamEncoder=nvenc\nVBitrate=3000\nABitrate=128\n"
            )
        if case == "split":
            # Change just the GOP length so both encoders deliver the same resolution and bit rate.
            all_targets[1]["encoding"]["keyframe_sec"] = 2
        log = home / "run.log"
        process = subprocess.Popen(
            ["obs", "--multi", "--disable-updater", "--disable-missing-files-check", "--verbose"],
            env=environment(home),
            stdout=stack.enter_context(log.open("w")),
            stderr=subprocess.STDOUT,
        )
        stack.callback(finish_process, process)
        client = Session(home, module, process)
        if all_targets:
            client.open_settings()
            client.save(all_targets)
            for item in all_targets:
                client.enter_key(item)
            client.command({"start": [t["id"] for t in all_targets]})
            client.wait_live(len(all_targets))
            client.command("exit")
            win = client.window
        else:
            win = wait_for(
                lambda: xdo(
                    "search",
                    "--all",
                    "--onlyvisible",
                    "--pid",
                    str(process.pid),
                    "--name",
                    "Profile: Synthetic",
                    check=False,
                ),
                "missing OBS window",
            )
            time.sleep(1)

        def toggle():
            xdo("windowfocus", win, "mousemove", "--window", win, "1178", "716", "click", "1")

        toggle()
        wait_for(lambda: "==== Streaming Start" in log.read_text(errors="replace"), "primary not live")
        if ("[obs-multistream] ready" in log.read_text(errors="replace")) != (case != "base"):
            raise RuntimeError("unexpected module activation")
        sessions = nvenc(process.pid)
        expected = {"base": 1, "idle": 1, "single": 2, "shared": 2, "split": 3}[case]
        if sessions != expected:
            raise RuntimeError(f"expected {expected} NVENC sessions but saw {sessions}")
        start = time.monotonic()
        readings = []
        last = start
        while True:
            now = time.monotonic()
            elapsed = now - start
            for receiver in receivers:
                receiver.poll(now)
            if elapsed >= warmup and now - last >= 1:
                readings.append((now, sample_process(process.pid)))
                last = now
            if elapsed >= warmup + seconds:
                break
            time.sleep(0.25)
        measurements = measurement_summary(readings, os.sysconf("SC_CLK_TCK"))
        clips = []
        for i, receiver in enumerate(receivers):
            clip = sealed_segment(receiver.folder, receiver.process.pid)
            if not clip:
                raise RuntimeError("missing sealed clip")
            frozen = home / f"copy-{i}.mkv"
            shutil.copyfile(clip, frozen)
            clips.append(frozen)
        toggle()
        wait_for(
            lambda: "==== Streaming Stop" in log.read_text(errors="replace"), "primary did not stop"
        )
        xdo("windowfocus", win, "key", "ctrl+q")
        if process.wait(timeout=15) != 0:
            raise RuntimeError("OBS exited abnormally")
        for path in clips:
            verify_clip(path, 1280, 1)
        return dict(
            case=case,
            **measurements,
            nvenc=sessions,
            receivers=[r.report() for r in receivers],
        )


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("plugin", type=Path)
    parser.add_argument("--seconds", type=int, default=900)
    parser.add_argument("--warmup", type=int, default=600)
    parser.add_argument("--rounds", type=int, default=3)
    args = parser.parse_args()
    if args.seconds < 6 or args.warmup < 4 or args.rounds < 1:
        parser.error("seconds >= 6, warmup >= 4 and rounds >= 1 required")
    if {n for _, n in socket.if_nameindex()} != {"lo"} or os.getenv("OMS_ISOLATED") != "1":
        parser.error("run via tests/obs/run.sh benchmark")
    observations = []
    for current in range(args.rounds):
        order = list(CASES)
        if current % 2:
            order.reverse()
        for mode in order:
            values = measure(args.plugin.resolve(strict=True), mode, args.warmup, args.seconds)
            emit("benchmark", trial=current + 1, **values)
            observations.append(values)
    emit("summary", **compare(observations))
