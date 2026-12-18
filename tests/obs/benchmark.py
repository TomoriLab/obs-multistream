"""Compare native OBS control + shared and split H.264 output costs on an isolated loopback.

The window is closed during measurement. No systemwide CPU or GPU counter is
attributed to OBS; resource readings always refer to its PID.
"""

import argparse
from concurrent.futures import ThreadPoolExecutor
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
from endurance import Receiver, emit, nvenc_sessions, sealed_segment, verify_clip
from endurance_metrics import ProcessSample, cpu_percent, sample_process
from load import environment, stage
from loopback import Session, fixture, targets, wait_for, xdo

CASES = {"base": 0, "idle": 0, "single": 1, "shared": 2, "split": 2}
EXPECTED_NVENC = {"base": 1, "idle": 1, "single": 2, "shared": 2, "split": 3}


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
    for row in runs:
        if row["nvenc"] != EXPECTED_NVENC[row["case"]]:
            raise ValueError("Unexpected NVENC session count in benchmark data")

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


def parse_pmon(text, pid, gpu):
    """Read NVIDIA per-process frame buffer and encoder statistics when reported."""
    columns = []
    values = {"fb": set(), "enc": set()}
    for line in text.splitlines():
        fields = line.split()
        if fields[:3] == ["#", "gpu", "pid"]:
            columns = fields[1:]
        if not columns or len(fields) < 2 or fields[:2] != [gpu, str(pid)]:
            continue
        for name, field in zip(columns, fields, strict=False):
            if name in values and field.isdecimal():
                values[name].add(int(field))
    # Multiple driver contexts can report overlapping memory. Treat conflicting values as unknown.
    return tuple(next(iter(items)) if len(items) == 1 else None for items in values.values())


def gpu_sample(pid, initial):
    if nvenc_sessions(pid, len(initial)) != initial:
        raise RuntimeError("NVENC sessions changed during the benchmark")
    devices = {gpu for gpu, _ in initial}
    if len(devices) != 1:
        return None, None
    # A driver can expose session IDs without supporting per-process engine statistics.
    try:
        result = subprocess.run(
            ["nvidia-smi", "pmon", "-s", "um", "-c", "1"],
            capture_output=True,
            text=True,
            errors="replace",
            timeout=4,
            check=True,
        )
    except (subprocess.CalledProcessError, subprocess.TimeoutExpired):
        return None, None
    return parse_pmon(result.stdout, pid, devices.pop())


def gpu_summary(samples):
    memory = [fb for fb, _ in samples if fb is not None]
    usage = [enc for _, enc in samples if enc is not None]
    return dict(
        samples=len(samples),
        fb_samples=len(memory),
        fb_mb=median(memory) if memory else None,
        enc_samples=len(usage),
        enc_percent=median(usage) if usage else None,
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
        initial = nvenc_sessions(process.pid, EXPECTED_NVENC[case])
        # Query the driver separately so a slow utility does not stretch the CPU intervals.
        worker = stack.enter_context(ThreadPoolExecutor(max_workers=1))
        gpu_readings = []
        pending = None
        next_gpu = warmup
        start = time.monotonic()
        readings = []
        last = start
        while True:
            now = time.monotonic()
            elapsed = now - start
            for receiver in receivers:
                receiver.poll(now)
            if pending and pending.done():
                gpu_readings.append(pending.result())
                pending = None
            if elapsed >= next_gpu and pending is None:
                pending = worker.submit(gpu_sample, process.pid, initial)
                next_gpu += 30
            if elapsed >= warmup and now - last >= 1:
                readings.append((now, sample_process(process.pid)))
                last = now
            if elapsed >= warmup + seconds:
                break
            time.sleep(0.25)
        if pending:
            gpu_readings.append(pending.result())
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
        for receiver in receivers:
            if receiver.process.wait(timeout=8) != 0:
                raise RuntimeError(f"{receiver.name} closed abnormally after OBS shutdown")
        for path in clips:
            verify_clip(path, 1280, 1)
        return dict(
            case=case,
            **measurements,
            nvenc=len(initial),
            gpu=gpu_summary(gpu_readings),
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
