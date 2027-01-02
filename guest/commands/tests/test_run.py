#!/usr/bin/env python3
"""What hs-run does with real processes. Usage: test_run.py PATH_TO_HS_RUN PATH_TO_HS_CHOOSE"""
import os
import re
import signal
import subprocess
import sys
import tempfile
import time
import unittest

HS_RUN = ""
HS_CHOOSE = ""


def run(*args, seed=1, cwd=None, env=None):
    full = {**os.environ, **(env or {})}
    full.pop("HAIRSPRING_SEED", None)
    if seed is not None:
        full["HAIRSPRING_SEED"] = str(seed)
    p = subprocess.run([HS_RUN, *args], capture_output=True, text=True, env=full, cwd=cwd, timeout=60)
    return p.returncode, p.stdout, p.stderr


def starts(out):
    """What was started, with the number that comes from the plan."""
    return re.findall(r"start (\w+) `(.*)` #(\d+)", out)


class Order(unittest.TestCase):
    LIST = ("--parallel", "true", "--parallel", ":", "--serial", "echo s", "--anytime", "echo a")

    def test_a_seed_gives_the_same_order_and_another_seed_another(self):
        def rounds(seed):
            _, out, _ = run("--for", "600ms", *self.LIST, seed=seed)
            # Lanes run side by side, so they are put in the plan's order. Only how far it came depends on the time.
            found = sorted({(int(n), c) for k, c, n in starts(out) if k in ("parallel", "serial")})
            whole = int(re.search(r"after (\d+) whole rounds", out)[1])
            return [x for x in found if x[0] < whole * 48]

        a, b = rounds(5), rounds(5)
        n = min(len(a), len(b))
        self.assertGreater(n, 3)
        self.assertEqual(a[:n], b[:n])
        self.assertNotEqual(rounds(6)[:n], a[:n])

    def test_first_comes_before_all_and_a_serial_command_is_alone(self):
        for seed in range(1, 6):
            code, out, _ = run("--for", "500ms", "--first", "echo 1", "--first", "echo 2", "--parallel", "sleep 0.03",
                               "--serial", "sleep 0.02", seed=seed)
            self.assertEqual(code, 0, out)
            self.assertEqual([c for _, c, _ in starts(out)][:2], ["echo 1", "echo 2"])
            running = set()
            for what, kind, number in re.findall(r"(start|end) (\w+) `.*?` #(\d+)", out):
                if what == "end":
                    running.remove((kind, number))
                    continue
                self.assertTrue(kind != "serial" or not running, out)
                self.assertFalse([k for k, _ in running if k == "serial"], out)
                running.add((kind, number))


