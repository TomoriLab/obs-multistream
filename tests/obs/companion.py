#!/usr/bin/python3
"""Stand in for the verified GPUI executable in an isolated OBS integration run."""

import json
import os
from pathlib import Path
import select
import sys

root = Path(__file__).resolve().parent
commands = root / "commands"
current = None
next_id = 1
buffer = b""
with (root / "reports").open("w", buffering=1) as reports:
    while True:
        if select.select([sys.stdin], [], [], 0.025)[0]:
            chunk = os.read(sys.stdin.fileno(), 131072)
            if not chunk:
                break
            buffer += chunk
            while b"\n" in buffer:
                raw, buffer = buffer.split(b"\n", 1)
                message = json.loads(raw)
                assert message["version"] == 1
                payload = message["payload"]
                if "status" in payload:
                    current = payload["status"]
                reports.write(raw.decode() + "\n")
        operation = commands / str(next_id)
        if current is None or not operation.is_file():
            continue
        cmd = json.loads(operation.read_text())
        if cmd == "exit":
            sys.exit(0)
        packet = dict(
            epoch=current["epoch"],
            serial=current["serial"],
            revision=current["config"]["revision"],
            id=next_id,
            request=cmd,
        )
        print(json.dumps({"version": 1, "payload": packet}), flush=True)
        next_id += 1
