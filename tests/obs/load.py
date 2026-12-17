"""Exercise the built native library and an isolated OBS Studio on Linux."""

import argparse
import ctypes
from contextlib import ExitStack
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time


def stage(home, plugin):
    config = home / ".config" / "obs-studio"
    profile = config / "basic/profiles/Synthetic"
    scenes = config / "basic/scenes"
    module = home / ".local/share/obs-studio/plugins/obs-multistream"
    for directory in [profile, scenes, module / "data", home / ".runtime"]:
        directory.mkdir(parents=True, exist_ok=True, mode=0o700)
    shutil.copy(plugin, module / "obs-multistream.so")
    for path in ["user.ini", "global.ini"]:
        (config / path).write_text(
            "[General]\nFirstRun=false\nLastVersion=553648131\n"
            "[Basic]\nProfile=Synthetic\nProfileDir=Synthetic\n"
            "SceneCollection=Test\nSceneCollectionFile=Test\n"
            "[BasicWindow]\nPreviewEnabled=false\n"
        )
    (profile / "basic.ini").write_text(
        "[General]\nName=Synthetic\n[Video]\nBaseCX=1280\nBaseCY=720\n"
        "OutputCX=1280\nOutputCY=720\nFPSCommon=30\nFPSType=0\n"
        "[Audio]\nSampleRate=48000\nChannelSetup=Stereo\n"
    )
    (scenes / "Test.json").write_text(
        '{"name":"Test","current_scene":"Test","current_program_scene":"Test",'
        '"sources":[{"id":"scene","name":"Test","settings":{"items":[]}}],'
        '"scene_order":[{"name":"Test"}],"DesktopAudioDevice1":null,"AuxAudioDevice1":null}'
    )
    return module, profile


def environment(home):
    # Keep all generated scenes, profiles and plugin lookup paths isolated from the user's OBS.
    result = {
        k: os.environ[k]
        for k in ("DISPLAY", "XAUTHORITY", "PATH", "DBUS_SESSION_BUS_ADDRESS", "LD_LIBRARY_PATH")
        if k in os.environ
    }
    result.update(
        HOME=str(home),
        XDG_CONFIG_HOME=str(home / ".config"),
        XDG_DATA_HOME=str(home / ".local/share"),
        XDG_CACHE_HOME=str(home / ".cache"),
        XDG_RUNTIME_DIR=str(home / ".runtime"),
        PULSE_SERVER="unix:" + str(home / "no-pulse"),
        QT_QPA_PLATFORM="xcb",
        LANG="C.UTF-8",
    )
    return result


def check_symbols(plugin):
    """Load the actual artifact. Only a running OBS host may initialize the plugin."""
    with ExitStack() as search:
        if os.name == "nt":
            # Search only SDK bins from this build. Do not change the machine's DLL search path.
            for prefix in os.environ.get("CMAKE_PREFIX_PATH", "").split(os.pathsep):
                if not Path(prefix).is_absolute():
                    continue
                for child in ("bin/64bit", "bin"):
                    directory = Path(prefix) / child
                    if directory.is_dir():
                        search.enter_context(os.add_dll_directory(str(directory)))
        lib = ctypes.CDLL(str(plugin.resolve(strict=True)))
        lib.obs_module_name.restype = ctypes.c_char_p
        lib.obs_module_ver.restype = ctypes.c_uint32
        if lib.obs_module_name() != b"OBS Multistream" or lib.obs_module_ver() >> 24 != 33:
            raise RuntimeError("Unexpected module identity or libobs API version")
        for symbol in (
            "obs_module_set_pointer",
            "obs_module_description",
            "obs_module_load",
            "obs_module_unload",
        ):
            getattr(lib, symbol)


def run(plugin):
    check_symbols(plugin)
    with tempfile.TemporaryDirectory(prefix="oms-test-") as folder:
        home = Path(folder)
        stage(home, plugin)
        log = home / "run.log"
        with (
            log.open("w") as output,
            subprocess.Popen(
                ["obs", "--multi", "--disable-updater", "--disable-missing-files-check", "--verbose"],
                env=environment(home),
                stdout=output,
                stderr=subprocess.STDOUT,
            ) as process,
        ):
            try:
                window = None
                for _ in range(200):
                    if process.poll() is not None:
                        break
                    ids = subprocess.run(
                        [
                            "xdotool",
                            "search",
                            "--onlyvisible",
                            "--all",
                            "--pid",
                            str(process.pid),
                            "--name",
                            "Profile: Synthetic",
                        ],
                        capture_output=True,
                        text=True,
                        check=False,
                    ).stdout.splitlines()
                    if ids and "[obs-multistream] ready" in log.read_text(errors="replace"):
                        window = ids[0]
                        break
                    time.sleep(0.1)
                if window is None:
                    raise RuntimeError("No live test window with plugin ready")
                subprocess.run(["xdotool", "windowfocus", window, "key", "ctrl+q"], check=True)
                assert process.wait(timeout=20) == 0
                assert "[obs-multistream] stopped" in log.read_text(errors="replace")
            except BaseException:
                process.kill()
                for line in log.read_text(errors="replace").splitlines():
                    if "obs-multistream" in line:
                        print(line)
                raise
        print("OBS loaded the native module, initialized its dock and shut down cleanly.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("plugin", type=Path)
    parser.add_argument("--check-abi", action="store_true", help="load the module without starting OBS")
    args = parser.parse_args()
    if args.check_abi:
        check_symbols(args.plugin)
        print("Loaded the staged OBS 33 module and resolved its entry points.")
    else:
        run(args.plugin)
