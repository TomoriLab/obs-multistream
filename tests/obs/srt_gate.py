"""Transparent, loopback-only SRT relay for synthetic OBS integration tests."""

from collections import Counter
from hashlib import blake2s
import select
import socket
import struct
import threading
import time

HOST = "127.0.0.1"

# SRT caller/listener handshakes and rejection values are defined in the SRT wire format.
# https://datatracker.ietf.org/doc/html/draft-sharabayko-srt-01#section-4.3.1
INDUCTION, CONCLUSION, BAD_SECRET = 1, 0xFFFFFFFF, 1010


def handshake(packet):
    if len(packet) < 16:
        raise ValueError("Truncated SRT header")
    if packet[:4] != b"\x80\x00\x00\x00":
        return None
    if len(packet) < 40:
        raise ValueError("Missing SRT request type")
    return struct.unpack_from("!I", packet, 36)[0]


def nak_ranges(packet):
    """Decode the SRT loss list without expanding untrusted sequence intervals."""
    if len(packet) < 20 or len(packet) % 4:
        raise ValueError("Malformed SRT negative acknowledgment")
    words = (word for (word,) in struct.iter_unpack("!I", packet[16:]))
    for word in words:
        start = end = word & 0x7FFFFFFF
        if word & 0x80000000:
            end = next(words, None)
            if end is None or end & 0x80000000:
                raise ValueError("Malformed SRT loss range")
        yield start, end


def fingerprint(packet):
    # The retry flag and packet timestamp can change. The message, key and ciphertext must match.
    return packet[4] & ~4, packet[5:8], blake2s(packet[16:], digest_size=16).digest()


class Trace:
    """Keep counters, sequence IDs and digests only. Never store raw media or stream identifiers."""

    def __init__(self):
        self.stats = Counter()
        self.cancelled = self.drop_next = False
        self.dropped, self.recovered = set(), set()
        self.requested, self.acked = set(), set()
        self.fingerprints, self.started = {}, {}

    def observe(self, packet, reply):
        """Return whether the relay should forward this original datagram."""
        kind = handshake(packet)
        if kind in (INDUCTION, CONCLUSION):
            phase = "induction" if kind == INDUCTION else "conclusion"
            self.stats[("server_" if reply else "client_") + phase] += 1
            if self.cancelled and not reply:
                self.stats["post_cancel_" + phase] += 1
        elif reply and kind is not None:
            self.stats[f"rejection_{kind}"] += 1
        elif reply and packet[:2] == b"\x80\x03":
            self.stats["naks"] += 1
            for start, end in nak_ranges(packet):
                for seq in self.dropped:
                    if (seq - start) % 2**31 <= (end - start) % 2**31:
                        self.requested.add(seq)
            self.stats["requested"] = len(self.requested)
        elif reply and packet[:2] == b"\x80\x02" and self.recovered:
            # The receiver's ACK identifies its first unacknowledged 31-bit sequence.
            ack = struct.unpack_from("!I", packet, 16)[0]
            for seq in self.recovered:
                if 0 < (ack - seq) % 2**31 < 2**30:
                    self.acked.add(seq)
            self.stats["acked"] = len(self.acked)
        elif not reply and packet[:2] == b"\x80\x07":
            self.stats["drop_requests"] += 1
        elif not reply and packet[:2] == b"\x80\x05":
            self.stats["shutdown"] += 1
        elif not reply and packet[0] & 0x80 == 0:
            if len(packet) == 16 or packet[4] & 0x18 == 0x18:
                raise ValueError("Invalid SRT payload or key selector")
            self.stats["data_packets"] += 1
            if not packet[4] & 4:
                self.stats["original_packets"] += 1
            self.stats["data_bytes"] += len(packet) - 16
            if self.cancelled:
                self.stats["post_cancel_data"] += 1
            if packet[4] & 0x18:
                self.stats["encrypted_packets"] += 1
            elif (
                len(packet) > 16
                and (len(packet) - 16) % 188 == 0
                and all(sync == 0x47 for sync in packet[16::188])
            ):
                self.stats["ts_packets"] += (len(packet) - 16) // 188
            seq = struct.unpack_from("!I", packet)[0]
            if seq in self.dropped:
                if not packet[4] & 4 or self.fingerprints[seq] != fingerprint(packet):
                    raise ValueError("SRT retransmission flag, message or payload mismatch")
                if seq not in self.recovered:
                    latency = (time.monotonic() - self.started[seq]) * 1000
                    self.stats["max_recovery_ms"] = round(
                        max(self.stats["max_recovery_ms"], latency), 2
                    )
                self.recovered.add(seq)
                self.stats["recovered"] = len(self.recovered)
            elif self.drop_next and not packet[4] & 4:
                # Drop each selected first transmission once, never its retransmission.
                self.drop_next = False
                self.dropped.add(seq)
                self.fingerprints[seq] = fingerprint(packet)
                self.started[seq] = time.monotonic()
                self.stats["dropped"] = len(self.dropped)
                return False
        return True


class Gate:
    """Hold one genuine response until the controller has acknowledged stop."""

    def __init__(self, port, phase=INDUCTION):
        self.listener = (HOST, port)
        self.socket = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        self.socket.bind((HOST, 0))
        self.server = f"srt://{HOST}:{self.socket.getsockname()[1]}"
        self.phase = phase
        self.held = threading.Event()
        self.release = threading.Event()
        self.forwarded = threading.Event()
        self.stop = threading.Event()
        self.lock = threading.Lock()
        self.trace = Trace()
        self.error = None
        self.thread = threading.Thread(target=self.relay)

    def __enter__(self):
        self.thread.start()
        return self

    def __exit__(self, *_):
        self.finish()

    def finish(self):
        self.stop.set()
        self.thread.join(timeout=2)
        self.socket.close()
        if self.thread.is_alive():
            raise TimeoutError("SRT relay did not stop")
        if self.error:
            raise self.error

    @property
    def stats(self):
        with self.lock:
            return self.trace.stats.copy()

    def mark_cancelled(self):
        with self.lock:
            self.trace.cancelled = True

    def lose_one(self):
        with self.lock:
            self.trace.drop_next = True

    def verify_recovery(self):
        with self.lock:
            trace = self.trace
            assert len(trace.dropped) == 2
            assert trace.requested == trace.recovered == trace.acked == trace.dropped
            assert not trace.stats["drop_requests"]
            return sorted(trace.recovered)

    def relay(self):
        caller = held = None
        try:
            while True:
                if held is not None and self.release.is_set():
                    self.socket.sendto(held, caller)
                    held = None
                    self.forwarded.set()
                if not select.select([self.socket], [], [], 0.01)[0]:
                    # Drain queued datagrams after OBS has exited before taking the final snapshot.
                    if self.stop.is_set():
                        return
                    continue
                packet, address = self.socket.recvfrom(65535)
                if address[0] != HOST or address == self.socket.getsockname():
                    raise AssertionError("Unexpected sender")
                reply = address == self.listener
                if not reply:
                    if caller is None:
                        caller = address
                    elif address != caller:
                        raise AssertionError("Unexpected second SRT caller")
                if caller is None:
                    raise AssertionError("Unexpected listener packet")
                with self.lock:
                    if not self.trace.observe(packet, reply):
                        continue
                if reply and handshake(packet) == self.phase and not self.release.is_set():
                    # Duplicate responses must not let the handshake bypass the gate.
                    if held is None:
                        held = packet
                        self.held.set()
                    continue
                self.socket.sendto(packet, caller if reply else self.listener)
        except Exception as error:
            self.error = error
            self.held.set()
            self.forwarded.set()