class Endings(unittest.TestCase):
    def test_a_command_that_fails_ends_the_test_and_the_others(self):
        for kind in ("first", "parallel", "serial", "anytime", "finally"):
            began = time.monotonic()
            code, out, _ = run("--for", "3s" if kind == "anytime" else "300ms", f"--{kind}", "exit 3")
            self.assertEqual(code, 1, out)
            self.assertIn(f"failed: {kind} `exit 3` ended with exit code 3", out)
            self.assertLess(time.monotonic() - began, 20)

    def test_the_last_line_says_what_failed_and_not_what_was_stopped_for_it(self):
        code, out, _ = run("--for", "3s", "--parallel", "sleep 30", "--anytime", "exit 3")
        self.assertEqual(code, 1, out)
        self.assertIn("`sleep 30` #0: stopped by hs-run", out)
        self.assertRegex(out.splitlines()[-1], r"^hs-run: \d+ ms: the test failed with exit code 3: anytime `exit 3`$")

    def test_the_last_line_has_the_ending_early_and_is_one_line(self):
        _, out, _ = run("--first", "true " + "x" * 300 + "; kill -9 $$")
        self.assertRegex(out.splitlines()[-1][:160], r"^hs-run: \d+ ms: the test failed with signal 9: first `true x")
        _, out, _ = run("--first", "true\nexit 3")
        self.assertTrue(out.splitlines()[-1].endswith(r"the test failed with exit code 3: first `true\nexit 3`"), out)

    def test_a_signal_is_named(self):
        self.assertIn("ended with signal 11", run("--first", "kill -11 $$")[1])

    def test_eventually_kills_what_runs_and_asks_again_until_it_is_true(self):
        with tempfile.TemporaryDirectory() as d:
            check = "echo x >> n; [ $(wc -l < n) -ge 3 ]"
            code, out, _ = run("--for", "300ms", "--parallel", "sleep 30", "--eventually", check, cwd=d)
            self.assertEqual(code, 0, out)
            self.assertIn("`sleep 30` #0: stopped by hs-run", out)
            self.assertEqual(out.count("start eventually"), 3)
        code, out, _ = run("--for", "100ms", "--wait", "500ms", "--parallel", "true", "--eventually", "exit 4")
        self.assertEqual(code, 1, out)
        self.assertIn("failed: eventually `exit 4`", out)

    def test_a_check_that_hangs_is_a_failure_when_the_wait_is_over(self):
        began = time.monotonic()
        code, out, _ = run("--for", "100ms", "--wait", "700ms", "--parallel", "true", "--eventually", "sleep 50")
        self.assertEqual(code, 1, out)
        self.assertIn("failed: eventually `sleep 50` had not ended when --wait was over", out)
        self.assertLess(time.monotonic() - began, 20)
        with tempfile.TemporaryDirectory() as d:  # the first try is quick and the second one hangs
            code, out, _ = run("--for", "50ms", "--wait", "900ms", "--eventually", "[ -f n ] && sleep 50; touch n; exit 1", cwd=d)
            self.assertEqual((code, out.count("start eventually")), (1, 2), out)

    def test_finally_lets_the_commands_finish_and_asks_once(self):
        with tempfile.TemporaryDirectory() as d:
            code, out, _ = run("--for", "100ms", "--width", "1", "--parallel", "sleep 0.5; echo done > f", "--finally",
                               "[ -f f ]", cwd=d)
            self.assertEqual(code, 0, out)
            self.assertNotIn("stopped by hs-run", out)

    def test_one_check_is_asked_or_every_one_of_the_kind(self):
        checks = ("--finally", "true", "--finally", ":", "--finally", "echo x")
        self.assertEqual(len(starts(run(*checks)[1])), 1)
        orders = set()
        for seed in range(6):
            code, out, _ = run("--every-check", "yes", *checks, seed=seed)
            self.assertEqual(code, 0, out)
            orders.add(tuple(c for _, c, _ in starts(out)))
        self.assertTrue(len(orders) > 1 and all(sorted(o) == [":", "echo x", "true"] for o in orders), orders)
        self.assertEqual(run("--every-check", "yes", "--finally", "true", "--finally", "exit 3")[0], 1)

    def test_what_a_command_left_behind_ends_with_it(self):
        with tempfile.TemporaryDirectory() as d:
            code, _, _ = run("--first", "(sleep 1; echo late > f) & true", "--first", "sleep 1.5", cwd=d)
            self.assertEqual(code, 0)
            self.assertFalse(os.path.exists(os.path.join(d, "f")))

    def test_told_to_stop_it_stops_its_commands(self):
        env = {**os.environ, "HAIRSPRING_SEED": "1"}
        p = subprocess.Popen([HS_RUN, "--first", "sleep 30"], stdout=subprocess.PIPE, text=True, env=env)
        p.stdout.readline(), p.stdout.readline()
        p.send_signal(signal.SIGTERM)
        out, _ = p.communicate(timeout=10)
        self.assertEqual(p.returncode, 143)
        self.assertIn("stopped by hs-run", out)


