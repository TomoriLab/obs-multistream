"""Standalone unit tests for in-memory SRT gate tracing and packet inspection."""

import struct
import unittest

from srt_gate import BAD_SECRET, CONCLUSION, INDUCTION, Trace, handshake


def make_handshake(kind: int, size: int = 48) -> bytes:
    packet = bytearray(size)
    packet[0:4] = b"\x80\x00\x00\x00"
    struct.pack_into("!I", packet, 36, kind)
    return bytes(packet)


def make_data(seq: int, payload: bytes, flags: int = 0) -> bytes:
    header = bytearray(16)
    struct.pack_into("!I", header, 0, seq & 0x7FFFFFFF)
    header[4] = flags
    return bytes(header) + payload


class TestSrtGate(unittest.TestCase):
    def test_handshake_parsing_and_malformed_headers(self):
        self.assertEqual((INDUCTION, CONCLUSION, BAD_SECRET), (1, 0xFFFFFFFF, 1010))
        self.assertEqual(handshake(make_handshake(INDUCTION)), INDUCTION)
        self.assertEqual(handshake(make_handshake(CONCLUSION)), CONCLUSION)
        self.assertEqual(handshake(make_handshake(BAD_SECRET)), BAD_SECRET)
        self.assertIsNone(handshake(make_data(1, b"synthetic")))
        self.assertIsNone(handshake(b"\x80\x01" + b"\x00" * 14))
        for bad in (b"", b"\x00" * 15, b"\x80\x00\x00\x00" + b"\x00" * 35):
            with self.assertRaises(ValueError):
                handshake(bad)

    def test_handshake_stats_and_rejection(self):
        trace = Trace()
        self.assertTrue(trace.observe(make_handshake(INDUCTION), reply=False))
        self.assertTrue(trace.observe(make_handshake(INDUCTION), reply=True))
        self.assertTrue(trace.observe(make_handshake(CONCLUSION), reply=False))
        self.assertTrue(trace.observe(make_handshake(CONCLUSION), reply=True))
        self.assertTrue(trace.observe(make_handshake(BAD_SECRET), reply=True))
        self.assertEqual(trace.stats["client_induction"], 1)
        self.assertEqual(trace.stats["server_induction"], 1)
        self.assertEqual(trace.stats["client_conclusion"], 1)
        self.assertEqual(trace.stats["server_conclusion"], 1)
        self.assertEqual(trace.stats["rejection_1010"], 1)

    def test_data_ts_and_encrypted_accounting(self):
        trace = Trace()
        ts_payload = (b"\x47" + b"\x00" * 187) * 2
        self.assertTrue(trace.observe(make_data(10, ts_payload), reply=False))
        self.assertTrue(trace.observe(make_data(11, ts_payload, flags=0x08), reply=False))
        self.assertTrue(trace.observe(make_data(12, ts_payload), reply=True))
        self.assertEqual(trace.stats["data_packets"], 2)
        self.assertEqual(trace.stats["data_bytes"], len(ts_payload) * 2)
        self.assertEqual(trace.stats["ts_packets"], 2)
        self.assertEqual(trace.stats["encrypted_packets"], 1)

    def test_reserved_key_selector_and_truncated_data(self):
        trace = Trace()
        for packet in (make_data(1, b"data", flags=0x18), make_data(2, b"")):
            with self.assertRaises(ValueError):
                trace.observe(packet, reply=False)

    def test_recovery_requires_identical_ciphertext_message_and_retransmit_flag(self):
        trace = Trace()
        trace.drop_next = True
        self.assertFalse(trace.observe(make_data(2, b"data", flags=0x08), reply=False))
        for flags, payload in [(0x08, b"data"), (0x0C, b"diff"), (0x0D, b"data"), (0x14, b"data")]:
            with self.assertRaises(ValueError):
                trace.observe(make_data(2, payload, flags=flags), reply=False)
        self.assertFalse(trace.recovered)
        self.assertTrue(trace.observe(make_data(2, b"data", flags=0x0C), reply=False))
        self.assertEqual(trace.recovered, {2})

    def test_nak_and_cumulative_ack_cover_the_lost_sequence_including_wraparound(self):
        trace = Trace()
        ack = b"\x80\x02" + bytes(14)
        nak = b"\x80\x03" + bytes(14)
        for seq in (2, 0x7FFFFFFF):
            trace.drop_next = True
            self.assertFalse(trace.observe(make_data(seq, b"data"), reply=False))
        trace.observe(nak + struct.pack("!I", 1), reply=True)
        self.assertFalse(trace.requested)
        trace.observe(nak + struct.pack("!III", 2, 0xFFFFFFFE, 0), reply=True)
        self.assertEqual(trace.requested, trace.dropped)
        trace.observe(make_data(0x7FFFFFFF, b"data", flags=4), reply=False)
        trace.observe(ack + struct.pack("!I", 0x7FFFFFFF), reply=True)
        self.assertFalse(trace.acked)
        trace.observe(ack + struct.pack("!I", 0), reply=True)
        self.assertEqual(trace.acked, {0x7FFFFFFF})
        trace.observe(make_data(2, b"data", flags=4), reply=False)
        trace.observe(ack + struct.pack("!I", 3), reply=True)
        self.assertEqual(trace.acked, trace.dropped)
        with self.assertRaises(ValueError):
            trace.observe(nak + struct.pack("!I", 0x80000001), reply=True)

    def test_post_cancel_observation_continues(self):
        trace = Trace()
        self.assertTrue(trace.observe(make_handshake(INDUCTION), reply=False))
        trace.cancelled = True
        self.assertTrue(trace.observe(make_handshake(INDUCTION), reply=False))
        self.assertTrue(trace.observe(make_handshake(CONCLUSION), reply=False))
        self.assertTrue(trace.observe(make_data(20, b"\x01" * 32), reply=False))
        self.assertEqual(trace.stats["client_induction"], 2)
        self.assertEqual(trace.stats["client_conclusion"], 1)
        self.assertEqual(trace.stats["data_packets"], 1)
        self.assertEqual(trace.stats["data_bytes"], 32)
        self.assertEqual(trace.stats["post_cancel_induction"], 1)
        self.assertEqual(trace.stats["post_cancel_conclusion"], 1)
        self.assertEqual(trace.stats["post_cancel_data"], 1)

    def test_drop_next_and_retransmit_recovery(self):
        trace = Trace()
        payload = b"\x02" * 24
        self.assertTrue(trace.observe(make_data(100, payload), reply=False))
        trace.drop_next = True
        self.assertTrue(trace.observe(make_data(100, payload, flags=0x04), reply=False))
        self.assertTrue(trace.drop_next)
        self.assertFalse(trace.observe(make_data(101, payload), reply=False))
        self.assertFalse(trace.drop_next)
        self.assertEqual(trace.dropped, {101})
        self.assertEqual(trace.recovered, set())
        self.assertTrue(trace.observe(make_data(102, payload), reply=False))
        self.assertTrue(trace.observe(make_data(101, payload, flags=0x04), reply=False))
        self.assertEqual(trace.recovered, {101})


if __name__ == "__main__":
    unittest.main()
