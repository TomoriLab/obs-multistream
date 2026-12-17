"""Exercise a late join, an intentional TCP reset, automatic recovery and a dock stop."""

import subprocess
import time

from loopback import xdo, wait_for
from rtmps import obs_pid

JOIN_ID = "join-probe"


def join_target(existing, server):
    # Share the active RTMP video/audio pair. This extra destination must never auto-start.
    return dict(
        existing, id=JOIN_ID, name="Join probe", endpoint=server, auto_start=False, retry_limit=1
    )


class DockControl:
    """Drive only the floating test dock on the disposable display created by endurance.py."""

    def __init__(self, client, captures):
        self.pid = str(obs_pid(client.process))
        self.captures = captures
        if self.captures:
            self.captures.mkdir(parents=True, exist_ok=True)
        # The disposable English OBS profile places this plugin last in the Docks menu.
        xdo("windowfocus", client.window, "key", "--clearmodifiers", "alt+d", "sleep", "0.4")
        xdo("key", "Up", "sleep", "0.2", "key", "Return")
        self.window = wait_for(self.find, "Multistream dock did not open", 4)
        xdo("windowsize", self.window, "480", "650", "windowmove", self.window, "25", "25")
        time.sleep(0.3)
        self.capture("before")

    def find(self):
        return xdo(
            "search",
            "--onlyvisible",
            "--all",
            "--pid",
            self.pid,
            "--name",
            "^Multistream$",
            check=False,
        )

    def capture(self, stage):
        if self.captures:
            subprocess.run(
                ["import", "-window", self.window, str(self.captures / f"dock-{stage}.png")],
                check=True,
                timeout=4,
            )

    def __call__(self):
        if self.find() != self.window:
            raise RuntimeError("Synthetic OBS dock disappeared")
        self.capture("recovered")
        xdo(
            "windowfocus", self.window, "mousemove", "--window", self.window, "425", "320", "click", "1"
        )


class JoinProbe:
    """The three protected outputs stay live throughout every observation."""

    def __init__(self, client, peer, target, *, interval, stop):
        self.client = client
        self.peer = peer
        self.target = target
        self.interval = interval
        self.stop = stop
        self.phase = "idle"
        self.next_start = 15
        self.deadline = 0
        self.completed = 0
        self.retry_seen = False
        self.max_recovery = 0
        self.max_stop = 0

    def tick(self, row, elapsed, remaining):
        if self.peer.error:
            raise self.peer.error
        if row["id"] != JOIN_ID:
            raise RuntimeError("Unexpected probe target")
        state = row["state"]
        expected = self.completed * 2
        if self.phase == "idle":
            if state != "idle" or self.peer.attempts != expected:
                raise RuntimeError("Probe rejoined without an explicit start")
            if elapsed < self.next_start or remaining < 35:
                return
            if not row["has_key"]:
                self.client.enter_key(self.target)
            self.client.command({"start": [JOIN_ID]})
            self.phase = "join"
            self.deadline = elapsed + 14
            return
        if elapsed >= self.deadline or state == "failed" or self.peer.attempts > expected + 2:
            raise RuntimeError(f"Probe failed during {self.phase}, state={state}")
        # Require enough payload to decode an independent sample after OBS stops.
        receiving = state == "live" and self.peer.received and self.peer.received[-1] >= 1_600_000
        if self.phase == "join" and receiving and self.peer.published == expected + 1:
            self.retry_seen = False
            self.reset_at = elapsed
            self.peer.drop.set()
            self.phase = "retry"
            self.deadline = elapsed + 16
        elif self.phase == "retry":
            self.retry_seen |= state == "retry"
            if receiving and self.peer.published == expected + 2:
                if not self.retry_seen:
                    raise RuntimeError("Probe failed to enter retry after reset")
                self.max_recovery = max(self.max_recovery, elapsed - self.reset_at)
                self.client.expected_join_stop = True
                self.stop()
                self.stop_at = elapsed
                self.phase = "stop"
                self.deadline = elapsed + 5
        elif self.phase == "stop" and state == "idle" and self.peer.finished == expected + 2:
            self.max_stop = max(self.max_stop, elapsed - self.stop_at)
            self.completed += 1
            self.phase = "idle"
            self.next_start += self.interval
            # Keep only the first and latest complete pair. Each probe writes its own files.
            if self.completed > 2:
                for path in self.peer.paths[-4:-2]:
                    path.unlink()

    def finish(self):
        if (
            not self.completed
            or self.phase != "idle"
            or not (
                self.peer.attempts == self.peer.published == self.peer.finished == 2 * self.completed
            )
        ):
            raise RuntimeError("Incomplete late-join and recovery cycle")
        return dict(
            cycles=self.completed,
            publishes=self.peer.published,
            reset_to_media_sample_s=round(self.max_recovery, 3),
            stop_to_idle_s=round(self.max_stop, 3),
        )

    def clips(self):
        return [(path, 1280, 1) for path in self.peer.paths if path.is_file()]