class CouldNotWork(unittest.TestCase):
    """An exit code that a suite uses for "I could not do my work", which is no fault of the system by itself."""

    def test_it_does_not_end_the_test_and_is_counted(self):
        code, out, _ = run("--for", "200ms", "--no-answer", "3", "--first", "exit 3", "--parallel", "exit 3")
        self.assertEqual(code, 0, out)
        self.assertRegex(out, r"all went well; [1-9]\d* commands could not do their work")
        self.assertEqual(run("--no-answer", "3", "--first", "exit 4")[0], 1)

    def test_a_check_at_the_end_has_to_answer(self):
        for kind in ("eventually", "finally"):
            code, out, _ = run("--for", "50ms", "--wait", "300ms", "--no-answer", "3", f"--{kind}", "exit 3")
            self.assertEqual(code, 1, out)


class NewSeed(unittest.TestCase):
    """A machine that goes on from a saved moment gets another seed, in a file."""

    def test_the_rest_of_the_run_follows_the_new_seed(self):
        with tempfile.TemporaryDirectory() as d:
            seed = os.path.join(d, "seed")
            with open(seed, "w") as f:
                f.write("7\n")
            # `$$`: copies of the command run side by side, and with one new file for all the seed file could be empty for a moment.
            change = f"if [ $HAIRSPRING_START -gt 40 ]; then echo 8 > {seed}.$$; mv {seed}.$$ {seed}; fi; echo saw $HAIRSPRING_SEED"
            code, out, err = run("--for", "1500ms", "--parallel", change, "--anytime", "true", seed=5,
                                    env={"HAIRSPRING_SEED_FILE": seed})
            self.assertEqual(code, 0, out + err)
            self.assertIn("seed 7,", out)
            before, after = out.split("a new seed: 8")
            self.assertIn("saw 7", before)
            self.assertIn("saw 8", after)
            # What was running when the seed changed may still say the old one; whatever starts later may not.
            late = after.split("start parallel")[2:]
            self.assertTrue(late)
            self.assertNotIn("saw 7", "".join(late[1:]))

    def test_a_file_that_is_no_seed_ends_the_run(self):
        with tempfile.TemporaryDirectory() as d:
            with open(os.path.join(d, "seed"), "w") as f:
                f.write("soon\n")
            code, _, err = run("--first", "true", env={"HAIRSPRING_SEED_FILE": os.path.join(d, "seed")})
            self.assertEqual(code, 2)
            self.assertIn("no seed", err)


class Given(unittest.TestCase):
    def test_the_number_of_a_start_can_have_a_name_that_the_commands_know(self):
        code, out, _ = run("--for", "100ms", "--number-in", "STEP", "--parallel", 'echo "[$STEP=$HAIRSPRING_START]"')
        self.assertEqual(code, 0, out)
        pairs = re.findall(r"\[(\d+)=(\d+)\]", out)
        self.assertTrue(pairs and all(a == b for a, b in pairs), out)
        self.assertGreater(len(set(pairs)), 1)

    def test_files_of_a_folder(self):
        with tempfile.TemporaryDirectory() as d:
            for name, mode in (("first_a", 0o755), ("parallel_b.sh", 0o755), ("helper.sh", 0o755), ("README", 0o644)):
                with open(os.path.join(d, name), "w") as f:
                    f.write('#!/bin/sh\necho "$HAIRSPRING_COMMAND $HAIRSPRING_START $HAIRSPRING_SEED"\n')
                os.chmod(os.path.join(d, name), mode)
            code, out, err = run("--dir", d, "--for", "100ms", seed=9)
            self.assertEqual(code, 0, out + err)
            self.assertIn(f"{d}/first_a 0 9", out)
            self.assertIn("parallel_b.sh", out)
            self.assertNotIn("helper", out)
            os.chmod(os.path.join(d, "first_a"), 0o644)
            code, _, err = run("--dir", d)
            self.assertEqual(code, 2)
            self.assertIn("not executable", err)

    def test_a_line_may_begin_with_a_path_and_have_arguments(self):
        code, out, _ = run("--first", "/bin/echo one two")
        self.assertEqual(code, 0, out)
        self.assertIn("one two\n", out)

    def test_without_a_seed_it_takes_one_and_says_it(self):
        seeds = {re.search(r"seed (\d+),", run("--first", "true", seed=None)[1])[1] for _ in range(3)}
        self.assertEqual(len(seeds), 3)

    def test_misuse_is_told_apart_from_a_failure(self):
        for args, why in (
            (("--sometimes", "x"), "unknown option: --sometimes"),
            (("--first",), "a value is missing"),
            (("--for", "5", "--first", "true"), "a time is like"),
            (("--for", "99999999999999999999s", "--first", "true"), "a time is like"),
            (("--width", "17", "--first", "true"), "1 to 16"),
            (("--first", ""), "empty"),
            (("--no-answer", "0", "--first", "true"), "1 to 255"),
            (("--every-check", "no", "--first", "true"), "takes yes"),
            (("--number-in", "A=B", "--first", "true"), "a name of a variable"),
            (("--dir", "/nowhere"), "no folder: /nowhere"),
        ):
            code, _, err = run(*args)
            self.assertEqual(code, 2, args)
            self.assertIn(why, err)
        self.assertEqual(run("--first", "true", seed="x")[0], 2)


