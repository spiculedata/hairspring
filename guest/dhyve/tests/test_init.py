#!/usr/bin/env python3
"""Model tests of init/init.sh under the host shell, with a fake hsctl3, a fake hs-launch, a fake busybox, mount and poweroff.
They show the script's logic: line order, which reads happen before and after HS_READY, exit codes, and what is passed to
hs-launch. They do not show BusyBox ash, the real hsctl3 or hs-launch, or anything under dhyve or QEMU.
  python3 -B test_init.py"""
import os
import re
import shutil
import subprocess
import sys
import tempfile
import unittest

sys.dont_write_bytecode = True
HERE = os.path.dirname(os.path.abspath(__file__))
SCRIPT = os.path.join(HERE, "..", "init", "init.sh")
D20 = lambda n: "%020d" % n

FAKE_HSCTL3 = r"""#!/bin/sh
rdy=$(grep -c '^HS_READY$' "$HS_FAKE_OUT")
case "$1" in
get)
	name=${2#opt/hs/}
	echo "get $name after_ready=$rdy" >> "$HS_FAKE_TRACE"
	f=$HS_FAKE_DIR/$name
	[ -f "$f" ] || exit 3
	size=$(wc -c < "$f" | tr -d ' ')
	[ "$size" = "$3" ] || exit 3
	cat "$f"
	echo
	;;
exit) echo "exit $2" >> "$HS_FAKE_TRACE" ;;
*) exit 2 ;;
esac
"""
FAKE_LAUNCH = r"""#!/bin/sh
rdy=$(grep -c '^HS_READY$' "$HS_FAKE_OUT")
echo "launch $* after_ready=$rdy" >> "$HS_FAKE_TRACE"
case "$1" in
check)
	[ -n "${HS_FAKE_CHECK_FAIL:-}" ] && { echo "HS_LAUNCH_FAIL exec 2"; exit 125; }
	exit 0 ;;
run)
	echo "O hi"
	echo "HS_EXIT ${HS_FAKE_RUN_RC:-0} 0"
	exit "${HS_FAKE_RUN_RC:-0}" ;;
ready-run)
	# ready mode: the launcher itself says HS_READY and reads the fields; init does neither
	echo "O before"
	echo HS_READY
	echo "HS_JOB 0 rc=0"
	echo "HS_EXIT ${HS_FAKE_RUN_RC:-0} 0"
	exit "${HS_FAKE_RUN_RC:-0}" ;;
esac
"""
FAKE_BUSYBOX = "#!/bin/sh\necho \"busybox $*\" >> \"$HS_FAKE_TRACE\"\nexit ${HS_FAKE_DD_RC:-0}\n"


class Result:
    def __init__(self, lines, trace, rc):
        self.lines, self.trace, self.rc = lines, trace, rc


class Rig:
    def __init__(self, root):
        self.root, self.n = root, 0
        self.bin = os.path.join(root, "bin")
        os.makedirs(self.bin)
        for name, body in (("hsctl3", FAKE_HSCTL3), ("hs-launch", FAKE_LAUNCH), ("busybox", FAKE_BUSYBOX), ("mount", "#!/bin/sh\nexit 0\n"),
                           ("poweroff", '#!/bin/sh\necho "poweroff $*" >> "$HS_FAKE_TRACE"\n')):
            p = os.path.join(self.bin, name)
            with open(p, "w") as f:
                f.write(body)
            os.chmod(p, 0o755)

    def run(self, runner=2, seed=42, files=None, env=None, ready_mode=False):
        self.n += 1
        d = os.path.join(self.root, "run%d" % self.n)
        fw = os.path.join(d, "fw")
        os.makedirs(fw)
        fields = {"runner": D20(runner), "job": D20(1), "plan": "-" * 64, "override": "k=0000000000v=00000000000000000000",
                  "trigger": D20(0), "seed": D20(seed)}
        fields.update(files or {})
        for k, v in fields.items():
            if v is not None:
                with open(os.path.join(fw, k), "w") as f:
                    f.write(v)
        out, trace = os.path.join(d, "out.txt"), os.path.join(d, "trace.txt")
        open(out, "w").close()
        open(trace, "w").close()
        e = {k: v for k, v in os.environ.items() if not k.startswith("HS_")}
        e.update({"PATH": self.bin + ":" + e["PATH"], "HS_HSCTL3": self.bin + "/hsctl3", "HS_LAUNCH": self.bin + "/hs-launch",
                  "HS_BUSYBOX": self.bin + "/busybox", "HS_FAKE_DIR": fw, "HS_FAKE_OUT": out, "HS_FAKE_TRACE": trace})
        e.update(env or {})
        ready_file = os.path.join(d, "ready-file")
        e["HS_READY_FILE"] = ready_file
        if ready_mode:
            with open(ready_file, "w") as f:
                f.write("pipe\n")
        with open(out, "wb") as fo:
            p = subprocess.run(["/bin/sh", SCRIPT], stdout=fo, stderr=subprocess.DEVNULL, env=e, timeout=60)
        with open(out) as fo2, open(trace) as ft:
            lines = [l for l in fo2.read().split("\n") if l]
            tr = [l for l in ft.read().split("\n") if l]
        return Result(lines, tr, p.returncode)


class InitTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp()
        self.rig = Rig(self.tmp)

    def tearDown(self):
        shutil.rmtree(self.tmp)

    def test_prepare_then_run_order_dhyve(self):
        r = self.rig.run(runner=2, seed=42)
        self.assertEqual(r.lines, [f"HS_RUNNER {D20(2)} rc=0", "HS_USER_GUEST 1", "HS_READY", f"HS_JOB {D20(1)} rc=0", "O hi", "HS_EXIT 0 0"])
        gets = [t for t in r.trace if t.startswith("get ")]
        self.assertEqual([g.split()[1] for g in gets], ["runner", "job", "plan", "override", "trigger", "seed"])
        self.assertEqual([g.split()[2] for g in gets], ["after_ready=0"] + ["after_ready=1"] * 5)
        self.assertEqual(r.trace.index("busybox dd if=/dev/random of=/dev/null bs=1 count=1") < r.trace.index("launch check after_ready=0"), True)
        self.assertIn("launch check after_ready=0", r.trace)
        self.assertIn("launch run 42 after_ready=1", r.trace)
        self.assertEqual(r.trace[-2:], ["exit 0", "poweroff -f"])
        self.assertEqual(r.rc, 0)

    def test_wait_precedes_user_guest_line_and_ready(self):
        r = self.rig.run(runner=2)
        self.assertLess(r.lines.index("HS_USER_GUEST 1"), r.lines.index("HS_READY"))

    def test_seed_zeros_stripped_as_text_and_zero_kept(self):
        self.assertIn("launch run 7 after_ready=1", self.rig.run(seed=7).trace)
        self.assertIn("launch run 0 after_ready=1", self.rig.run(seed=0).trace)
        self.assertIn("launch run 18446744073709551615 after_ready=1", self.rig.run(files={"seed": "18446744073709551615"}).trace)

    def test_check_failure_means_no_ready_and_no_reads_after(self):
        r = self.rig.run(env={"HS_FAKE_CHECK_FAIL": "1"})
        self.assertNotIn("HS_READY", r.lines)
        self.assertIn("HS_LAUNCH_FAIL exec 2", r.lines)
        self.assertEqual([t for t in r.trace if t.startswith("get ")], ["get runner after_ready=0"])
        self.assertEqual(r.trace[-2:], ["exit 125", "poweroff -f"])
        self.assertFalse([l for l in r.lines if l.startswith("HS_EXIT")])

    def test_entropy_wait_failure(self):
        r = self.rig.run(env={"HS_FAKE_DD_RC": "1"})
        self.assertNotIn("HS_READY", r.lines)
        self.assertNotIn("HS_USER_GUEST 1", r.lines)
        self.assertIn("HS_LAUNCH_FAIL entropy-wait 0", r.lines)
        self.assertEqual(r.trace[-2:], ["exit 4", "poweroff -f"])

    def test_unknown_runner(self):
        r = self.rig.run(runner=9)
        self.assertEqual(r.lines[-1], "HS_RUNNER_UNKNOWN")
        self.assertEqual(r.trace, [t for t in r.trace if t.startswith(("get runner", "poweroff"))])
        self.assertNotIn("launch", " ".join(r.trace))

    def test_bad_seed_field_is_a_launch_fail_not_an_exit(self):
        for bad in ("1234567890123456789x", "123456789012345678 9"):
            r = self.rig.run(files={"seed": bad})
            self.assertIn("HS_LAUNCH_FAIL seed 0", r.lines, bad)
            self.assertFalse([l for l in r.lines if l.startswith("HS_EXIT")])
            self.assertNotIn("launch run", " ".join(r.trace))

    def test_missing_field_is_a_launch_fail(self):
        r = self.rig.run(files={"plan": None})
        self.assertIn("HS_LAUNCH_FAIL fwcfg 0", r.lines)
        self.assertFalse([l for l in r.lines if l.startswith("HS_EXIT")])
        self.assertEqual(r.trace[-2:], ["exit 3", "poweroff -f"])

    def test_program_exit_status_goes_to_hsctl3(self):
        r = self.rig.run(env={"HS_FAKE_RUN_RC": "3"})
        self.assertEqual(r.trace[-2:], ["exit 3", "poweroff -f"])
        self.assertEqual(r.lines[-1], "HS_EXIT 3 0")
        self.assertEqual(r.lines.count("HS_EXIT 3 0"), 1)

    def test_runner_1_powers_off_without_vmcall(self):
        r = self.rig.run(runner=1)
        self.assertNotIn("exit 0", r.trace)
        self.assertEqual(r.trace[-1], "poweroff -f")

    def test_off_switch_is_passed_only_when_set(self):
        self.assertIn("launch run --off all 42 after_ready=1", self.rig.run(env={"HS_LAUNCH_OFF": "all"}).trace)
        self.assertIn("launch run 42 after_ready=1", self.rig.run().trace)

    def test_init_prints_no_exit_line_of_its_own(self):
        r = self.rig.run()
        self.assertEqual(len([l for l in r.lines if l.startswith("HS_EXIT")]), 1)  # the fake hs-launch's one

    # ---- ready mode (experimental): the program says when it is ready; the launcher prints HS_READY and reads the fields ----

    def test_ready_mode_hands_the_whole_run_to_the_launcher(self):
        r = self.rig.run(ready_mode=True)
        self.assertEqual(r.lines, [f"HS_RUNNER {D20(2)} rc=0", "HS_USER_GUEST 1", "O before", "HS_READY", "HS_JOB 0 rc=0", "HS_EXIT 0 0"])
        self.assertEqual(r.lines.count("HS_READY"), 1)  # one line, and not init's
        self.assertIn("launch check after_ready=0", r.trace)
        self.assertIn("launch ready-run after_ready=0", r.trace)
        self.assertEqual(r.trace[-2:], ["exit 0", "poweroff -f"])

    def test_ready_mode_init_reads_no_fields_and_no_seed(self):
        r = self.rig.run(ready_mode=True)
        self.assertEqual([t.split()[1] for t in r.trace if t.startswith("get ")], ["runner"])
        self.assertFalse([t for t in r.trace if t.startswith("launch run ")])

    def test_ready_mode_passes_the_exit_status_and_the_off_switch(self):
        r = self.rig.run(ready_mode=True, env={"HS_FAKE_RUN_RC": "7", "HS_LAUNCH_OFF": "preempt"})
        self.assertIn("launch ready-run --off preempt after_ready=0", r.trace)
        self.assertEqual(r.trace[-2:], ["exit 7", "poweroff -f"])

    def test_ready_mode_check_failure_still_means_no_ready(self):
        r = self.rig.run(ready_mode=True, env={"HS_FAKE_CHECK_FAIL": "1"})
        self.assertNotIn("HS_READY", r.lines)
        self.assertFalse([t for t in r.trace if t.startswith("launch ready-run")])

    def test_without_the_ready_file_init_runs_as_before(self):
        r = self.rig.run(ready_mode=False)
        self.assertEqual(r.lines, [f"HS_RUNNER {D20(2)} rc=0", "HS_USER_GUEST 1", "HS_READY", f"HS_JOB {D20(1)} rc=0", "O hi", "HS_EXIT 0 0"])
        self.assertFalse([t for t in r.trace if t.startswith("launch ready-run")])

    def test_no_shell_text_from_target_data(self):
        with open(SCRIPT) as f:
            text = f.read()
        for word in ("/hs/argv", "/hs/env", "/hs/cwd", "eval ", "chroot"):
            self.assertNotIn(word, text)


if __name__ == "__main__":
    unittest.main()
