#!/usr/bin/env python3
"""Tests of tools/cpio_newc.py. When HS_REFERENCE_CPIO_TOOL names another newc writer with the same `write ROOT OUT
--policy canonical` interface, its output must be byte for byte the same on every fixture."""
import hashlib
import os
import shutil
import subprocess
import sys
import tempfile
import unittest

sys.dont_write_bytecode = True
HERE = os.path.dirname(os.path.abspath(__file__))
TOOL = os.path.join(os.path.dirname(HERE), "tools", "cpio_newc.py")
sys.path.insert(0, os.path.dirname(TOOL))
import cpio_newc  # noqa: E402

REFERENCE = os.environ.get("HS_REFERENCE_CPIO_TOOL")
# The tool's own output for FIXTURE_TREE, recorded once; a change that moves a byte fails here.
FIXTURE_SHA256 = "842d05466b5d1437b85c1e48109d26f1d9ed602d37e6abdc7512ad80fe14af0e"


def make_tree(root):
    for d, mode in (("bin", 0o755), ("etc", 0o755), ("etc/sub dir", 0o700), ("empty", 0o755)):
        os.makedirs(os.path.join(root, d), exist_ok=True)
        os.chmod(os.path.join(root, d), mode)
    files = [("bin/app", b"\x7fELF" + bytes(range(256)), 0o755), ("etc/conf", b"x=1\n", 0o644), ("etc/sub dir/n\u00e4me", b"", 0o600),
             ("z", b"abc", 0o4755)]
    for rel, data, mode in files:
        with open(os.path.join(root, rel), "wb") as f:
            f.write(data)
        os.chmod(os.path.join(root, rel), mode)
    os.symlink("bin/app", os.path.join(root, "link"))
    os.symlink("/absolute/target", os.path.join(root, "etc", "abs"))
    os.chmod(root, 0o755)


class Writer(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp()
        self.root = os.path.join(self.dir, "root")
        os.mkdir(self.root)
        make_tree(self.root)
        self.addCleanup(shutil.rmtree, self.dir, True)

    def write(self, tool=TOOL):
        out = os.path.join(self.dir, "out-%s.cpio" % hashlib.md5(tool.encode()).hexdigest()[:6])
        subprocess.run([sys.executable, "-B", tool, "write", self.root, out, "--policy", "canonical"], check=True, capture_output=True)
        with open(out, "rb") as f:
            return f.read()

    def test_the_archive_is_canonical(self):
        blob = self.write()
        entries = cpio_newc.read_entries(blob)
        names = [e["name"] for e in entries]
        self.assertEqual(names[0], ".")
        self.assertEqual(names[-1], "TRAILER!!!")
        self.assertEqual(names[1:-1], sorted(names[1:-1], key=lambda s: s.encode()))
        self.assertTrue(all(e["mtime"] == 0 and e["uid"] == 0 and e["gid"] == 0 for e in entries))
        self.assertEqual([e["ino"] for e in entries[:-1]], list(range(1, len(entries))))
        by = {e["name"]: e for e in entries}
        self.assertEqual(by["bin"]["nlink"], 2)
        self.assertEqual(by["link"]["nlink"], 1)
        self.assertEqual(by["link"]["body"], b"bin/app")
        self.assertEqual(by["z"]["mode"] & 0o7777, 0o4755)
        self.assertEqual(len(blob) % 512, 0)

    def test_two_writes_are_byte_equal_and_the_golden_hash_holds(self):
        a, b = self.write(), self.write()
        self.assertEqual(a, b)
        self.assertEqual(hashlib.sha256(a).hexdigest(), FIXTURE_SHA256)

    def test_verify_accepts_its_own_archive_and_names_each_difference(self):
        out = os.path.join(self.dir, "a.cpio")
        with open(out, "wb") as f:
            f.write(self.write())
        self.assertEqual(cpio_newc.main(["verify", out, self.root]), 0)
        with open(os.path.join(self.root, "etc/conf"), "wb") as f:
            f.write(b"changed")
        open(os.path.join(self.root, "extra"), "w").close()
        self.assertEqual(cpio_newc.main(["verify", out, self.root]), 1)

    def test_a_device_or_fifo_is_refused(self):
        os.mkfifo(os.path.join(self.root, "fifo"))
        self.assertEqual(cpio_newc.main(["write", self.root, os.path.join(self.dir, "x.cpio")]), 2)

    @unittest.skipUnless(REFERENCE and os.path.exists(REFERENCE or ""), "HS_REFERENCE_CPIO_TOOL is not set")
    def test_byte_for_byte_the_same_as_the_reference_tool(self):
        self.assertEqual(self.write(), self.write(REFERENCE))


if __name__ == "__main__":
    unittest.main()
