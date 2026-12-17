#!/usr/bin/env python3
"""Exercise the native OBS module, Qt menu and real GPUI client under private Xvfb.

Linux requires Python 3.10+, pidfds, OBS Studio, Xvfb, xauth, xdotool, dbus-daemon,
and the host's supported GPUI graphics libraries. Optional captures use ImageMagick.
The test never starts a stream, invokes a keychain prompt or uses the host display.
"""

import argparse
import contextlib
import json
import os
from pathlib import Path
import secrets
import select
import shutil
import signal
import subprocess
import tempfile
import time

from load import environment, stage


LOCALES = {
    "en-US": "OBS Multistream · Stream settings",
    "ko-KR": "OBS Multistream · 송출 설정",
    "ja-JP": "OBS Multistream · 配信設定",
}


def wait(check, reason, timeout=15):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        value = check()
        if value:
            return value
        time.sleep(0.1)
    raise RuntimeError(reason)


def read_ready(process):
    if not select.select([process.stdout], [], [], 10)[0]:
        raise RuntimeError("Private desktop startup timed out")
    result = process.stdout.readline().decode().strip()
    if not result:
        raise RuntimeError("Private desktop service exited early")
    return result


@contextlib.contextmanager
def running(args, env, stdout):
    process = subprocess.Popen(
        args,
        env=env,
        stdout=stdout,
        stderr=subprocess.STDOUT if stdout != subprocess.PIPE else subprocess.DEVNULL,
        stdin=subprocess.DEVNULL,
        start_new_session=True,
    )
    try:
        yield process
    finally:
        if process.poll() is None:
            with contextlib.suppress(ProcessLookupError):
                os.killpg(process.pid, signal.SIGKILL)
        process.wait(timeout=10)
        if process.stdout:
            process.stdout.close()


@contextlib.contextmanager
def desktop(home):
    env = environment(home)
    for key in ("DISPLAY", "XAUTHORITY", "DBUS_SESSION_BUS_ADDRESS"):
        env.pop(key, None)
    env.update(LIBGL_ALWAYS_SOFTWARE="1", XAUTHORITY=str(home / ".Xauthority"), TMPDIR=str(home))
    Path(env["XAUTHORITY"]).touch(mode=0o600)
    cookie = secrets.token_hex(16)

    def grant(display):
        subprocess.run(
            ["xauth", "-q"],
            input=f"add {display} MIT-MAGIC-COOKIE-1 {cookie}\n",
            check=True,
            env=env,
            text=True,
            timeout=5,
        )

    # Load an authentication cookie before Xvfb picks its private display number.
    grant(":9999")
    command = [
        "Xvfb",
        "-displayfd",
        "1",
        "-auth",
        env["XAUTHORITY"],
        "-screen",
        "0",
        "1440x900x24",
        "-nolisten",
        "tcp",
        "-noreset",
    ]
    with running(command, env, subprocess.PIPE) as xvfb:
        display = read_ready(xvfb)
        if not display.isdecimal():
            raise RuntimeError("Xvfb returned an invalid display")
        env["DISPLAY"] = ":" + display
        grant(env["DISPLAY"])
        with running(
            ["dbus-daemon", "--session", "--nofork", "--print-address=1"], env, subprocess.PIPE
        ) as bus:
            env["DBUS_SESSION_BUS_ADDRESS"] = read_ready(bus)
            yield env


def _matches_helper(obs: subprocess.Popen, helper: Path, pid: int) -> bool:
    # Signal only a running direct child whose executable is our staged binary.
    if obs.poll() is not None:
        return False
    try:
        _, sep, rest = Path(f"/proc/{pid}/stat").read_text().rpartition(")")
        fields = rest.split()
        if not sep or len(fields) < 2 or fields[0] in {"Z", "X"} or int(fields[1]) != obs.pid:
            return False
        return Path(f"/proc/{pid}/exe").samefile(helper)
    except (OSError, ValueError):
        return False


def helper_pid(obs: subprocess.Popen, helper: Path) -> int | None:
    """Return the unique live helper PID directly parented by obs, or None."""
    if obs.poll() is not None:
        return None
    children: set[int] = set()
    # Read every OBS thread's children list because helper processes may spawn off-main-thread.
    for path in Path(f"/proc/{obs.pid}/task").glob("*/children"):
        try:
            children.update(int(token) for token in path.read_text().split())
        except (OSError, ValueError):
            continue
    matches = sorted(pid for pid in children if _matches_helper(obs, helper, pid))
    if not matches:
        return None
    if len(matches) > 1:
        raise RuntimeError(
            f"Expected at most one {helper.name} child of OBS {obs.pid}, found {matches}"
        )
    return matches[0]


