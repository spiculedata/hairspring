#!/usr/bin/env python3
"""Faults by a schedule in the Compose supervisor (hs-supervise), in a real Linux kernel under QEMU (experimental). FUNCTION ONLY, as
qemu_compose.py says: QEMU shows that each fault is done to the right service or link and undone again, and that a planted bug that
needs a cut link is found with faults and not without. It says NOTHING about dhyve, and nothing about whether a run repeats there.
The guest's clock counts its instructions here (QEMU's -icount), so that a busy computer does not change what a trial does.
The seeded preemption is off, because it holds programs back for most of the time in QEMU. One case has both.

  qemu_faults.py --image-dir DIR --kernel VMLINUZ --qemu QEMU --base BASE.cpio --scratch SCRATCH [--only CASE,...] [--jobs N]
The arguments are those of qemu_compose.py. fault_schedules.txt holds what the host draws for seeds 1 to 24 (a host test checks that).
fault_consoles.txt holds what this guest writes for every kind of fault: the host's tests judge it, and a case here checks that the guest
still writes it. That case leaves what it got in SCRATCH/consoles/, to take over when the guest's lines were changed on purpose."""
import argparse
import concurrent.futures
import json
import os
import sys

sys.dont_write_bytecode = True
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
sys.path.insert(0, os.path.join(HERE, "..", "tools"))
import cpio_newc  # noqa: E402
from composekit import boot, busybox_image, plan, service  # noqa: E402

CASES = {}
MS = 1000000
FIELD = 4096
FOREVER = "while :; do sleep 1000; done"


def case(fn):
    CASES[fn.__name__] = fn
    return fn


def sh(text):
    return ["sh", "-c", text]


def schedule(faults, window_ms=5000, start="test"):
    """The text of a schedule. faults: (number, kind, service, network or None, start ms, length ms[, amount, seed])."""
    lines = ["hs-faults 1", "run %d %s" % (window_ms * MS, start)]
    lines += ["fault %d %s %s %s %d %d %d %d" % (n, k, "-" if s is None else s, "-" if net is None else net, at * MS, long * MS, *(how or (0, 0))) for n, k, s, net, at, long, *how in faults]
    return "\n".join(lines + ["end %d" % len(faults)]) + "\n"


def field(text):
    return text.encode().ljust(FIELD)


