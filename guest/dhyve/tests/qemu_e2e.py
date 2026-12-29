#!/usr/bin/env python3
"""End to end, for FUNCTION ONLY: the per-target image is built by the backend's own Rust code, booted in QEMU, and the
real console log is judged by the backend's own judge. It says nothing about dhyve: no checkpoint, no restore, no
deterministic time, and QEMU's timing is not the machine's.

What it needs (the test is skipped, with the list of what is missing, when any is absent):
  HS_E2E_BASE     the base initrd (busybox, hsctl3)          HS_E2E_KERNEL   an x86-64 Linux kernel image
  HS_E2E_CC       a static x86-64 musl C compiler            qemu-system-x86_64 on PATH (or HS_E2E_QEMU)
  HS_E2E_TOOL     the built `dhyve-user-tool`; when unset it is built with cargo (`--features driver`)
  HS_E2E_GUEST    the guest/dhyve folder to build the image from; defaults to the one this file is in
Run: python3 -B tests/qemu_e2e.py [-v] [TestName ...]   (a run for tests named on the command line fails when all of them were skipped)
         Scratch files go to a new folder under $TMPDIR and are removed
unless HS_E2E_KEEP=1. Each boot is capped and stopped by its own handle."""
import os
import re
import shutil
import subprocess
import sys
import tempfile
import unittest

sys.dont_write_bytecode = True
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import hstree  # noqa: E402
import qemu_boot  # noqa: E402

GUEST = os.environ.get("HS_E2E_GUEST") or os.path.dirname(HERE)
REPO = os.path.abspath(os.path.join(GUEST, "..", ".."))
MIB = 1024 * 1024
# QEMU's own trailing line when the machine powers off; the dhyve guest ends with hsctl3 and has no such line.
QEMU_POWER_LINE = re.compile(r"^\[\s*\d+\.\d+\] reboot: ")
CONTROL_RUNS = 3
HANG_BOOT_SECONDS = 40
OVERSIZE_FILES = 70  # of 1 MiB: more than the host will take
MANY_FILES = 40000   # more entries than the host will take
# What a prepare says when the tree did not unpack whole: the kernel's own line (when its log level shows it), the guest's
# recount, or no start line at all because init itself was cut short. Any of them ends the run before a trial.
REFUSALS = ("unpack", "root filesystem", "does not run user programs")


def missing_inputs():
    miss = []
    for var in ("HS_E2E_BASE", "HS_E2E_KERNEL", "HS_E2E_CC"):
        path = os.environ.get(var)
        if not path or not os.path.exists(path):
            miss.append(var + (" (not set)" if not path else " (%s does not exist)" % path))
    if not qemu():
        miss.append("qemu-system-x86_64 (not on PATH; or set HS_E2E_QEMU)")
    return miss


def qemu():
    return os.environ.get("HS_E2E_QEMU") or shutil.which("qemu-system-x86_64")


def run(cmd, **kw):
    return subprocess.run(cmd, check=True, capture_output=True, text=True, **kw).stdout


def tool_path():
    if os.environ.get("HS_E2E_TOOL"):
        return os.environ["HS_E2E_TOOL"]
    run(["cargo", "build", "-p", "hairspring-dhyve", "--features", "driver", "--bin", "dhyve-user-tool", "-q"], cwd=REPO)
    target = os.environ.get("CARGO_TARGET_DIR") or os.path.join(REPO, "target")
    return os.path.join(target, "debug", "dhyve-user-tool")


def tail(path, n=600):
    with open(path, encoding="latin-1") as f:
        return f.read()[-n:]


def trimmed(serial_path, out_path, upto_ready=False):
    """The console log without QEMU's own power-off line; with upto_ready, only what the prepare printed."""
    with open(serial_path, "rb") as f:
        lines = f.read().decode("latin-1").replace("\r\n", "\n").split("\n")
    while lines and (lines[-1] == "" or QEMU_POWER_LINE.match(lines[-1])):
        lines.pop()
    if upto_ready and "HS_READY" in lines:
        lines = lines[:lines.index("HS_READY") + 1]
    with open(out_path, "w", encoding="latin-1") as f:
        f.write("\n".join(lines) + "\n")
    return out_path