class Choices(unittest.TestCase):
    @staticmethod
    def chosen(*lines, seed=4, extra=()):
        """What each command chose, by its place."""
        args = [a for line in lines for a in ("--first", line)]
        _, out, _ = run(*args, *extra, seed=seed)
        return re.findall(r"^chose (.*)$", out, re.M)

    def test_a_seed_gives_the_same_choices_and_another_seed_others(self):
        line = f"for i in 1 2 3 4 5 6 7 8; do echo chose $({HS_CHOOSE} 100); done"
        a = self.chosen(line)
        self.assertEqual(len(a), 8)
        self.assertGreater(len(set(a)), 4)
        self.assertEqual(a, self.chosen(line))
        self.assertNotEqual(a, self.chosen(line, seed=5))

    def test_one_more_choice_in_one_command_does_not_move_anothers(self):
        b = f"echo chose b $({HS_CHOOSE} 1000000)"
        alone = self.chosen(b)
        self.assertEqual(self.chosen(f"{HS_CHOOSE} 5; {HS_CHOOSE} 5", b), alone)

    def test_words_and_every_value_comes(self):
        line = f"for i in $(seq 60); do echo chose $({HS_CHOOSE} red green blue); done"
        self.assertEqual(set(self.chosen(line)), {"red", "green", "blue"})

    def test_side_by_side_choices_each_get_a_number(self):
        line = f"for i in 1 2 3 4 5 6; do {HS_CHOOSE} 9 2>&1 >/dev/null & done; wait"
        numbers = re.findall(r"choice (\d+):", run("--first", line)[1])
        self.assertEqual(sorted(numbers), list("012345"))

    def test_without_a_seed_it_is_random_and_a_seed_without_hs_run_is_refused(self):
        env = {k: v for k, v in os.environ.items() if not k.startswith("HAIRSPRING_")}
        got = {subprocess.check_output([HS_CHOOSE, "1000000"], env=env, stderr=subprocess.DEVNULL) for _ in range(4)}
        self.assertGreater(len(got), 1)
        p = subprocess.run([HS_CHOOSE, "6"], env={**env, "HAIRSPRING_SEED": "1"}, capture_output=True, text=True)
        self.assertEqual((p.returncode, p.stdout), (2, ""))
        self.assertIn("hs-run --first ./script", p.stderr)

    def test_misuse(self):
        for args in ((), ("0",), ("red",), ("-3",)):
            self.assertEqual(subprocess.run([HS_CHOOSE, *args], capture_output=True).returncode, 2, args)

    def test_no_file_is_left_behind(self):
        with tempfile.TemporaryDirectory() as d:
            run("--for", "200ms", "--parallel", "true", "--parallel", "sleep 9", "--eventually", "true", env={"TMPDIR": d})
            self.assertEqual(os.listdir(d), [])


if __name__ == "__main__":
    HS_RUN = os.path.abspath(sys.argv.pop(1))
    HS_CHOOSE = os.path.abspath(sys.argv.pop(1))
    unittest.main()