def with_faults(a, name, plan_text, text, off="preempt", **kw):
    r = boot(a, name, plan_text, [a.image], faults="schedule\n", fields={"faults": field(text)} if text is not None else None,
             icount="shift=1,sleep=off", off=off, **kw)
    r["faults"] = [e[2:] + ((e[1] - go_time(r)) // MS,) for e in r["console"].events() if e[2] not in ("go", "over") and e[4] != "-"]
    return r


def go_time(r):
    return next((e[1] for e in r["console"].events() if e[2] == "go"), 0)


def exits(c, code):
    return c.our("HS_EXIT") == ["HS_EXIT %d 0" % code] and not c.our("HS_LAUNCH_FAIL") and not c.dangling


@case
def each_fault_is_done_and_undone_at_its_moment(a):
    # The test asks the service again and again and says when each question began and how it went. The clock it reads is the events' clock.
    asks = ("now() { read u _ < /proc/uptime; echo ${u%.*}${u#*.}0; }; while :; do s=$(now); if wget -T 1 -q -O /dev/null http://web/x 2>/dev/null; "
            "then w=ok; else w=no; fi; e=$(now); echo $w $s $e; [ $e -gt $(($first + 9500)) ] && exit 0; sleep 0.1; done")
    faults = [(1, "pause", 0, None, 1000, 1000), (2, "restart", 0, None, 3000, 1000), (4, "cut", 0, 0, 5500, 1000)]
    r = with_faults(a, "each", plan(["n"], [
        service("web", sh("echo start >> /count; echo starts=$(wc -l < /count) >&2; mkdir -p /www; echo hi > /www/x; exec httpd -f -p 80 -h /www"), nets=[0],
                health=(5000, 60, 0, ["wget", "-q", "-O", "/dev/null", "http://127.0.0.1/x"])),
        service("check", sh("read u _ < /proc/uptime; first=${u%.*}${u#*.}0; " + asks), test=True, nets=[0]),
    ]), schedule(faults, 7000))
    c = r["console"]
    ev = c.events()
    want = [("start", 1, "-"), ("go", "-", "-"), ("pause", 0, "on:1"), ("resume", 0, "off:1"), ("stop", 0, "on:2"), ("start", 0, "off:2"),
            ("healthy", 0, "-"), ("cut", "0/0", "on:4"), ("heal", "0/0", "off:4"), ("over", "-", "-")]
    at = [(e[1] - go_time(r)) // MS for e in ev if e[2] != "healthy"][2:]
    planned = [1000, 2000, 3000, 4000, 5500, 6500, 7000]
    asked = [(w[0], int(w[1]), int(w[2])) for w in (l.split() for l in c.of(1))]
    bad = [(s, e) for w, s, e in asked if w == "no" or e - s > 500]
    go = go_time(r) // MS
    during = [any(s < go + t + 1000 and e > go + t for s, e in bad) for t in (1000, 3000, 5500)]
    fine = [any(w == "ok" and go + x < s and e < go + y for w, s, e in asked) for x, y in ((0, 1000), (2000, 3000), (4000, 5500), (7000, 9500))]
    r.update(at=at, out=[during, fine, len(asked), len(bad)])
    return (exits(c, 0) and [e[2:] for e in ev] == want and [e[0] for e in ev] == list(range(1, 11)) and all(0 <= x - p < 500 for x, p in zip(at, planned))
            and all(during) and all(fine) and c.of(0, "E") == ["starts=1", "starts=2"] and not c.our("HS_SVC_END")), r


@case
def nothing_passes_for_just_as_long_as_a_cut_lasts(a):
    # the last two: a cut of a service that is started again meanwhile, and one that begins while the service is stopped
    faults = [(1, "cut", 0, 0, 500, 12), (2, "cut", 0, 0, 1000, 60), (3, "cut", 0, 0, 1500, 300), (4, "cut", 0, 0, 2300, 1000), (5, "restart", 0, None, 3800, 200),
              (6, "cut", 0, 0, 4400, 900), (7, "restart", 0, None, 4500, 100), (8, "restart", 0, None, 5700, 200), (9, "cut", 0, 0, 5800, 600)]
    r = with_faults(a, "gaps", plan(["n"], [
        service("beacon", ["/hs-leader", "beacon", "10.77.0.3"], nets=[0]), service("ear", ["/hs-leader", "gaps", "7000"], test=True, nets=[0]),
    ]), schedule(faults, 6500))
    c = r["console"]
    at = {d: t // MS for _, t, _, _, d in c.events()}
    want = [(at["on:%d" % a], at["off:%d" % b]) for a, b in ((1, 1), (2, 2), (3, 3), (4, 4), (5, 5), (6, 6), (8, 9))]
    heard = [tuple(int(w) for w in l.split()[1:]) for l in c.of(1)]
    seen = [g for g in heard if g[0] >= go_time(r) // MS + 100]
    r["out"] = {"nothing to pass": want, "gaps": seen}
    # A program that is started again needs a little time to send its first packet. One that is started during a cut does not know its
    # neighbours' hardware addresses, and its kernel asks for them once a second: so does a real machine.
    late = [8, 8, 8, 8, 25, 1025, 1025]
    return exits(c, 0) and len(seen) == len(want) and all(abs(g[0] - x[0]) <= 8 and 0 <= g[1] - x[1] <= l for g, x, l in zip(seen, want, late)), r


@case
def a_partition_stops_all_between_two_groups_and_nothing_else(a):
    # `a` and `c` against `b`, on two networks; `n` is in no group and reaches everybody. Each asks the others again and again and says how
    # long that took. A question that was asked in the partition waits for it to be over, or fails.
    ask = ("mkdir -p /www; echo hi > /www/x; httpd -p 80 -h /www; now() { read u _ < /proc/uptime; echo ${u%%.*}${u#*.}0; }; while :; do for w in %s; do "
           "s=$(now); if wget -T 1 -q -O /dev/null http://$w/x 2>/dev/null; then r=ok; else r=no; fi; echo $w $r $s $(now); done; sleep 0.05; done")
    nets = {"a": [0], "b": [0, 1], "c": [0, 1], "n": [0, 1]}
    names = list(nets)
    faults = [(1, "partition", 5, 2, 1000, 1000), (2, "partition", 1, 6, 3000, 1000)]
    r = with_faults(a, "groups", plan(["front", "back"], [
        *(service(k, sh(ask % " ".join(o for o in names if o != k)), nets=v) for k, v in nets.items()), service("check", sh("sleep 6"), test=True),
    ]), schedule(faults, 5000))
    c = r["console"]
    go = go_time(r) // MS
    want = [{"ab", "bc"}, {"ab", "ac"}]  # whoever waits for one cannot ask the next, so either of the two may say it
    asked = [(k, *l.split()) for i, k in enumerate(names) for l in c.of(i)]
    slow = [(x, y, int(s) - go, int(e) - go) for x, y, w, s, e in asked if w == "no" or int(e) - int(s) > 500]
    shut = [{"".join(sorted(x + y)) for x, y, s, e in slow if s < t + 1000 and e > t} for t in (1000, 3000)]
    fine = all(any(x == k and y == o and w == "ok" and go + 2100 < int(s) and int(e) < go + 3000 for x, y, w, s, e in asked)
               and any(x == k and y == o and w == "ok" and go + 5100 < int(s) for x, y, w, s, e in asked) for k in names for o in names if o != k)
    said = [e[2:] for e in c.events() if e[2] == "partition"]
    outside = [q for q in slow if q[2] > 4100 or 0 < q[2] and q[3] < 1000 or (2100 < q[2] < 2900 and q[3] < 3000)]
    r["out"] = [[sorted(s) for s in shut], fine, outside, len(asked), said]
    return exits(c, 0) and shut == want and fine and not outside and said == [("partition", "-", w) for w in ("on:1", "off:1", "on:2", "off:2")], r


@case
def nothing_passes_for_just_as_long_as_a_partition_lasts(a):
    # The last three: a service that is started again in a partition, one whose cut is healed in it, and one that begins while the service
    # is stopped. Nothing may slip through a cable that is put back before the partition is over.
    faults = [(1, "partition", 1, 2, 500, 12), (2, "partition", 1, 2, 1000, 60), (3, "partition", 1, 2, 1500, 300), (4, "partition", 1, 2, 2300, 1000),
              (5, "restart", 0, None, 2500, 200), (6, "cut", 0, 0, 3900, 300), (7, "partition", 1, 2, 4000, 800),
              (8, "restart", 0, None, 5300, 300), (9, "partition", 1, 2, 5400, 700)]
    r = with_faults(a, "split", plan(["n"], [
        service("beacon", ["/hs-leader", "beacon", "10.77.0.3"], nets=[0]), service("ear", ["/hs-leader", "gaps", "9000"], nets=[0]),
        service("check", sh("sleep 9"), test=True),
    ]), schedule(faults, 6500))
    c = r["console"]
    at = {d: t // MS for _, t, _, _, d in c.events()}
    want = [(at["on:%d" % x], at["off:%d" % y]) for x, y in ((1, 1), (2, 2), (3, 3), (4, 4), (6, 7), (8, 9))]
    heard = [tuple(int(w) for w in l.split()[1:]) for l in c.of(1)]
    seen = [g for g in heard if g[0] >= go_time(r) // MS + 100]
    r["out"] = {"nothing to pass": want, "gaps": seen}
    late = [8, 8, 8, 1025, 8, 1025]  # see nothing_passes_for_just_as_long_as_a_cut_lasts
    return exits(c, 0) and len(seen) == len(want) and all(abs(g[0] - x[0]) <= 8 and 0 <= g[1] - x[1] <= l for g, x, l in zip(seen, want, late)), r


@case
def the_network_works_as_soon_as_a_service_is_started_again(a):
    # several times within one second, and just after a cut: the kernel puts off news of cables that comes so fast
    faults = [(1, "cut", 0, 0, 500, 12)] + [(i, "restart", 0, None, 300 + 250 * i, 50) for i in range(2, 9)]
    out, ok = {}, True
    for off in ("preempt", None):
        r = with_faults(a, "back-%s" % off, plan(["n"], [
            service("beacon", ["/hs-leader", "beacon", "10.77.0.3"], nets=[0]), service("ear", ["/hs-leader", "gaps", "3500"], test=True, nets=[0]),
        ]), schedule(faults, 3500), off=off)
        c = r["console"]
        starts = [t // MS for _, t, _, _, d in c.events() if d.startswith("off:")][1:]
        heard = [tuple(int(w) for w in l.split()[1:]) for l in c.of(1)]
        out[str(off)] = [min([g[1] for g in heard if g[1] >= s], default=0) - s for s in starts]
        ok &= exits(c, 0) and len(starts) == 7 and all(0 <= x <= (25 if off else 100) for x in out[str(off)])
    return ok, dict(r, out=out)


@case
def a_service_that_has_ended_by_itself_is_left_alone(a):
    # `gone` crashes while its link is cut; `crash` is reported as its own end, and later faults of it are left out
    faults = [(1, "cut", 0, 0, 500, 1000), (2, "pause", 0, None, 2000, 100), (3, "restart", 0, None, 2300, 100), (4, "cut", 0, 0, 2600, 100), (5, "pause", 1, None, 2650, 100)]
    r = with_faults(a, "gone", plan(["n"], [
        service("gone", sh("sleep 2; exec /hs-compose-case crash"), nets=[0]), service("other", sh(FOREVER), nets=[0]),
        service("check", sh("sleep 4"), test=True, nets=[0]),
    ]), schedule(faults, 3000))
    c = r["console"]
    ev = [e[2:] for e in c.events()]
    r["out"] = ev
    want = [("cut", "0/0", "on:1"), ("end", 0, "139"), ("heal", "0/0", "off:1"), ("pause", 0, "skip:2"), ("stop", 0, "skip:3"), ("cut", "0/0", "skip:4"),
            ("pause", 1, "on:5"), ("resume", 1, "off:5"), ("over", "-", "-")]
    return exits(c, 0) and ev[2:] == want and c.our("HS_SVC_END") == ["HS_SVC_END 0 139"], r


def ends_near_a_fault(a, name, how, kind, waits, limit=0, does=("brood", "250"), **kw):
    """A service that takes long to end (by default with 250 children) begins to do so shortly before, at or after a fault of it. For each wait: when it
    began, when its end was seen, both from the fault's planned moment, and its events. The fault comes 1000 ms after the start."""
    v, tried = ["volume v /v rw"], []
    for ms in waits:
        r = with_faults(a, "%s-%d" % (name, ms), plan([], [
            service("brood", ["/hs-compose-case", *does, str(ms), how], mounts=v, memory=limit, **kw, health=(1000, 60, 0, ["test", "-e", "/v/ready"])),
            service("check", sh("touch /v/go; sleep 3"), test=True, mounts=v),
        ]), schedule([(1, kind, 0, None, 1000, 0 if kind == "kill" else 500)], 2500))
        c = r["console"]
        planned = go_time(r) // MS + 1000
        said = [int(l.split()[-1]) - planned for l in c.of(0)[:1]]
        seen = [e[1] // MS - planned for e in c.events() if e[2] == "end"]
        ev = [e[2:] for e in c.events() if e[3] == 0]
        tried.append({"wait": ms, "ok": exits(c, 0), "began": said[0] if said else None, "end": seen[0] if seen else None, "ev": ev, "ends": c.our("HS_SVC_END"),
                      "oom": c.our("HS_SVC_OOM")})
    return tried, dict(r, out=tried)


def caught(tried):
    """At least one of them was still ending when the fault came: else the case shows nothing."""
    return any(t["began"] is not None and t["end"] is not None and t["began"] < 0 <= t["end"] for t in tried)


OWN_END = [("end", 0, "3"), ("stop", 0, "skip:1")]
STOPPED = [("stop", 0, "on:1"), ("start", 0, "off:1")]


@case
def a_service_that_is_ending_when_its_restart_comes_is_reported(a):
    tried, r = ends_near_a_fault(a, "ending", "exit", "restart", range(860, 1001, 20))
    ok = all(t["ok"] for t in tried) and caught(tried)
    for t in tried:
        own = t["ev"][:2] == OWN_END and t["ends"] == ["HS_SVC_END 0 3"]
        ours = t["ev"][:2] == STOPPED and not t["ends"]
        # It says that it is leaving just before it does: what it had said by the moment of the stop is its own end.
        ok &= own if t["began"] is not None and t["began"] < -2 else own or ours
    return ok, r


@case
def a_service_that_is_ending_when_its_pause_comes_is_reported(a):
    tried, r = ends_near_a_fault(a, "paused", "exit", "pause", range(860, 981, 20))
    ok = all(t["ok"] for t in tried) and caught(tried)
    return ok and all(t["ends"] == ["HS_SVC_END 0 3"] and ("end", 0, "3") in t["ev"] and not t["oom"] for t in tried), r


@case
def a_memory_kill_just_before_a_restart_is_the_services_own_end(a):
    tried, r = ends_near_a_fault(a, "killed", "kill", "restart", range(400, 791, 30), limit=96 << 20)
    ok = all(t["ok"] for t in tried) and caught(tried)
    for t in tried:
        own = t["ev"][:2] == [("end", 0, "137"), ("stop", 0, "skip:1")] and t["ends"] == ["HS_SVC_END 0 137"] and len(t["oom"]) == 1
        ours = t["ev"][:2] == STOPPED and not t["ends"] and not t["oom"]
        ok &= own or ours
    return ok, r


@case
def a_memory_kill_of_a_child_just_before_a_restart_still_shows(a):
    # The service itself goes on: it is the restart that stops it, and the line about its child is there. The child needs some 300 ms.
    tried, r = ends_near_a_fault(a, "child", "child", "restart", range(400, 791, 60), limit=96 << 20)
    return all(t["ok"] and t["ev"][:2] == STOPPED and not t["ends"] for t in tried) and any(t["oom"] for t in tried), r


@case
def with_an_init_the_programs_own_end_is_reported(a):
    # The init is what the supervisor waits for, and it does not know of the end before the program has given its memory back.
    tried, r = ends_near_a_fault(a, "init-exit", "exit", "restart", range(960, 1001, 4), does=("heavy", "150"), init=True)
    ok = all(t["ok"] for t in tried) and caught(tried)
    for t in tried:
        own = t["ev"][:2] == OWN_END and t["ends"] == ["HS_SVC_END 0 3"]
        ours = t["ev"][:2] == STOPPED and not t["ends"]
        ok &= own if t["began"] is not None and t["began"] < -2 else own or ours
    return ok, r


@case
def with_an_init_a_memory_kill_of_the_program_is_its_own_end(a):
    tried, r = ends_near_a_fault(a, "init-kill", "kill", "restart", range(940, 1001, 4), limit=160 << 20, does=("heavy", "150"), init=True)
    ok = all(t["ok"] for t in tried) and caught(tried)
    for t in tried:
        own = t["ev"][:2] == [("end", 0, "137"), ("stop", 0, "skip:1")] and t["ends"] == ["HS_SVC_END 0 137"] and len(t["oom"]) == 1
        ours = t["ev"][:2] == STOPPED and not t["ends"] and not t["oom"]
        ok &= own or ours
    return ok, r


KILLED = [("stop", 0, "on:1")]


@case
def a_killed_service_is_not_started_again(a):
    # It answers until its kill and never after it; the other service is restarted later, and that one does come back.
    asks = ("ask() { wget -T 1 -q -O /dev/null http://$1/x 2>/dev/null && echo $1 yes || echo $1 no; }; "
            "sleep 0.5; ask web; ask other; sleep 2; ask web; ask other; sleep 2; ask web; ask other")
    out, ok = [], True
    for init in (False, True):
        web = sh("echo start >&2; mkdir -p /www; echo hi > /www/x; httpd -f -p 80 -h /www & wait")
        r = with_faults(a, "kill-%d" % init, plan(["n"], [
            service("web", web, nets=[0], init=init, health=(300, 1, 0, ["test", "-e", "/www/x"])),
            service("other", web, nets=[0], health=(300, 60, 0, ["test", "-e", "/www/x"])), service("check", sh(asks), test=True, nets=[0]),
        ]), schedule([(1, "kill", 0, None, 1000, 0), (2, "restart", 1, None, 1500, 100)], 4000))
        c = r["console"]
        out.append(([e[2:] for e in c.events() if e[3] == 0], c.of(2), c.of(0, "E")))
        ok &= (exits(c, 0) and out[-1] == (KILLED, ["web yes", "other yes"] + ["web no", "other yes"] * 2, ["start"]) and not c.our("HS_SVC_END")
               and ("start", 1, "off:2") in [e[2:] for e in c.events()])
    return ok, dict(r, out=out)


@case
def a_service_that_is_ending_when_its_kill_comes_is_reported(a):
    tried, r = ends_near_a_fault(a, "kill-ending", "exit", "kill", range(860, 1001, 20))
    ok = all(t["ok"] for t in tried) and caught(tried)
    for t in tried:
        own = t["ev"] == OWN_END and t["ends"] == ["HS_SVC_END 0 3"]
        ours = t["ev"] == KILLED and not t["ends"]
        ok &= own if t["began"] is not None and t["began"] < -2 else own or ours
    return ok, r


@case
def a_kill_from_inside_before_a_planned_one_is_its_own_end(a):
    # With an init another process of the service can kill its program. When that came first, it is the program's own end, also while the
    # program is still giving its memory back at the planned kill. Without an init such a kill does nothing.
    tried, r = ends_near_a_fault(a, "inside", "inside", "kill", [500, 800, *range(840, 1001, 20)], does=("heavy", "150"), init=True)
    ok = all(t["ok"] for t in tried) and tried[0]["ev"][:1] == [("end", 0, "137")] and caught(tried)
    for t in tried:
        own = t["ev"] == [("end", 0, "137"), ("stop", 0, "skip:1")] and t["ends"] == ["HS_SVC_END 0 137"]
        ours = t["ev"] == KILLED and not t["ends"]
        ok &= own if t["began"] is not None and t["began"] < -2 else own or ours
    alone, r2 = ends_near_a_fault(a, "inside-first", "inside", "kill", [900], does=("heavy", "150"))
    ok &= alone[0]["ok"] and alone[0]["ev"] == KILLED and r2["console"].of(0)[1:] == ["still here"]
    return ok, dict(r, out=tried + alone)


@case
def a_program_whose_first_thread_has_left_is_not_ending(a):
    v = ["volume v /v rw"]
    r = with_faults(a, "first-gone", plan([], [
        service("web", ["/hs-compose-case", "first-gone"], mounts=v, init=True, health=(300, 60, 0, ["test", "-e", "/v/ready"])),
        service("check", sh("sleep 2"), test=True)]), schedule([(1, "kill", 0, None, 1000, 0)], 1500))
    c = r["console"]
    r["out"] = [e[2:] for e in c.events() if e[3] == 0]
    return exits(c, 0) and r["out"] == KILLED and not c.our("HS_SVC_END"), r


@case
def a_clock_jump_is_seen_by_all_and_moves_no_relative_sleep(a):
    # Ahead by a minute from 1.0 to 1.5 s, back by a minute from 2.0 to 2.5 s. A sleep until a wall-clock time ends as soon as the clock says
    # so: early when it jumps ahead, late when it jumps back, and then at the moment it is set right.
    naps = ("n() { /hs-compose-case nap $1 $2 & }; /hs-compose-case walls 3000 & n until 5000; n rel 1300; "
            # The shell's own sleep, across the first jump, in a shell without a child whose end could wake it: its end is where this nap begins.
            "( sleep 1.7; /hs-compose-case nap rel 1 ) & "
            "/hs-compose-case nap rel 1600; n until 600; n rel 700; n rel 1100; wait")
    r = with_faults(a, "clock", plan([], [
        service("web", ["/hs-compose-case", "walls", "60000"]), service("check", sh(naps), test=True)]),
        schedule([(1, "clock", None, None, 1000, 500, 60000, 0), (2, "clock", None, None, 2000, 500, -60000, 0)], 3000))
    c, go = r["console"], go_time(r) // MS
    said = [l.split() for l in c.of(1)]
    jumps = {n: [(int(l.split()[1]) - go, int(l.split()[2])) for l in c.of(n) if l.startswith("wall")] for n in (0, 1)}
    slept = {(l[1], int(l[2])): (int(l[3]) - go, int(l[4]) - go) for l in said if l[0] == "nap"}
    r["out"] = [jumps, sorted((k, v) for k, v in slept.items())]
    near = lambda x, want, more=120: want - 2 <= x <= want + more
    right = [(1000, 60000), (1500, -60000), (2000, -60000), (2500, 60000)]
    ok = all(len(j) == 4 and all(near(at, w) and abs(step - s) <= 3 for (at, step), (w, s) in zip(j, right)) for j in jumps.values())
    ok &= near(slept["until", 5000][1], 1000) and near(slept["until", 600][1], 2500)
    ok &= all(near(slept["rel", ms][1] - slept["rel", ms][0], ms) for ms in (700, 1100, 1300, 1600))
    ok &= near(slept["rel", 1][0], 1700)
    ev = [e[2:] for e in c.events() if e[2] == "clock"]
    return ok and exits(c, 0) and ev == [("clock", "-", "on:1"), ("clock", "-", "off:1"), ("clock", "-", "on:2"), ("clock", "-", "off:2")], r


@case
def a_test_that_ends_while_the_clock_is_wrong_ends_as_ever(a):
    r = with_faults(a, "clock-end", plan([], [service("web", sh(FOREVER)), service("check", sh("sleep 1.4; exit 3"), test=True)]),
                    schedule([(1, "clock", None, None, 1000, 1000, -60000, 0)], 3000))
    c = r["console"]
    r["out"] = [e[2:] for e in c.events() if e[2] == "clock"]
    return exits(c, 3) and r["out"] == [("clock", "-", "on:1")], r


@case
def a_clock_that_cannot_go_back_that_far_stops_the_run(a):
    # A machine without a date is in 1970, and the kernel takes no time before its start. Forwards is no trouble there.
    out = []
    for step in (-60000, 60000):
        r = with_faults(a, "clock-1970-%d" % (step > 0), plan([], [service("web", sh(FOREVER)), service("check", sh("sleep 1"), test=True)]),
                        schedule([(4, "clock", None, None, 200, 300, step, 0)], 600), date="1970-01-01T00:00:00")
        c = r["console"]
        out.append((c.our("HS_LAUNCH_FAIL"), [e[2:] for e in c.events() if e[2] == "clock"], c.our("HS_EXIT")))
    return out == [(["HS_LAUNCH_FAIL faults-clock 4"], [], []), ([], [("clock", "-", "on:4"), ("clock", "-", "off:4")], ["HS_EXIT 0 0"])], dict(r, out=out)


def arrivals(a, name, faults, seed=1):
    """What came to `ear` of a datagram every 5 ms: {number: (sent, how much later it came)}, in ms, sent from the start of the window."""
    r = with_faults(a, name, plan(["n"], [
        service("sender", ["/hs-leader", "numbers", "10.77.0.3"], nets=[0]), service("ear", ["/hs-leader", "arrivals", "5000"], nets=[0], health=(100, 60, 0, ["true"])),
        service("check", sh("sleep 4.5"), test=True),
    ]), schedule(faults, 4000), seed=seed)
    c = r["console"]
    got = [[int(w) for w in l.split()] for l in c.of(1)]
    return {n: (sent - go_time(r) // MS, late) for n, sent, late in got}, r


@case
def a_delay_makes_packets_late_and_loses_none(a):
    # the second one goes on while the service is started again: its new cable has it from the first moment
    faults = [(1, "delay", 1, 0, 1000, 500, 50000, 0), (2, "delay", 1, 0, 2000, 1000, 20000, 0), (3, "restart", 1, None, 2400, 100)]
    got, r = arrivals(a, "late", faults)
    c = r["console"]
    within = lambda x, y: [late for sent, late in got.values() if x <= sent < y]
    times = ((0, 990), (1010, 1490), (1510, 1990), (2010, 2390), (2520, 2990), (3010, 3900))
    seen = [(min(w), max(w), len(w)) if w else None for w in (within(x, y) for x, y in times)]
    before = [n for n, (sent, _) in got.items() if 0 <= sent < 2370]
    missing = max(before) - min(before) + 1 - len(before) if before else None
    r["out"] = [seen, missing, [e[2:] for e in c.events()]]
    want = (0, 50, 0, 20, 20, 0)
    ok = exits(c, 0) and missing == 0 and all(s is not None and s[2] > 40 for s in seen)
    ok = ok and all(w <= s[0] and s[1] <= w + 15 for s, w in zip(seen, want))
    return ok and [e[2:] for e in c.events()][2:4] == [("delay", "1/0", "on:1"), ("delay", "1/0", "off:1")], r


@case
def a_loss_drops_the_packets_that_its_own_seed_picks(a):
    # Which are lost must hang on the fault's seed alone, not on the trial's or on the kernel. A packet more or less at the beginning moves it by one.
    patterns, ok, r = [], True, {}
    for i, (drawn_from, seed) in enumerate(((7, 1), (7, 2), (8, 1))):
        got, r = arrivals(a, "lost-%d" % i, [(1, "loss", 1, 0, 1000, 1000, 300, drawn_from)], seed)
        first = min(got)
        sent_at = lambda n: got[first][0] + (got[max(got)][0] - got[first][0]) * (n - first) / (max(got) - first)
        gone = [n for n in range(first, max(got)) if n not in got]
        outside = [n for n in gone if not 980 < sent_at(n) < 2020]
        during = [n for n in range(first, max(got)) if 1000 <= sent_at(n) < 2000]
        patterns.append("".join("-" if n in gone else "x" for n in during))
        ok &= exits(r["console"], 0) and not outside and 0.15 < len(gone) / len(during) < 0.45
    alike = lambda x, y: max(sum(p == q for p, q in zip(x[8 + s:108 + s], y[8:108])) for s in range(-8, 9))
    r = dict(r, out=[patterns, alike(patterns[0], patterns[1]), alike(patterns[0], patterns[2])])
    return ok and alike(patterns[0], patterns[1]) == 100 and alike(patterns[0], patterns[2]) < 85, r


@case
def a_restart_while_a_health_check_runs(a):
    # The check is in the service's process namespace. Started again at 300 ms, the service is checked from 1300 to 1550 ms.
    out, ok = [], True
    for init in (False, True):
        r = with_faults(a, "checked-%d" % init, plan([], [
            service("slow", sh(FOREVER), health=(300, 1, 0, ["sleep", "0.25"]), init=init), service("check", sh("sleep 5"), test=True),
        ]), schedule([(1, "restart", 0, None, 200, 100), (2, "restart", 0, None, 1400, 100)], 4000))
        c = r["console"]
        ev = [e[2:] for e in c.events() if e[3] == 0]
        out.append(ev)
        ok &= exits(c, 0) and ev == STOPPED + [("stop", 0, "on:2"), ("start", 0, "off:2"), ("healthy", 0, "-")]
    return ok, dict(r, out=out)


@case
def health_checks_wait_while_a_service_is_paused(a):
    # One failed check is one too many here. Started again at 300 ms, the service is checked at 1300 ms: in the middle of a pause that is
    # longer than a check may take, or with the check still running when the pause begins.
    out, ok = [], True
    for i, (check, at) in enumerate(((["test", "-e", "/up"], 1000), (["sleep", "0.2"], 1400))):
        r = with_faults(a, "held-%d" % i, plan([], [
            service("slow", sh("touch /up; " + FOREVER), health=(300, 1, 0, check)), service("check", sh("sleep 5"), test=True),
        ]), schedule([(1, "restart", 0, None, 200, 100), (2, "pause", 0, None, at, 1000)], 4000))
        c = r["console"]
        ev = [e[2:] for e in c.events() if e[3] == 0]
        out.append(ev)
        ok &= exits(c, 0) and ev == STOPPED + [("pause", 0, "on:2"), ("resume", 0, "off:2"), ("healthy", 0, "-")]
    return ok, dict(r, out=out)


@case
def the_test_may_end_in_the_middle_of_faults(a):
    faults = [(1, "pause", 0, None, 50, 1000), (2, "restart", 1, None, 100, 1000), (3, "cut", 2, 0, 150, 1000)]
    r = with_faults(a, "middle", plan(["n"], [service(n, sh(FOREVER), nets=[0]) for n in ("a", "b", "c")] + [
        service("check", sh("sleep 0.6; exit 7"), test=True, nets=[0])]), schedule(faults))
    c = r["console"]
    r["out"] = [e[2:] for e in c.events()]
    return exits(c, 7) and [e[4] for e in c.events()] == ["-", "-", "on:1", "on:2", "on:3"] and not c.our("HS_SVC_END"), r


@case
def what_cannot_be_carried_out_stops_the_run(a):
    two = plan(["n", "m"], [service("a", sh(FOREVER), nets=[0]), service("check", sh("sleep 3"), test=True, nets=[0, 1])])
    on_a = lambda *f: schedule([f])
    tries = {
        "faults-field 0": None,
        "faults-text 2": schedule([]).replace("run", "ran"),
        "faults-target 1": on_a(1, "pause", 1, None, 100, 100),  # the test service
        "faults-target 2": on_a(2, "cut", 0, 1, 100, 100),  # a network that it is not on
        "faults-target 4": on_a(4, "restart", 2, None, 100, 100),  # there is no such service
    }
    out, r = [], {}
    for i, (stage, text) in enumerate(tries.items()):
        r = with_faults(a, "no-%d" % i, two, text)
        c = r["console"]
        out.append((stage, c.our()[-1:]))
    r = dict(r, out=out)
    return all(last == ["HS_LAUNCH_FAIL " + stage] for stage, last in out), r


# ---- the test asks for a time without faults ----

NOW = "now() { read u _ < /proc/uptime; echo ${u%.*}${u#*.}0; }; "
QUIET = "echo quiet > /dev/hs/faults; "
GO = "echo go > /dev/hs/faults; "
ANSWER = "read -t 5 w < /dev/hs/faults-done; echo \"answer=$w $(now)\"; "


def events_of(r, *kinds):
    return [e[2:] for e in r["console"].events() if not kinds or e[2] in kinds]


@case
def quiet_ends_every_fault_and_the_rest_come_later(a):
    # Four faults are on when the test asks. The answer comes when the restarted service is healthy again, and not before. The fault of
    # 3000 ms comes as much later as the quiet time was long.
    faults = [(1, "pause", 0, None, 300, 1000), (2, "restart", 1, None, 320, 1000), (3, "cut", 2, 0, 340, 1000), (4, "kill", 3, None, 360, 0),
              (5, "pause", 0, None, 3000, 500)]
    r = with_faults(a, "quiet", plan(["n"], [service("a", sh(FOREVER)), service("b", sh("sleep 0.5; touch /up; " + FOREVER), health=(900, 9, 0, ["test", "-e", "/up"])),
                                             service("c", sh(FOREVER), nets=[0]), service("d", sh(FOREVER)),
                                             service("check", sh(NOW + "sleep 0.6; " + QUIET + ANSWER + "sleep 2; " + GO + "sleep 4"), test=True, nets=[0])]),
                    schedule(faults, 4000))
    c = r["console"]
    ev = c.events()
    at = {(e[2], e[4]): e[1] / MS for e in ev}
    names = [(e[2], e[4]) for e in ev]
    quiet, again = [e[1] / MS for e in ev if e[2] == "quiet"], [e[1] / MS for e in ev if e[2] == "go"]
    said = [l.split() for l in c.of(4)]
    r["out"] = [names, quiet, again, said]
    ends = names[names.index(("quiet", "-")) + 1:][:3]
    return (exits(c, 0) and len(quiet) == 1 and len(again) == 2 and ends == [("resume", "off:1"), ("start", "off:2"), ("heal", "off:3")]
            and all(at[e] - quiet[0] < 300 for e in ends) and ("start", "off:4") not in names and ("over", "-") in names
            and said[0][0] == "answer=quiet" and at[("healthy", "-")] - 10 <= int(said[0][1]) < at[("healthy", "-")] + 300
            and abs(at[("pause", "on:5")] - again[1] - (3000 - (quiet[0] - again[0]))) < 100), r


@case
def faults_wait_until_the_test_asks(a):
    out, ok = [], True
    for name, words, code in (("never", "sleep 3; exit 3", 3), ("asked", "sleep 1; " + GO + "sleep 2", 0), ("quiet-first", QUIET + ANSWER + "sleep 1; " + GO + "sleep 2", 0)):
        r = with_faults(a, "asked-" + name, plan([], [service("a", sh(FOREVER)), service("check", sh(NOW + words), test=True)]),
                        schedule([(1, "pause", 0, None, 300, 200)], 1000, start="asked"))
        c = r["console"]
        kinds = [e[0] for e in events_of(r)]
        out.append([name, kinds, r["faults"], c.of(1)])
        ok &= exits(c, code) and kinds == ["start"] + ([] if name == "never" else ["go", "pause", "resume", "over"])
        ok &= name == "never" or 290 <= r["faults"][0][3] <= 400
        ok &= name != "quiet-first" or c.of(1)[0].startswith("answer=quiet ")
    return ok, dict(r, out=out)


@case
def asking_twice_and_answers_that_nobody_reads(a):
    still = "read -t 1 w < /dev/hs/faults-done && echo \"late=$w\" || echo none; "
    tries = {  # what the test says, and the events that the asking makes
        "twice": (QUIET + ANSWER + QUIET + ANSWER + GO + GO + "sleep 0.2; ", ["answer=quiet", "answer=quiet"], ["go", "quiet", "go"]),
        "unread": (QUIET + "sleep 0.3; " + GO + "sleep 0.3; " + still + QUIET + ANSWER, ["none", "answer=quiet"], ["go", "quiet", "go", "quiet"]),
        "taken-back": ("sleep 0.6; " + QUIET + "sleep 0.1; " + GO + "sleep 2; " + still, ["none"], ["go", "quiet", "go"]),
        "after-the-end": ("sleep 2.5; " + QUIET + ANSWER + GO + "sleep 0.2; ", ["answer=quiet"], ["go"]),
    }
    out, ok = [], True
    for name, (words, said, kinds) in tries.items():
        r = with_faults(a, "ask-" + name, plan([], [service("a", sh(FOREVER), health=(500, 5, 0, ["true"])), service("check", sh(NOW + words), test=True)]),
                        schedule([(1, "restart", 0, None, 500, 500)], 2000))
        c = r["console"]
        heard = [l.split()[0] for l in c.of(1)]
        asked = [e[0] for e in events_of(r, "go", "quiet")]
        out.append([name, heard, asked])
        ok &= exits(c, 0) and heard == said and asked == kinds
    return ok, dict(r, out=out)


@case
def the_answer_comes_also_when_a_service_does_not_get_well(a):
    out, ok = [], True
    # Its first start is fine, and the next is not: it never passes a check, or it ends.
    for name, again, want in (("unhealthy", FOREVER, "unhealthy"), ("ended", "exit 9", "end")):
        r = with_faults(a, "ill-" + name, plan([], [
            service("a", sh("rm -f /up; if [ -e /was ]; then sleep 0.3; %s; fi; touch /was /up; %s" % (again, FOREVER)), health=(500, 2, 0, ["test", "-e", "/up"])),
            service("check", sh(NOW + "sleep 0.5; " + QUIET + ANSWER), test=True)]), schedule([(1, "restart", 0, None, 300, 1000)], 2000))
        c = r["console"]
        settled = [e[1] / MS for e in c.events() if e[2] == want]
        said = c.of(1)[0].split()
        out.append([name, settled, said])
        ok &= exits(c, 0) and len(settled) == 1 and said[0] == "answer=quiet" and settled[0] - 10 <= int(said[1]) < settled[0] + 300
    return ok, dict(r, out=out)


@case
def the_pipes_are_the_tests_alone(a):
    look = "ls /dev/hs 2>/dev/null | tr '\\n' ' '; echo ."
    two = lambda **kw: plan([], [service("a", sh(look + "; " + FOREVER)), service("check", sh(NOW + look + "; if [ -p /dev/hs/faults ]; then " + QUIET + ANSWER + "fi"), test=True, **kw)])
    out, ok = [], True
    for name, kw in (("root", {}), ("user", dict(user=(1000, 1000), readonly=True)), ("init", dict(init=True))):
        r = with_faults(a, "pipes-" + name, two(**kw), schedule([]))
        c = r["console"]
        out.append([name, c.of(0), c.of(1)])
        ok &= exits(c, 0) and c.of(0) == ["."] and c.of(1)[0] == "faults faults-done ." and c.of(1)[1].startswith("answer=quiet ")
    r = boot(a, "pipes-none", two(), [a.image])  # a target without faults
    out.append(["none", r["console"].of(1)])
    ok &= exits(r["console"], 0) and r["console"].of(1) == ["."]
    return ok, dict(r, out=out)


@case
def a_word_that_is_neither_stops_the_run_and_so_do_hidden_pipes(a):
    out, ok = [], True
    for i, (words, mounts, want) in enumerate((("echo quite > /dev/hs/faults; sleep 1", (), "faults-ask 0"),
                                               ("printf 12345678901234567 > /dev/hs/faults; sleep 1", (), "faults-ask 0"),
                                               ("sleep 1", ("tmpfs /dev/hs - - rw",), "faults-pipe 2"))):
        r = with_faults(a, "wrong-%d" % i, plan([], [service("a", sh(FOREVER)), service("check", sh(words), test=True, mounts=mounts)]), schedule([]))
        out.append(r["console"].our()[-1:])
        ok &= out[-1] == ["HS_LAUNCH_FAIL " + want] and not r["console"].our("HS_EXIT")
    return ok, dict(r, out=out)


@case
def without_the_mark_nothing_is_read(a):
    # a target without faults: a schedule on the device is not even looked at
    r = boot(a, "no-mark", plan(["n"], [service("a", sh(FOREVER), nets=[0]), service("check", sh("sleep 1"), test=True, nets=[0])]), [a.image],
             fields={"faults": b"nonsense"})
    c = r["console"]
    r2 = boot(a, "bad-mark", plan(["n"], [service("check", sh("true"), test=True, nets=[0])]), [a.image], faults="yes\n")
    return exits(c, 0) and [e[2:] for e in c.events()] == [("start", 1, "-")] and r2["console"].our()[-1:] == ["HS_LAUNCH_FAIL faults-mode 22"], r


@case
def faults_and_seeded_preemption_together(a):
    text = drawn()[10]
    want = {(int(f[1]), int(f[5]) // MS) for f in (l.split() for l in text.splitlines() if l.startswith("fault "))}
    r = with_faults(a, "both", plan(["peers", "front"], [service(n, sh("while :; do :; done"), nets=[0, 1]) for n in ("a", "b")] + [
        service("check", sh("sleep 7"), test=True, nets=[1])]), text, off=None)
    c = r["console"]
    began = [(int(d[3:]), t) for _, _, d, t in r["faults"] if d.startswith("on:")]
    ended = {int(d[4:]) for _, _, d, _ in r["faults"] if d.startswith("off:")}
    late = [t - dict(want)[n] for n, t in began]
    r["out"] = late
    return exits(c, 0) and [n for n, _ in began] == sorted(n for n, _ in want) == sorted(ended) and all(0 <= x <= 100 for x in late), r


# ---- what the host's tests are given to read ----

def spoken(text):
    """What the supervisor's lines say from the start of the test on, without the times."""
    lines = [l.split(" ") for l in text.splitlines() if l.startswith("HS_")]
    first = next(i for i, l in enumerate(lines) if l[0] == "HS_JOB")
    return [" ".join(l[:2] + l[3:] if l[0] == "HS_EVENT" else l) for l in lines[first:]]


def kept_console(name):
    with open(os.path.join(HERE, "fault_consoles.txt")) as f:
        blocks = f.read().split("== ")[1:]
    return next(b.split("-- console\n", 1) for b in blocks if b.startswith(name + "\n"))


def as_the_host_reads_it(a, name, text, r):
    """Whether the guest still writes what the host's tests are given. What it wrote is left in the scratch folder."""
    said = r["text"][r["text"].index("HS_RUNNER"):].replace("\r", "")
    os.makedirs(os.path.join(a.scratch, "consoles"), exist_ok=True)
    with open(os.path.join(a.scratch, "consoles", name), "w") as f:
        f.write("== %s\n%s-- console\n%s" % (name, text, said))
    head, kept = kept_console(name)
    r["out"] = spoken(said)
    return head == name + "\n" + text and spoken(kept) == spoken(said)


@case
def the_host_is_tested_with_what_this_guest_writes(a):
    text = schedule([(1, "pause", 0, None, 200, 200), (2, "restart", 0, None, 600, 200), (3, "cut", 0, 0, 2200, 200), (4, "delay", 1, 0, 2600, 200, 50000, 0),
                     (5, "loss", 1, 0, 3000, 200, 300, 7), (6, "clock", None, None, 3400, 200, 60000, 0), (7, "partition", 1, 2, 3800, 200), (8, "kill", 1, None, 4200, 0)], 4900)
    r = with_faults(a, "every-kind", plan(["n"], [
        service("web", sh("echo up; " + FOREVER), nets=[0], health=(5000, 60, 0, ["true"])), service("other", sh("echo up; " + FOREVER), nets=[0]),
        service("check", sh("sleep 5.9; echo done"), test=True, nets=[0]),
    ]), text)
    return as_the_host_reads_it(a, "every-kind", text, r) and exits(r["console"], 0), r


@case
def the_host_is_tested_with_a_quiet_time_of_this_guest(a):
    text = schedule([(1, "pause", 0, None, 300, 1000), (2, "restart", 1, None, 350, 1000), (3, "cut", 0, 0, 2000, 200)], 2500, start="asked")
    r = with_faults(a, "quiet-kept", plan(["n"], [
        service("web", sh(FOREVER), nets=[0]), service("other", sh(FOREVER), health=(900, 9, 0, ["true"])),
        service("check", sh("sleep 0.5; " + GO + "sleep 0.65; " + QUIET + "read -t 5 w < /dev/hs/faults-done; echo \"answer=$w\"; sleep 0.5; " + GO + "sleep 3"), test=True, nets=[0]),
    ]), text)
    return as_the_host_reads_it(a, "quiet", text, r) and exits(r["console"], 0), r


# ---- a planted bug that needs a cut link (programs/hs_leader.c) ----

def drawn():
    """What the host draws for each seed."""
    with open(os.path.join(HERE, "fault_schedules.txt")) as f:
        blocks = f.read().split("== ")[1:]
    return {int(b.split("\n", 1)[0]): b.split("\n", 1)[1] for b in blocks}


def only(text, keep):
    """The schedule with only the faults that keep says yes to: number, kind, service, network, start and length in ms."""
    head, run, *rest = text.splitlines()
    kept = [l for l in rest if l.startswith("fault ") and keep(int(l.split()[1]))]
    return "\n".join([head, run] + kept + ["end %d" % len(kept)]) + "\n"


def pair(a, name, seed, text, mended=False):
    """One trial of the pair of nodes: its exit status is 1 when the test saw two leaders."""
    node = lambda i: service("node%d" % i, ["/hs-leader", "node", str(i), "10.77.0.%d" % (2 + i), "10.77.0.%d" % (3 - i)] + (["lease"] if mended else []),
                             nets=[0, 1])
    r = with_faults(a, name, plan(["peers", "front"], [
        node(0), node(1), service("watch", ["/hs-leader", "watch", "10.77.1.2", "10.77.1.3", "6000"], test=True, nets=[1]),
    ]), text, seed=seed)
    c = r["console"]
    ex = c.our("HS_EXIT")
    r["code"] = int(ex[0].split()[1]) if len(ex) == 1 and not c.our("HS_LAUNCH_FAIL") and not c.our("HS_SVC_END") else None
    r["said"] = c.of(2)
    return r


def terms(c, n):
    """The times in which node n led, in ms, by its own words. A node that is stopped or paused leads nobody. After a long pause it steps
    down before it does anything else, but says so a moment later: that moment (5 ms) does not count."""
    marks = [(int(t), w) for w, t in (l.split() for l in c.of(n))]
    marks += [(t // MS + (5 if k == "resume" else 0), k) for _, t, k, s, _ in c.events() if k in ("stop", "pause", "resume") and s == n]
    out, leads, runs, since = [], False, True, None
    for t, what in sorted(marks) + [(1 << 60, "stop")]:
        leads = what == "leads" or leads and what not in ("follows", "stop")
        runs = what != "pause" and (runs or what == "resume")
        if leads and runs and since is None:
            since = t
        elif not (leads and runs) and since is not None:
            out.append((since, t))
            since = None
    return out


def two_leaders(c):
    """When both nodes led, by their own words, and the faults that cut their network at that moment."""
    out = []
    for x in terms(c, 0):
        for y in terms(c, 1):
            t = max(x[0], y[0])
            if t < min(x[1], y[1]):
                cut = set()
                for _, at, k, s, d in c.events():
                    if at // MS <= t and k in ("cut", "heal") and str(s).endswith("/0"):
                        (cut.add if k == "cut" else cut.discard)(int(d.split(":")[1]))
                out.append((t, sorted(cut)))
    return out


def table(a, seeds):
    """Each seed with all its faults, with only the cuts of the nodes' own network, without those cuts, without any fault, and with the bug
    mended. The bug shows only where one of those cuts outlasts the time in which the other node takes over, and while it lasts."""
    texts, out, ok = drawn(), {}, True
    for seed in seeds:
        text = texts[seed]
        long = {int(f[1]) for f in (l.split() for l in text.splitlines()) if f[0] == "fault" and int(f[6]) > 150 * MS}
        cuts = [int(f[1]) for f in (l.split() for l in text.splitlines()) if f[0] == "fault" and f[2] == "cut" and f[4] == "0"]
        shows = 1 if seed in FOUND else 0
        tries = [("all", text, False, shows), ("cuts alone", only(text, lambda n: n in cuts), False, shows), ("no cut", only(text, lambda n: n not in cuts), False, 0),
                 ("no faults", only(text, lambda n: False), False, 0), ("mended", text, True, 0)]
        for i, (what, t, mended, want) in enumerate(tries):
            r = pair(a, "pair-%d-%d" % (seed, i), seed, t, mended)
            both = two_leaders(r["console"])
            out["%d %s" % (seed, what)] = [r["code"], both]
            ok &= r["code"] == want and bool(both) == bool(want) and all(long & set(cut) for _, cut in both)
    return ok, dict(r, out=out)


FOUND = (8, 10, 12)  # of 1 to 12, the seeds with a cut of the nodes' network of more than 250 ms, the time node 1 waits before it leads


@case
def no_io_ports_for_what_a_fault_starts(a):
    # the supervisor reads the schedule through the I/O ports; a service that a fault starts again, and its check, must not have them
    r = with_faults(a, "ports", plan([], [
        service("web", sh("/hs-compose-case ports; echo ports $?; exec sleep 1000"), health=(5000, 1, 0, ["/hs-compose-case", "ports"])),
        service("check", sh("sleep 6"), test=True, after=[(0, "healthy")]),
    ]), schedule([(1, "restart", 0, None, 1000, 1000)], 4000))
    c = r["console"]
    codes = c.our("HS_SVC_CHECK 0")
    after = [e[2:4] for e in c.events()]
    ok = exits(c, 0) and c.of(0) == ["ports 0", "ports 0"] and codes and set(codes) == {"HS_SVC_CHECK 0 0"} and ("healthy", 0) in after[after.index(("start", 0)):]
    return ok, dict(r, out=[c.of(0), codes, after])


@case
def the_bug_needs_a_cut_seeds_1_to_4(a):
    return table(a, range(1, 5))


@case
def the_bug_needs_a_cut_seeds_5_to_8(a):
    return table(a, range(5, 9))


@case
def the_bug_needs_a_cut_seeds_9_to_12(a):
    return table(a, range(9, 13))


def main():
    ap = argparse.ArgumentParser()
    for k in ("image-dir", "kernel", "qemu", "base", "scratch"):
        ap.add_argument("--" + k, required=True)
    ap.add_argument("--only", default="")
    ap.add_argument("--jobs", type=int, default=1, choices=range(1, 5))
    a = ap.parse_args()
    a.image_dir, a.kernel, a.qemu, a.base, a.scratch = (os.path.abspath(x) for x in (a.image_dir, a.kernel, a.qemu, a.base, a.scratch))
    os.makedirs(a.scratch, exist_ok=True)
    with open(a.base, "rb") as f:
        busybox = [e["body"] for e in cpio_newc.read_entries(f.read()) if e["name"] == "bin/busybox"][0]
    programs = []
    for p in ("hs-compose-case", "hs-leader"):
        with open(os.path.join(a.image_dir, "bin", "test", p), "rb") as f:
            programs.append((p, f.read()))
    a.image = busybox_image(busybox, *programs)
    names = [n for n in CASES if not a.only or n in a.only.split(",")]
    unknown = [n for n in a.only.split(",") if n and n not in CASES]
    if unknown:
        ap.error("no such case: " + ", ".join(unknown))

    def run(n):
        try:
            return CASES[n](a)
        except Exception as e:  # a console that cannot be read is a failed case, reported
            return False, {"error": repr(e)}

    failed = 0
    with concurrent.futures.ThreadPoolExecutor(a.jobs) as pool:
        for n, (ok, r) in zip(names, pool.map(run, names)):
            failed += not ok
            info = {k: v for k, v in r.items() if k in ("rc", "timed_out", "error", "dir", "at", "out", "faults")}
            print("PASS" if ok else "FAIL", n, json.dumps(info), flush=True)
    print(json.dumps({"PASS": len(names) - failed, "FAIL": failed}))
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