class E2E(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        miss = missing_inputs()
        if miss:
            raise unittest.SkipTest("QEMU end-to-end test skipped; missing: " + "; ".join(miss))
        cls.scratch = tempfile.mkdtemp(prefix="hs-e2e-")
        cls.tool = tool_path()
        cls.base = os.environ["HS_E2E_BASE"]
        cls.kernel = os.environ["HS_E2E_KERNEL"]
        cls.image = cls.build_guest("default", [])

    @classmethod
    def tearDownClass(cls):
        if getattr(cls, "scratch", None) and os.environ.get("HS_E2E_KEEP") != "1":
            shutil.rmtree(cls.scratch, ignore_errors=True)

    @classmethod
    def build_guest(cls, name, extra):
        out = os.path.join(cls.scratch, "guest-" + name)
        run(["bash", os.path.join(GUEST, "build_image.sh"), "--base", cls.base, "--cc", os.environ["HS_E2E_CC"], "--out", out,
             "--test-programs"] + extra)
        return out

    def rootfs(self, name, programs=("hs-case",)):
        root = os.path.join(self.scratch, "rootfs-" + name)
        shutil.rmtree(root, ignore_errors=True)
        os.makedirs(root)
        for prog in programs:
            shutil.copy(os.path.join(self.image, "bin", "test", prog), os.path.join(root, prog))
            os.chmod(os.path.join(root, prog), 0o755)
        return root

    def build(self, name, root, argv, image=None):
        """Builds the per-target image with the Rust code; returns the path, or the tool's refusal as a string."""
        out_dir = os.path.join(self.scratch, "img-" + name)
        os.makedirs(out_dir, exist_ok=True)
        out = os.path.join(out_dir, "initrd.cpio")
        r = subprocess.run([self.tool, "build-image", os.path.join(image or self.image, "initrd.cpio"), out, root, "--"] + argv,
                           capture_output=True, text=True)
        return out if r.returncode == 0 else r.stderr.strip()

    def boot(self, name, initrd, timeout=90, memory="256M"):
        r = qemu_boot.run_qemu(qemu(), self.kernel, self.scratch, name, initrd, timeout=timeout, memory=memory)
        r["log"] = trimmed(r["serial"], os.path.join(r["dir"], "console.txt"))
        r["prepare"] = trimmed(r["serial"], os.path.join(r["dir"], "prepare.txt"), upto_ready=True)
        return r

    def judge(self, r, cap=False):
        args = [self.tool, "judge", r["log"]] + (["--cap"] if cap else [])
        return subprocess.run(args, capture_output=True, text=True, check=True).stdout.strip()

    def prepare_check(self, r):
        return subprocess.run([self.tool, "check-prepare", r["prepare"]], capture_output=True, text=True, check=True).stdout.strip()

    def run_case(self, name, argv, cap=False, timeout=90, programs=("hs-case",), image=None):
        root = self.rootfs(name, programs)
        initrd = self.build(name, root, argv, image)
        self.assertTrue(os.path.exists(initrd), "the image was refused: %s" % initrd)
        r = self.boot(name, initrd, timeout=timeout)
        self.assertEqual(r["timed_out"], cap, "the boot %s" % ("did not time out" if cap else "timed out"))
        return r, self.judge(r, cap=cap)

    # ---- the ordinary ends --------------------------------------------------------------------------------------

    def test_exit_0_passes_and_the_prepare_reports_the_features_of_the_default_image(self):
        r, verdict = self.run_case("exit0", ["/hs-case", "pass"])
        self.assertEqual(verdict, "pass", r["log"])
        self.assertEqual(self.prepare_check(r), "ok both -")

    def test_exit_3_is_a_finding(self):
        _, verdict = self.run_case("exit3", ["/hs-case", "exit3"])
        self.assertTrue(verdict.startswith("violation") and "3" in verdict, verdict)

    def test_signal_9_is_a_finding(self):
        _, verdict = self.run_case("sig9", ["/hs-case", "sig9"])
        self.assertTrue(verdict.startswith("violation") and "9" in verdict, verdict)

    # ---- a program that writes to the console itself ------------------------------------------------------------

    def test_an_exit_report_written_to_the_console_and_then_a_hang_is_not_a_pass(self):
        _, verdict = self.run_case("forge-hang", ["/hs-case", "console-forge"], cap=True, timeout=HANG_BOOT_SECONDS)
        self.assertTrue(verdict.startswith("hang"), verdict)

    def test_an_exit_report_written_to_the_console_and_then_a_clean_exit_is_not_a_pass(self):
        _, verdict = self.run_case("forge-exit", ["/hs-case", "console-forge-exit"])
        self.assertTrue(verdict.startswith("inconclusive"), verdict)

    def test_a_line_written_to_the_console_keeps_a_clean_exit_from_passing(self):
        _, verdict = self.run_case("console-noise", ["/hs-case", "console-noise"])
        self.assertTrue(verdict.startswith("inconclusive"), verdict)

    # ---- output the launcher could lose ------------------------------------------------------------------------

    def test_a_large_write_left_in_the_pipe_with_a_violation_on_its_last_line_is_a_finding(self):
        r, verdict = self.run_case("big-pipe", ["/hs-case", "big-pipe"])
        self.assertTrue(verdict.startswith("violation") and "last line of a large write" in verdict, "%s\n%s" % (verdict, r["log"]))

    def test_a_leftover_child_is_killed_and_its_later_output_is_not_in_the_log(self):
        r, verdict = self.run_case("child", ["/hs-case", "child"])
        self.assertEqual(verdict, "pass")
        with open(r["log"], encoding="latin-1") as f:
            self.assertNotIn("leftover child printed", f.read())

    # ---- a tree the guest cannot unpack whole -------------------------------------------------------------------

    def big_tree(self, name, files, size):
        root = self.rootfs(name)
        os.makedirs(os.path.join(root, "data"))
        for i in range(files):
            with open(os.path.join(root, "data", "f%d" % i), "wb") as f:
                f.truncate(size) if size else None
        return root

    def hand_built(self, name, root, argv, tree_text=None):
        """An image built without the host's caps: the archive of a target folder written by Python, with hs/tree as the
        host would write it, so only the guest's own recount stands between the tree and a run."""
        tgt = os.path.join(self.scratch, "hand-" + name)
        shutil.rmtree(tgt, ignore_errors=True)
        os.makedirs(os.path.join(tgt, "hs"))
        shutil.copytree(root, os.path.join(tgt, "hs", "root"), symlinks=True)
        for fname, data in (("argv", b"".join(a.encode() + b"\0" for a in argv)), ("env", b""), ("cwd", b"/\0")):
            with open(os.path.join(tgt, "hs", fname), "wb") as f:
                f.write(data)
        hstree.write_tree_file(tgt)
        if tree_text is not None:
            with open(os.path.join(tgt, "hs", "tree"), "wb") as f:
                f.write(tree_text)
        archive = os.path.join(tgt + ".cpio")
        run([sys.executable, "-B", os.path.join(GUEST, "tools", "cpio_newc.py"), "write", tgt, archive])
        out = os.path.join(tgt + "-initrd.cpio")
        with open(out, "wb") as o:
            for part in (os.path.join(self.image, "initrd.cpio"), archive):
                with open(part, "rb") as f:
                    o.write(f.read())
        return out

    def assert_prepare_refuses(self, name, root, memory):
        initrd = self.hand_built(name, root, ["/hs-case", "pass"])
        r = self.boot(name, initrd, timeout=180, memory=memory)
        check = self.prepare_check(r)
        self.assertTrue(check.startswith("error"), "the prepare was accepted: %s\n%s" % (check, tail(r["prepare"])))
        return check

    def test_a_tree_that_is_not_the_one_the_host_counted_is_refused_by_the_guests_own_recount(self):
        root = self.rootfs("recount")
        initrd = self.hand_built("recount", root, ["/hs-case", "pass"], tree_text=b"entries=99 bytes=4096\n")
        r = self.boot("recount", initrd)
        check = self.prepare_check(r)
        self.assertTrue(check.startswith("error") and "stage unpack" in check, check)
        with open(r["log"], encoding="latin-1") as f:
            self.assertIn("HS_LAUNCH_FAIL unpack 0", f.read())

    def test_the_host_refuses_a_tree_over_the_byte_cap_and_over_the_entry_cap(self):
        big = self.big_tree("cap-bytes", OVERSIZE_FILES, MIB)
        self.assertIn("the most allowed", self.build("cap-bytes", big, ["/hs-case", "pass"]))
        many = self.big_tree("cap-entries", MANY_FILES, 0)
        self.assertIn("more than", self.build("cap-entries", many, ["/hs-case", "pass"]))

    def test_a_tree_too_big_for_the_guest_is_refused_at_the_prepare_and_never_run_as_if_whole(self):
        check = self.assert_prepare_refuses("guest-bytes", self.big_tree("guest-bytes", OVERSIZE_FILES, MIB), "96M")
        self.assertTrue(any(w in check for w in REFUSALS), check)

    def test_a_tree_of_too_many_entries_is_refused_at_the_prepare_and_never_run_as_if_whole(self):
        check = self.assert_prepare_refuses("guest-entries", self.big_tree("guest-entries", MANY_FILES, 0), "64M")
        self.assertTrue(any(w in check for w in REFUSALS), check)

    def test_a_file_with_holes_in_the_users_tree_is_whole_in_the_guest_and_the_run_goes_on(self):
        # The archive stores the zeros of a hole, so the guest's file has its pages and the guest's own count accepts it.
        root = self.rootfs("holes")
        with open(os.path.join(root, "holey"), "wb") as f:
            f.truncate(3 * MIB)
        initrd = self.build("holes", root, ["/hs-case", "pass"])
        self.assertTrue(os.path.exists(initrd), initrd)
        r = self.boot("holes", initrd)
        self.assertEqual(self.judge(r), "pass", tail(r["log"]))

    # ---- the image says what it is ------------------------------------------------------------------------------

    def test_an_image_built_with_seeded_behaviour_switched_off_says_so_at_the_prepare(self):
        off = self.build_guest("off", ["--features", "1a", "--launch-off", "rng,phase"])
        r, verdict = self.run_case("off", ["/hs-case", "pass"], image=off)
        self.assertEqual(verdict, "pass")
        self.assertEqual(self.prepare_check(r), "ok 1a rng,phase")
        with open(os.path.join(off, "MANIFEST.txt")) as f:
            self.assertIn("launch-off: rng,phase", f.read())

    def test_the_lost_update_program_is_judged_when_all_seeded_behaviour_is_off(self):
        # Only that each run was judged. QEMU's own timer can still switch threads inside the window now and then (1 of 12
        # plain runs lost updates), so a pass is not asserted; a control run with fixed timing is what shows it.
        off = self.build_guest("all-off", ["--features", "both", "--launch-off", "all"])
        for n in range(CONTROL_RUNS):
            r, verdict = self.run_case("lu-off-%d" % n, ["/lost-update"], programs=("lost-update",), image=off, timeout=240)
            self.assertTrue(verdict.split(" ")[0] in ("pass", "violation"), "%s\n%s" % (verdict, tail(r["log"])))

    def test_the_preemption_image_says_both_features(self):
        both = self.build_guest("both", ["--features", "both"])
        r, verdict = self.run_case("both", ["/hs-case", "pass"], image=both)
        self.assertEqual(verdict, "pass")
        self.assertEqual(self.prepare_check(r), "ok both -")


def named_on_the_command_line(argv):
    """True when the run was asked for tests by name (anything that is not an option)."""
    return any(not a.startswith("-") for a in argv[1:])


if __name__ == "__main__":
    # The default run skips, with the list of what is missing, on a machine that has not the inputs. A run for tests named on the
    # command line must not look like a pass when nothing ran: it fails when every test was skipped.
    program = unittest.main(exit=False)
    result = program.result
    ran = result.testsRun - len(result.skipped)
    if named_on_the_command_line(sys.argv) and ran <= 0:
        sys.stderr.write("FAILED: tests were asked for by name and all were skipped; nothing ran\n")
        sys.exit(1)
    sys.exit(0 if result.wasSuccessful() else 1)
