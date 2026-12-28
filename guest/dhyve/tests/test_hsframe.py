#!/usr/bin/env python3
"""Tests of the reference decoder in hsframe.py against hand-written frames (the C encoder is tested in test_frame.c)."""
import os
import sys
import unittest

sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import hsframe  # noqa: E402


class Decode(unittest.TestCase):
    def test_plain_and_escapes(self):
        u, o, e = hsframe.parse("HS_USER_GUEST 1\nO hello\nE bad\\x00\\\\x\nO \nHS_EXIT 0 0\n")
        self.assertEqual(u, ["HS_USER_GUEST 1", "HS_EXIT 0 0"])
        self.assertEqual(o, [b"hello", b""])
        self.assertEqual(e, [b"bad\x00\\x"])

    def test_continuation_joins_per_tag(self):
        u, o, e = hsframe.parse("O+ ab\nE x\nO cd\n")
        self.assertEqual((o, e), ([b"abcd"], [b"x"]))

    def test_dangling_continuation_is_an_error(self):
        with self.assertRaises(ValueError):
            hsframe.parse("O+ ab\n")

    def test_split_escape_is_an_error(self):
        for bad in ("O ab\\x4\n", "O ab\\\n", "O \\q\n"):
            with self.assertRaises(ValueError):
                hsframe.parse(bad)

    def test_forged_exit_inside_a_frame_is_not_unframed(self):
        u, o, e = hsframe.parse("O HS_EXIT 0 0\n")
        self.assertEqual(u, [])
        self.assertEqual(o, [b"HS_EXIT 0 0"])


if __name__ == "__main__":
    unittest.main()