def kill_helper(obs: subprocess.Popen, helper: Path, pid: int) -> None:
    """Terminate a verified helper child of obs using a pidfd to avoid PID-reuse races."""
    # Open the pidfd before rechecking parent/exe so signals stay bound to this process instance.
    pidfd = os.pidfd_open(pid)
    try:
        if select.select([pidfd], [], [], 0)[0] or not _matches_helper(obs, helper, pid):
            raise ProcessLookupError(f"PID {pid} is not a live {helper.name} child of OBS {obs.pid}")
        signal.pidfd_send_signal(pidfd, signal.SIGKILL)
        if not select.select([pidfd], [], [], 5.0)[0]:
            raise TimeoutError(f"Helper PID {pid} did not exit after SIGKILL")
    finally:
        os.close(pidfd)


def run(plugin, settings, locale, captures, check_gpu):
    with tempfile.TemporaryDirectory(prefix="oms-gpui-") as folder:
        home = Path(folder)
        module, _ = stage(home, plugin)
        helper = module / "obs-multistream-settings"
        shutil.copy(settings, helper)
        helper.chmod(0o700)
        for name in ("user.ini", "global.ini"):
            path = home / ".config/obs-studio" / name
            path.write_text(path.read_text().replace("[General]\n", f"[General]\nLanguage={locale}\n"))
        log = home / "run.log"
        command = ["obs", "--multi", "--disable-updater", "--disable-missing-files-check", "--verbose"]
        with desktop(home) as env, log.open("w") as out, running(command, env, out) as obs:

            def xdo(*args, check=True):
                return subprocess.run(
                    ["xdotool", *args], env=env, text=True, capture_output=True, check=check, timeout=5
                ).stdout.strip()

            def visible(title, owner):
                if obs.poll() is not None:
                    raise RuntimeError("OBS exited while waiting for a window")
                windows = xdo(
                    "search",
                    "--onlyvisible",
                    "--all",
                    "--pid",
                    str(owner),
                    "--name",
                    title,
                    check=False,
                ).splitlines()
                return windows[0] if windows else None

            def capture(window, label):
                if captures:
                    captures.mkdir(parents=True, exist_ok=True)
                    image = subprocess.check_output(
                        ["import", "-window", window, "PNG:-"], env=env, timeout=10
                    )
                    (captures / f"{locale}-{label}.png").write_bytes(image)

            def open_settings():
                xdo(
                    "windowfocus", main, "key", "--clearmodifiers", "alt+t", "sleep", "0.25", "key", "m"
                )
                child = wait(lambda: helper_pid(obs, helper), "No GPUI child")
                window = wait(
                    lambda: visible("OBS Multistream", child),
                    "No settings window for the verified child",
                )
                actual = xdo("getwindowname", window)
                if actual != LOCALES[locale]:
                    raise RuntimeError(f"Wrong language for {locale}: {actual!r}")
                xdo("windowfocus", window)
                return window, child

            def add_and_save(window, count):
                xdo("windowfocus", window, "key", "--clearmodifiers", "ctrl+n", "sleep", "0.45")
                # A new draft focuses and selects its name. Traverse five platforms and three protocols to reach the endpoint.
                xdo("key", "--clearmodifiers", "--delay", "50", *(["Tab"] * 9))
                capture(window, f"draft-{count}")
                endpoint = f"rtmps://127.0.0.1:1/synthetic-{count}"
                xdo("type", "--delay", "22", endpoint)
                xdo("key", "--clearmodifiers", "ctrl+s", "sleep", ".5")

                def committed():
                    if helper_pid(obs, helper) is None:
                        raise RuntimeError("GPUI died during save")
                    directory = home / ".config/obs-studio/plugin_config/obs-multistream/profiles"
                    for candidate in directory.glob("*.json"):
                        doc = json.loads(candidate.read_bytes())
                        config = doc["config"]
                        if config["revision"] != count or len(config["targets"]) != count:
                            continue
                        targets = config["targets"]
                        expected = [
                            f"rtmps://127.0.0.1:1/synthetic-{index}" for index in range(1, count + 1)
                        ]
                        if [item["endpoint"] for item in targets] != expected:
                            raise AssertionError("Destination list did not survive restart")
                        if doc["active"] or any(
                            t["protocol"] != "rtmps" or t["auto_start"] for t in targets
                        ):
                            raise AssertionError(
                                "Unexpected credential or auto-start in isolated profile"
                            )
                        return True

                wait(committed, "No matching committed destination", 5)
                capture(window, f"saved-{count}")

            try:
                wait(
                    lambda: "[obs-multistream] ready" in log.read_text(errors="replace"),
                    "Module not ready",
                    30,
                )
                main = wait(lambda: visible("Synthetic", obs.pid), "No synthetic profile window")
                time.sleep(0.6)
                window, pid = open_settings()
                time.sleep(1.2)

                capture(window, "empty")
                add_and_save(window, 1)

                kill_helper(obs, helper, pid)
                wait(lambda: not visible("OBS Multistream", pid), "Child window survived SIGKILL")
                time.sleep(0.5)
                second, new_pid = open_settings()
                if new_pid == pid:
                    raise RuntimeError("Second helper reused the killed process")
                time.sleep(0.8)
                capture(second, "restart")
                add_and_save(second, 2)
                if check_gpu:
                    # Pin the first real NVIDIA GPU using the drop-down, not a configuration edit.
                    xdo(
                        "windowfocus",
                        second,
                        "mousemove",
                        "--window",
                        second,
                        "90",
                        "149",
                        "click",
                        "1",
                    )
                    xdo("key", "--clearmodifiers", "ctrl+2", "sleep", "0.5")
                    xdo("mousemove", "--window", second, "582", "248", "click", "1", "sleep", "0.4")
                    capture(second, "gpu-open")
                    xdo("key", "--clearmodifiers", "Down", "Return", "sleep", "0.3")
                    xdo("key", "--clearmodifiers", "ctrl+s", "sleep", "0.3")
                    capture(second, "gpu-selected")

                    def gpu_pin():
                        directory = home / ".config/obs-studio/plugin_config/obs-multistream/profiles"
                        for file in directory.glob("*.json"):
                            doc = json.loads(file.read_bytes())["config"]
                            if doc["revision"] != 3:
                                continue
                            enc = doc["targets"][0]["encoding"]
                            value = enc["device"]
                            assert (
                                enc["encoder"] == "nvenc"
                                and value.startswith("nv-")
                                and len(value) == 67
                            )
                            assert all(c in "0123456789abcdef" for c in value[3:])
                            assert doc["targets"][1]["encoding"]["device"] is None
                            return value

                    expected = wait(
                        gpu_pin, "No stable GPU selection saved by the native settings window", 6
                    )
                    kill_helper(obs, helper, new_pid)
                    wait(
                        lambda: not visible("OBS Multistream", new_pid),
                        "Old GPUI window remained visible",
                    )
                    second, new_pid = open_settings()
                    xdo("windowfocus", second, "key", "--clearmodifiers", "ctrl+2", "sleep", "1.0")
                    xdo("key", "--clearmodifiers", "ctrl+shift+l", "sleep", "0.5")
                    capture(second, "gpu-reopened")
                    xdo("mousemove", "--window", second, "590", "248", "click", "1", "sleep", "0.35")
                    capture(second, "gpu-reopened-menu")
                    xdo("key", "--clearmodifiers", "Escape", "sleep", "0.2")
                    assert gpu_pin() == expected
                    print(
                        f"PASS {locale} · actual CUDA choice retained across helper restart", flush=True
                    )
                # Saving rebuilds the focused field. Ctrl+W must still reach the settings window.
                descriptor = os.pidfd_open(new_pid)
                try:
                    xdo("windowfocus", second, "key", "--clearmodifiers", "ctrl+w")
                    if not select.select([descriptor], [], [], 5)[0]:
                        raise RuntimeError("Clean settings close failed after Ctrl+S")
                finally:
                    os.close(descriptor)
                wait(
                    lambda: not visible("OBS Multistream", new_pid),
                    "Settings window remained after close",
                )
                xdo("windowfocus", main, "key", "--clearmodifiers", "ctrl+q")
                if obs.wait(timeout=20) != 0 or "[obs-multistream] stopped" not in log.read_text(
                    errors="replace"
                ):
                    raise RuntimeError("OBS failed to shut down")
            except BaseException:
                for line in log.read_text(errors="replace").splitlines():
                    if "[obs-multistream]" in line:
                        print(line)
                raise
        print(f"PASS {locale} · save, helper SIGKILL, reopen, save, Ctrl+W and OBS quit", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("plugin", type=Path)
    parser.add_argument("settings", type=Path)
    parser.add_argument("--locale", choices=LOCALES, nargs="+", default=list(LOCALES))
    parser.add_argument("--captures", type=Path)
    parser.add_argument(
        "--check-gpu", action="store_true", help="Require an actual NVENC GPU and save it via GPUI"
    )
    opts = parser.parse_args()
    for code in opts.locale:
        run(opts.plugin, opts.settings, code, opts.captures, opts.check_gpu)
