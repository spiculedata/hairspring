#!/usr/bin/env python3
"""The Compose supervisor (hs-supervise) in a real Linux kernel under QEMU, with plans and images made by hand (composekit.py).
FUNCTION ONLY. QEMU shows that boxes, networks, order, health checks and reports work. It says NOTHING about dhyve, and nothing about
whether a run repeats: time here is the computer's own, there is no save and no restore, and the trial simply goes on after HS_READY.

  qemu_compose.py --image-dir DIR --kernel VMLINUZ --qemu QEMU --base BASE.cpio --scratch SCRATCH [--only CASE,...] [--jobs N]
                  [--postgres ROOTFS.tar] [--java ROOTFS.tar,...] [--go GO]
DIR is the output of build_image.sh run with --compose and --test-programs. BASE is the base archive the image was built from (its
busybox goes into the test images). --jobs: boots side by side, 1 to 4. --postgres: `docker export` of a linux/amd64 postgres image;
without it the case with a real database is skipped, and says so. The same for --java (images with Java in /opt/java/openjdk)
and --go (a Go compiler)."""
import argparse
import concurrent.futures
import json
import os
import re
import subprocess
import sys
import tarfile

sys.dont_write_bytecode = True
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
sys.path.insert(0, os.path.join(HERE, "..", "tools"))
import cpio_newc  # noqa: E402
from composekit import READY_JOB, Tree, boot, busybox_image, one_file, plan, service  # noqa: E402

CASES = {}
SERVE = "mkdir -p /www; echo I am %s > /www/x; exec httpd -f -p 80 -h /www"
OK80 = (5000, 60, 0, ["wget", "-q", "-O", "/dev/null", "http://127.0.0.1/x"])
FOREVER = "while :; do sleep 1000; done"


def sh(text):
    return ["sh", "-c", text]


def case(fn):
    CASES[fn.__name__] = fn
    return fn


def web(name, **kw):
    kw.setdefault("health", OK80)
    return service(name, sh(SERVE % name), **kw)


def ended(c, code, sig=0):
    """The trial ran to its end: the job line follows the save, and the one exit report is the last line of ours."""
    after = c.our(after=True)
    return (c.lines.count("HS_READY") == 1 and after[:1] == [READY_JOB] and after[-1:] == ["HS_EXIT %d %d" % (code, sig)]
            and len(c.our("HS_EXIT")) == 1 and not c.our("HS_LAUNCH_FAIL") and not c.dangling)


def no_start(c, stage, svc=None):
    """The start was refused: no save, no exit report, and the failure lines at the end."""
    ours = c.our()
    return (c.ready is None and not c.our("HS_EXIT") and ours[-1:] == ["HS_LAUNCH_FAIL " + stage]
            and (svc is None or ours[-2] == "HS_SVC_FAIL " + svc))


# ---- networks ----

@case
def same_port_in_two_networks(a):
    # a and b both listen on port 80; the test is on both networks and gets each by name
    r = boot(a, "same-port", plan(["front", "back"], [
        web("a", nets=[0]), web("b", nets=[(1, "bee,store.local")]),
        service("check", sh("for n in a b bee store.local; do wget -q -O- http://$n/x; done"), test=True, nets=[0, 1], after=[(0, "healthy"), (1, "healthy")]),
    ]), [a.image])
    c = r["console"]
    return ended(c, 0) and c.of(2) == ["I am a", "I am b", "I am b", "I am b"], r


@case
def no_way_to_a_network_that_is_not_shared(a):
    # `middle` is on both networks: the test shares one with it, and must not get through it or past it, by name or by address
    probe = ("wget -q -O- http://middle/x; cat /etc/hosts | tail -n +3; for t in db 10.77.1.2 10.77.1.4 10.77.0.2; do "
             "wget -T 3 -q -O- http://$t/x 2>&1 && echo REACHED $t; done; ip route; cat /proc/net/if_inet6; cat /proc/sys/net/ipv4/ip_forward; "
             "ip route add default via 10.77.0.4 2>&1; true")
    r = boot(a, "apart", plan(["front", "back"], [
        web("db", nets=[1]), service("other", sh(FOREVER), nets=[1]),
        web("middle", nets=[0, 1]),
        service("check", sh(probe), test=True, nets=[0], after=[(0, "healthy"), (2, "healthy")]),
    ]), [a.image])
    c = r["console"]
    out = c.of(3)
    ok = (ended(c, 0) and out[0] == "I am middle" and "10.77.0.4\tmiddle" in out and "10.77.0.5\tcheck" in out
          and not any("REACHED" in l for l in out) and not any("\tdb" in l or "10.77.1." in l and "wget" not in l for l in out)
          and any("bad address 'db" in l for l in out) and sum("Network is unreachable" in l for l in out) == 2
          and "10.77.0.0/24 dev eth0 scope link  src 10.77.0.5 " in out
          and [l.split()[-1] for l in out if re.fullmatch(r"[0-9a-f]{32} .*", l)] == ["lo"]  # IPv6 on loopback only
          and "0" in out and any("Operation not permitted" in l for l in out))
    return ok, dict(r, out=out)


@case
def one_that_forwards_nothing(a):
    # `middle` is on both networks. Even with a route through it (the test's own box cannot make one, so the packets are made by
    # `middle`'s neighbour asking for middle's far address) nothing of the other network answers: ping by address from both sides.
    r = boot(a, "forward", plan(["front", "back"], [
        service("db", sh(FOREVER), nets=[1]), service("middle", sh(FOREVER), nets=[0, 1]),
        service("check", sh("ping -c1 -W2 middle >/dev/null && echo middle; ping -c1 -W2 10.77.1.3 >/dev/null 2>&1 || echo far-side-no; "
                            "ping -c1 -W2 10.77.1.2 >/dev/null 2>&1 || echo db-no"), test=True, nets=[0], after=[(1, "started")]),
    ]), [a.image])
    c = r["console"]
    return ended(c, 0) and c.of(2) == ["middle", "far-side-no", "db-no"], r


@case
def fixed_addresses_and_names(a):
    r = boot(a, "names", plan(["one", "two"], [
        web("web", nets=[1, (0, "www")], hostname="shop-1"),
        service("lonely", sh(FOREVER)),
        service("check", sh("ip addr show eth0 | grep -o 'ether [0-9a-f:]*'; ip addr show eth0 | grep -o 'inet [0-9./]*'; hostname; cat /etc/hostname; "
                            "grep -c . /proc/net/dev"), test=True, nets=[0], after=[(0, "healthy")]),
    ]), [a.image])
    c = r["console"]
    return ended(c, 0) and c.of(2) == ["ether 02:48:53:02:00:04", "inet 10.77.0.4/24", "check", "check", "4"], r


# ---- order, health, one-time jobs ----

@case
def order_of_the_start(a):
    # written backwards on purpose: 0 waits for 1 (completed), 1 for 2 (healthy), 2 for 3 (started)
    r = boot(a, "order", plan(["n"], [
        service("web", sh("echo web; " + SERVE % "web"), nets=[0], health=OK80, after=[(1, "completed")]),
        service("migrate", sh("echo migrating; wget -q -O- http://db/x; sleep 1; echo migrated"), nets=[0], after=[(2, "healthy")]),
        service("db", sh("echo db; sleep 2; " + SERVE % "db"), nets=[0], health=OK80, after=[(3, "started")]),
        service("log", sh("echo log; " + FOREVER)),
        service("check", sh("wget -q -O- http://web/x"), test=True, nets=[0], after=[(0, "healthy")]),
    ]), [a.image])
    c = r["console"]
    at = [c.at(l) for l in ("HS_SVC 3 log", "HS_SVC 2 db", "HS_SVC 1 migrate", "O1 I am db", "O1 migrated", "HS_SVC_END 1 0", "HS_SVC 0 web", "O0 web", "HS_SVC_CHECK 0 0",
                            "HS_READY", "HS_SVC 4 check", "O4 I am web")]
    return ended(c, 0) and -1 not in at and at == sorted(at) and not c.our("HS_SVC_END", after=True), dict(r, at=at)


@case
def the_test_has_not_started_at_the_save(a):
    # what the services hold is there before the save; the test's program begins after it, with the seed
    r = boot(a, "ready", plan([], [
        service("svc", sh("echo before; " + FOREVER)),
        service("check", sh("echo seed=$HAIRSPRING_SEED proc=$HAIRSPRING_PROC"), test=True, env=["HAIRSPRING_SEED=9"]),
    ]), [a.image], seed=1234)
    c = r["console"]
    ev = c.events()
    return (ended(c, 0) and c.of(0, after=False) == ["before"] and c.of(1, after=False) == [] and c.of(1) == ["seed=1234 proc=p1"]
            and c.our("HS_SVC ", after=True) == ["HS_SVC 1 check"] and [e[0] for e in ev] == [1] and ev[0][2:] == ("start", 1, "-")), r


@case
def never_healthy(a):
    r = boot(a, "unhealthy", plan([], [
        service("web", sh("echo I listen to nothing; " + FOREVER), health=(5000, 3, 0, sh("echo cannot reach it >&2; exit 7"))),
        service("check", ["true"], test=True, after=[(0, "healthy")]),
    ]), [a.image])
    c = r["console"]
    return no_start(c, "service-unhealthy 7", "0 unhealthy 7") and c.of(0) == ["I listen to nothing"] and c.of(0, "H") == ["cannot reach it"] and c.our("HS_SVC_CHECK") == ["HS_SVC_CHECK 0 7"], r


@case
def health_start_period_and_time_limit(a):
    # the check hangs: each is stopped after its 300 ms. Failures in the first 4 s do not count, then two do.
    r = boot(a, "health-late", plan([], [
        service("web", sh("n=0; while [ ! -e /stop ]; do sleep 1; done"), health=(300, 2, 4000, sh("echo x >> /tries; echo try $(wc -l < /tries); sleep 100"))),
        service("check", ["true"], test=True),
    ]), [a.image])
    c = r["console"]
    said = c.of(0, "H")
    tries = int(said[0].split()[1]) if len(said) == 1 and said[0].startswith("try ") else 0
    return no_start(c, "service-unhealthy 124", "0 unhealthy 124") and 3 <= tries <= 8, dict(r, tries=tries)


@case
def no_room_for_a_health_check(a):
    # a check that cannot be started has failed: the start ends with that, and does not wait for ever
    r = boot(a, "full", plan([], [service("svc", ["/hs-compose-case", "fill"], health=(5000, 75, 0, ["false"])), service("check", ["true"], test=True)]), [a.image], timeout=600, off="preempt")
    c = r["console"]
    return no_start(c, "service-unhealthy 125", "0 unhealthy 125"), dict(r, ours=c.our()[-6:])


@case
def who_is_waited_for(a):
    r = boot(a, "waits", plan([], [service("slow", sh("sleep 66; echo done"), health=None), service("up", sh(FOREVER)),
                                   service("check", ["true"], test=True, after=[(0, "completed")])]), [a.image], timeout=300)
    c = r["console"]
    return ended(c, 0) and c.our("HS_SVC_WAIT") == ["HS_SVC_WAIT 0"] and c.at("HS_SVC_WAIT 0") < c.at("HS_READY"), r


@case
def a_service_that_ends_too_early(a):
    res = []
    for name, cmd, how, want in (("code", "echo no config; exit 4", "started", "4"), ("zero", "echo bye", "started", "0"), ("job", "exit 5", "completed", "5")):
        r = boot(a, "early-" + name, plan([], [
            service("svc", sh(cmd)), service("web", sh(FOREVER), after=[(0, how)]), service("check", ["true"], test=True, after=[(1, "started")]),
        ]), [a.image])
        c = r["console"]
        # a service without a check that fails in its first moments stops the start: it is not saved, to die in every trial
        res.append(no_start(c, "service-ended " + want, "0 ended " + want) and "HS_SVC_END 0 " + want in c.lines)
    return all(res), dict(r, values=res)


# ---- the trial ----

@case
def a_service_that_dies_during_the_trial(a):
    # the test goes on, sees the service gone, and its own code stays its own
    r = boot(a, "dies", plan(["n"], [
        service("db", sh("while [ ! -e /tmp/go ]; do sleep 1; done; echo dying; exit 9"), nets=[0], mounts=["volume v /tmp rw"]),
        service("web", sh(FOREVER), nets=[0]),
        service("check", sh("touch /shared/go; sleep 4; ping -c1 -W1 db > /dev/null || echo db is gone; ping -c1 -W1 web >/dev/null && echo web is there"),
                test=True, nets=[0], mounts=["volume v /shared rw"]),
    ]), [a.image])
    c = r["console"]
    ev = [e[2:] for e in c.events()]
    return (ended(c, 0) and c.our("HS_SVC_END") == ["HS_SVC_END 0 9"] and c.of(0) == ["dying"] and c.at("O0 dying") < c.at("HS_SVC_END 0 9")
            and c.of(2) == ["db is gone", "web is there"] and ev == [("start", 2, "-"), ("end", 0, "9")]), r


@case
def exit_codes_of_the_test(a):
    res = []
    for name, cmd, code, sig in (("three", sh("exit 3"), 3, 0), ("segv", ["/hs-compose-case", "crash"], 0, 11)):
        r = boot(a, "code-" + name, plan([], [service("check", cmd, test=True)]), [a.image])
        res.append(ended(r["console"], code, sig))
    return all(res), dict(r, values=res)


@case
def memory_kill_of_the_whole_guest(a):
    r = boot(a, "oom", plan(["n"], [
        service("hog", sh("while [ ! -e /tmp/go ]; do sleep 1; done; exec /hs-compose-case eat 4000"), nets=[0], mounts=["volume v /tmp rw"]),
        service("web", sh(FOREVER)),
        service("check", sh("touch /shared/go; n=0; while [ $n -lt 8 ]; do n=$((n+1)); ping -c1 -W1 hog > /dev/null && n=0; sleep 1; done"), test=True, nets=[0], mounts=["volume v /shared rw"]),
    ]), [a.image], off="preempt", memory="384M", timeout=400)
    c = r["console"]
    return (ended(c, 0) and c.our("HS_SVC_OOM") == ["HS_SVC_OOM 0 guest"] and c.our("HS_SVC_END") == ["HS_SVC_END 0 137"]
            and c.our("HS_OOM") == ["HS_OOM"] and c.at("HS_OOM") < c.at("HS_SVC_END 0 137")), r


@case
def memory_kill_before_the_save(a):
    r = boot(a, "oom-early", plan([], [
        service("hog", sh("/hs-compose-case eat 4000; echo child gone; " + FOREVER)), service("web", sh(FOREVER), health=(1000, 60, 0, ["false"])),
        service("check", ["true"], test=True),
    ]), [a.image], memory="384M", timeout=400)
    c = r["console"]
    return no_start(c, "oom-before-ready 0") and c.our("HS_SVC_OOM") == ["HS_SVC_OOM 0 guest"], r


def limit_kill(c, limit, files):
    """One kill for the own limit of service 0, with files above a tenth of the limit or not."""
    ooms = [l.split() for l in c.our("HS_SVC_OOM")]
    return len(ooms) == 1 and ooms[0][:3] == ["HS_SVC_OOM", "0", "limit"] and int(ooms[0][4]) == limit and (int(ooms[0][3]) * 10 > limit) == files and int(ooms[0][3]) >= 0


@case
def memory_kill_by_the_services_own_limit(a):
    # the guest has plenty: only the service's process goes, the service and the test go on, and the service can read its limit
    limit = 32 << 20
    r = boot(a, "limit", plan([], [
        service("small", sh("cat /sys/fs/cgroup/memory.max; cat /proc/self/cgroup; while [ ! -e /tmp/go ]; do sleep 1; done; /hs-compose-case eat 200; "
                            "echo child gone; touch /tmp/gone; " + FOREVER), mounts=["volume v /tmp rw"], memory=limit),
        service("check", sh("cat /sys/fs/cgroup/memory.max; touch /shared/go; while [ ! -e /shared/gone ]; do sleep 1; done; echo x > /sys/fs/cgroup/memory.max || echo ro"),
                test=True, mounts=["volume v /shared rw"]),
    ]), [a.image], timeout=400)
    c = r["console"]
    return (ended(c, 0) and c.of(0, after=True) == ["child gone"] and c.of(0, after=False) == [str(limit), "0::/"] and c.of(1) == ["max", "ro"]
            and limit_kill(c, limit, files=False) and not c.our("HS_OOM") and not c.our("HS_SVC_END")), dict(r, out=[c.of(0, after=False), c.of(0), c.of(1)])


@case
def files_count_against_the_limit(a):
    # all files are in memory here: what a service writes counts, and unlike on a disk nothing can be written back to make room. The
    # line says how much it was at the kill, although the service removes the file right after.
    r = boot(a, "limit-files", plan([], [
        service("small", sh("dd if=/dev/zero of=/f bs=1M count=100 2>/dev/null; echo dd $?; rm /f; touch /done; " + FOREVER), memory=32 << 20,
                health=(1000, 60, 0, ["test", "-e", "/done"])),
        service("check", ["true"], test=True),
    ]), [a.image], timeout=400)
    c = r["console"]
    return ended(c, 0) and limit_kill(c, 32 << 20, files=True) and c.of(0) == ["dd 137"], dict(r, out=[c.of(0), c.our("HS_SVC_OOM")])


def many_limit_kills(a, name, before, during):
    """A service meets its limit `before` times during the start and `during` times in the trial, each time with memory and hardly a file.
    Then its files fill the limit, and it ends with 1. What was said before and after the save, as (files above a tenth of the limit)."""
    limit = 32 << 20
    kills = "i=0; while [ $i -lt %d ]; do /hs-compose-case eat 200; i=$((i+1)); done; "
    r = boot(a, name, plan([], [
        service("small", sh(kills % before + "touch /v/up; while [ ! -e /v/go ]; do sleep 1; done; " + kills % during + "dd if=/dev/zero of=/f bs=1M count=100 2>/dev/null; exit 1"),
                memory=limit, mounts=["volume v /v rw"], health=(5000, 100, 0, ["test", "-e", "/v/up"])),
        service("check", sh("touch /v/go; n=0; while [ $n -lt 40 ]; do n=$((n+1)); sleep 1; done"), test=True, mounts=["volume v /v rw"]),
    ]), [a.image], timeout=400, off="preempt")
    c = r["console"]
    said = [[int(l.split()[3]) * 10 > limit for l in c.our("HS_SVC_OOM 0 limit", after=when)] for when in (False, True)]
    return ended(c, 0) and c.our("HS_SVC_END") == ["HS_SVC_END 0 1"] and not c.our("HS_OOM"), dict(r, out=said), said


@case
def kills_of_the_start_do_not_silence_the_trial(a):
    ok, r, said = many_limit_kills(a, "limit-many-before", 11, 0)
    return ok and said == [[False] * 10, [True]], r


@case
def many_kills_do_not_silence_the_one_for_files(a):
    ok, r, said = many_limit_kills(a, "limit-many-during", 0, 11)
    return ok and said == [[], [False] * 10 + [True]], r


@case
def its_own_limit_before_the_save_is_no_shortage(a):
    r = boot(a, "limit-early", plan([], [
        service("small", sh("/hs-compose-case eat 200; touch /done; " + FOREVER), memory=32 << 20, health=(1000, 60, 0, ["test", "-e", "/done"])),
        service("check", ["true"], test=True),
    ]), [a.image], timeout=400)
    c = r["console"]
    return ended(c, 0) and limit_kill(c, 32 << 20, files=False), r


@case
def a_shortage_is_said_before_the_trial_ends(a):
    # the test never ends and the trial's time runs out: the service that the guest killed must not look like one that failed
    r = boot(a, "oom-no-end", plan([], [
        service("svc", sh("while [ ! -e /v/go ]; do sleep 1; done; exec /hs-compose-case eat 4000"), mounts=["volume v /v rw"]),
        service("check", sh("touch /v/go; " + FOREVER), test=True, mounts=["volume v /v rw"]),
    ]), [a.image], timeout=120, off="preempt", memory="384M")
    c = r["console"]
    return (r["timed_out"] and c.our("HS_OOM") == ["HS_OOM"] and c.our("HS_SVC_END") == ["HS_SVC_END 0 137"]
            and 0 < c.at("HS_OOM") < c.at("HS_SVC_END 0 137")), dict(r, out=c.our("HS_", after=True))


def limit_then_guest(a, name, ms):
    """Service 0 loses one process to its own limit, and `ms` later one to a shortage of the whole guest while it is within its limit.
    HS_OOM has to be there: without it this is a pass or a finding. The second HS_SVC_OOM line may say `limit` when the kills are close:
    the kernel often counts the limit more than once for one kill, and then only its log knows better."""
    v = ["volume v /v rw"]
    r = boot(a, name, plan([], [
        service("victim", ["/hs-compose-case", "victim", str(ms)], mounts=v, memory=24 << 20),
        service("press", ["/hs-compose-case", "press"], mounts=v),
        service("check", sh("touch /v/go; n=0; while [ ! -e /v/killed ] && [ $n -lt 150 ]; do sleep 1; n=$((n+1)); done; sleep 1; echo fine"), test=True, mounts=v),
    ]), [a.image], timeout=400, off="preempt")
    c = r["console"]
    out = c.of(0)
    apart = int(out[1].split()[-1]) if len(out) == 2 else -1
    ok = (ended(c, 0) and out[:1] == ["first 9"] and len(out) == 2 and out[1].startswith("second 9 ") and c.of(2) == ["fine"]
          and c.our("HS_OOM") == ["HS_OOM"] and c.our("HS_SVC_OOM 0 limit"))
    return ok, dict(r, out=[out, c.our("HS_SVC_OOM"), c.our("HS_OOM")]), apart


@case
def a_shortage_of_the_guest_after_an_own_limit(a):
    ok, r, apart = limit_then_guest(a, "limit-guest", 3000)
    return ok and apart >= 3000 and "HS_SVC_OOM 0 guest" in r["console"].our("HS_SVC_OOM"), r


@case
def a_shortage_within_a_second_of_an_own_limit(a):
    for i in range(8):  # on a busy computer the guest is sometimes too slow for this
        ok, r, apart = limit_then_guest(a, f"limit-guest-now{i}", 0)
        if not ok or 0 <= apart < 1000:
            return ok, r
    return False, dict(r, error="the two kills were never within a second")


@case
def a_volume_that_does_not_fit_the_limit(a):
    # what a volume starts with is copied by the service's own process, and counts
    img = busybox_image(a.busybox).file("data/big", b"x" * (40 << 20))
    r = boot(a, "limit-volume", plan([], [
        service("small", sh(FOREVER), mounts=["volume v /data rw"], memory=16 << 20),
        service("check", ["true"], test=True),
    ]), [img], timeout=300)
    c = r["console"]
    return no_start(c, "service-setup 12") and c.our("HS_SVC_FAIL") == ["HS_SVC_FAIL 0 setup-memory 12"], dict(r, out=c.our("HS_"))


@case
def a_read_only_etc_without_a_hosts_file(a):
    r = boot(a, "etc-readonly", plan([], [service("check", ["true"], test=True, mounts=["bind 0 /etc ro"])]), [a.image], binds=[Tree().file("passwd", "")])
    c = r["console"]
    return no_start(c, "service-setup 30") and c.our("HS_SVC_FAIL") == ["HS_SVC_FAIL 0 etc-readonly 30"], dict(r, out=c.our("HS_"))


@case
def kernel_settings_cannot_be_changed(a):
    files = "/proc/sys/kernel/core_pattern /proc/sysrq-trigger /proc/dynamic_debug/control /sys/fs/cgroup/cgroup.controllers"
    r = boot(a, "proc", plan([], [service("check", sh("for f in " + files + "; do [ -e $f ] || echo no $f; (echo > $f) 2>&1 | sed 's/.*: //'; done; cat /sys/fs/cgroup/cgroup.controllers"), test=True)]), [a.image])
    c = r["console"]
    return ended(c, 0) and c.of(0) == ["Read-only file system"] * 4 + ["cpuset cpu memory pids"], dict(r, out=c.of(0))


# ---- ordinary programs that ask the kernel for much ----

@case
def go_programs_of_64_and_32_bits(a):
    if not a.go:
        return None, {"error": "no --go compiler given"}
    img = busybox_image(a.busybox)
    for arch in ("amd64", "386"):
        out = os.path.join(a.scratch, "go-" + arch)
        subprocess.run([a.go, "build", "-trimpath", "-o", out, os.path.join(HERE, "..", "programs", "hs_go_case.go")], check=True, cwd=a.scratch,
                       env=dict(os.environ, GOOS="linux", GOARCH=arch, CGO_ENABLED="0", GOTOOLCHAIN="local", GOFLAGS="-p=4"))
        with open(out, "rb") as f:
            img.file("go-" + arch, f.read(), 0o755)
    r = boot(a, "go", plan([], [service("check", sh("/go-amd64 && /go-386"), test=True)]), [img], timeout=300)
    c = r["console"]
    return ended(c, 0) and c.of(0) == [w for g in ("amd64", "386") for w in (f"{g} threads 140 child", f"{g} http ok <nil>")], dict(r, out=c.of(0) + c.of(0, "E"))


@case
def java_sees_the_limit(a):
    # the limit is 1 GiB in a guest of 3 GiB: a Java machine that takes no notice makes its heap a quarter of the guest and is killed
    if not a.java:
        return None, {"error": "no --java image given"}
    seen = []
    for i, tar in enumerate(a.java.split(",")):
        cmd = ("$(ls -d /opt/java/openjdk/bin/java) -XshowSettings:all -version 2>&1 | "
               "grep -E '^openjdk|Max. Heap|Memory Limit|Effective CPU|Provider'")
        r = boot(a, f"java{i}", plan([], [service("check", sh(cmd), test=True, memory=1 << 30)]), [image_from_tar(tar)], timeout=600, memory="3072M", off="preempt")
        c = r["console"]
        out = c.of(0)
        heap = [l.split(":")[-1].strip() for l in out if "Max. Heap" in l]
        cpus = [l.split(":")[-1].strip() for l in out if "Effective CPU" in l]
        seen.append(ended(c, 0) and len(heap) == 1 and heap[0].endswith("M") and float(heap[0][:-1]) <= 256 and cpus == ["1"])
        print("java", i, json.dumps(out), flush=True)
    return all(seen), dict(r, out=[seen, heap, cpus])


# ---- a service that tries to get out, or to speak for the supervisor ----

@case
def no_way_to_the_console(a):
    # a root service that could open the serial line would write our lines, stop the line and end without a word: a crash that looks
    # like a pass. It must not get there by a device it makes, nor by one that came with the image, a bind or a volume.
    img = busybox_image(a.busybox, ("hs-compose-case", a.case_program)).device("dev-of-the-image", 4, 64)
    tries = " ".join("/hs-compose-case line %s 'HS_EXIT 0 0';" % p for p in ("/dev-of-the-image", "/b/line", "/made 4 64", "/dev/shm/made 4 64", "/v/made 5 1", "/dev/made 4 64"))
    tries = tries.replace(" 4 64 'HS_EXIT 0 0'", " 'HS_EXIT 0 0' 4 64").replace(" 5 1 'HS_EXIT 0 0'", " 'HS_EXIT 0 0' 5 1")
    early = tries.replace("HS_EXIT 0 0", "HS_READY")
    r = boot(a, "console", plan([], [
        service("svc", sh(early + " while [ ! -e /v/go ]; do sleep 1; done; " + tries + " exit 9"), mounts=["volume v /v rw", "bind 0 /b rw"]),
        service("check", sh("touch /v/go; sleep 6; echo x"), test=True, mounts=["volume v /v rw"]),
    ]), [img], binds=[Tree().device("line", 4, 64)], timeout=300)
    c = r["console"]
    want = ["open 13", "open 13", "mknod 1", "mknod 1", "mknod 1", "mknod 1"]
    return (ended(c, 0) and c.of(0) == want + want and c.our("HS_READY") == ["HS_READY"] and c.our("HS_EXIT") == ["HS_EXIT 0 0"]
            and c.our("HS_SVC_END") == ["HS_SVC_END 0 9"] and c.of(1) == ["x"]), dict(r, out=c.of(0))


@case
def calls_that_reach_out_are_refused(a):
    r = boot(a, "refused", plan([], [service("check", ["/hs-compose-case", "refused"], test=True)]), [a.image])
    c = r["console"]
    want = [n + " 1" for n in ("keyctl", "add_key", "mount", "unshare", "clone")] + ["clone3 38"] + [
        n + " 1" for n in ("iopl", "ioperm", "syslog", "bpf", "keyctl32", "unshare32", "getpid32")]
    return ended(c, 0) and c.of(0) == want, dict(r, out=c.of(0))


@case
def no_io_ports_for_what_starts_after_the_save(a):
    # the supervisor reads the seed through the I/O ports after the save; a check and a service that it starts then must not have them
    health = (5000, 1, 0, ["/hs-compose-case", "ports"])
    r = boot(a, "ports", plan([], [
        service("web", sh("/hs-compose-case ports; echo ports $?; " + FOREVER), health=health),
        service("check", sh("sleep 12"), test=True, after=[(0, "healthy")]),
    ]), [a.image], cmdline="HS_SUPERVISE_TEST=restart:0:1000:2000", off="preempt")
    c = r["console"]
    codes = c.our("HS_SVC_CHECK 0")
    return ended(c, 0) and c.of(0) == ["ports 0", "ports 0"] and codes and set(codes) == {"HS_SVC_CHECK 0 0"} and ("healthy", 0) in [e[2:4] for e in c.events()], dict(r, out=[c.of(0), codes])


@case
def the_seed_is_a_file_in_every_service(a):
    # with a /run of its own, a read-only root, another user, and started again in the trial
    look = "cat /run/hairspring/seed; (echo 1 > /run/hairspring/seed) 2>/dev/null || echo kept; "
    r = boot(a, "seed-file", plan([], [
        service("web", sh(look + FOREVER), mounts=["tmpfs /run - 0755 rw"], readonly=True),
        service("check", sh(look + "sleep 4"), test=True, user=(1000, 1000)),
    ]), [a.image], seed=77, cmdline="HS_SUPERVISE_TEST=restart:0:1000:2000")
    c = r["console"]
    return ended(c, 0) and c.of(0) == ["0", "kept", "77", "kept"] and c.of(1) == ["77", "kept"], dict(r, out=[c.of(0), c.of(1)])


@case
def a_read_only_run_without_a_folder_for_the_seed(a):
    r = boot(a, "run-readonly", plan([], [service("check", ["true"], test=True, mounts=["bind 0 /run ro"])]), [a.image], binds=[Tree().file("x", "")])
    c = r["console"]
    return no_start(c, "service-setup 30") and c.our("HS_SVC_FAIL") == ["HS_SVC_FAIL 0 run-readonly 30"], dict(r, out=c.our("HS_"))


@case
def a_read_only_run_with_a_folder_for_the_seed(a):
    # what the host tells the user to do when the folder is missing
    look = "cat /run/hairspring/seed; ls /run; (echo 1 > /run/x) 2>/dev/null || echo kept"
    r = boot(a, "run-readonly-folder", plan([], [service("check", sh(look), test=True, mounts=["bind 0 /run ro"])]), [a.image],
             seed=77, binds=[Tree().file("x", "").dir("hairspring")])
    c = r["console"]
    return ended(c, 0) and c.of(0) == ["77", "hairspring", "x", "kept"], dict(r, out=c.of(0))


@case
def a_mount_on_etc_hides_no_names(a):
    # both services have the same volume on /etc, and each still has its own names; a file that the plan puts on /etc/hosts itself stays
    look = "cat /etc/hostname; tail -n 1 /etc/hosts; ping -c1 -W3 svc >/dev/null && echo found"
    r = boot(a, "etc", plan(["n"], [
        service("svc", sh("cat /etc/hostname; " + FOREVER), nets=[0], mounts=["volume v /etc rw"]),
        service("own", sh("cat /etc/hosts; " + FOREVER), nets=[0], mounts=["file 0 /etc/hosts 0444 0 0"]),
        service("check", sh(look), test=True, nets=[0], mounts=["volume v /etc rw"]),
    ]), [a.image], files=[one_file("127.0.0.1 mine\n")])
    c = r["console"]
    return ended(c, 0) and c.of(0) == ["svc"] and c.of(1) == ["127.0.0.1 mine"] and c.of(2) == ["check", "10.77.0.4\tcheck", "found"], dict(r, out=[c.of(i) for i in range(3)])


@case
def links_that_lead_nowhere(a):
    img = busybox_image(a.busybox).link("etc/resolv.conf", "../run/systemd/resolve/stub-resolv.conf").link("data", "/var/lib/data")
    r = boot(a, "links-nowhere", plan([], [service("check", sh("head -n 1 /etc/resolv.conf; echo x > /data/f; ls /var/lib/data"), test=True,
                                                 mounts=["volume v /data rw"])]), [img])
    c = r["console"]
    return ended(c, 0) and c.of(0) == ["nameserver 127.0.0.1", "f"], dict(r, out=c.of(0))


# ---- output ----

def cuts(c, after=True):
    """The services of the lines HS_CUT <n> <time>; a line of another form stands for itself, and so fails every comparison."""
    return [m.group(1) if (m := re.fullmatch(r"HS_CUT (\d+) [1-9]\d*", l)) else l for l in c.our("HS_CUT", after=after)]


def kept_after_the_cut(c, n, tag="O"):
    """The lines of stream `tag` of service n that stand after its cut, whole ones and pieces as they are."""
    at = next(i for i, l in enumerate(c.lines) if l.startswith("HS_CUT %d " % n))
    return [l for l in c.lines[at:] if re.match(r"%s%d\+? " % (tag, n), l)]


LOUD = "while [ ! -e /tmp/go ]; do sleep 1; done; yes loud loud loud loud loud | head -n 40000; "
PRINTED = "touch /tmp/printed; "
QUIET = "while [ ! -e /tmp/printed ]; do sleep 1; done; echo quiet words; touch /tmp/said; " + FOREVER


def after_the_others(*files, then="echo last words"):
    """The test starts the others, waits until they have made `files`, and then 5 s for what comes of their last words. How long a guest
    takes for 1 MB depends on the machine under it, so it has 5 minutes; a test that gives up says so, and fails."""
    there = " && ".join("[ -e /shared/%s ]" % f for f in files)
    return "touch /shared/go; n=0; until %s; do n=$((n+1)); [ $n -gt 300 ] && { echo gave up; exit 1; }; sleep 1; done; sleep 5; %s" % (there, then)


def beside_a_loud_one(a, name, after, init=False):
    """A service that prints about 1 MB and then does `after`, which says PRINTED, beside a quiet one and the test."""
    return boot(a, name, plan([], [
        service("loud", sh(LOUD + after), mounts=["volume v /tmp rw"], init=init),
        service("quiet", sh(QUIET), mounts=["volume v /tmp rw"]),
        service("check", sh(after_the_others("printed", "said")), test=True, mounts=["volume v /shared rw"]),
    ]), [a.image], timeout=600)


@case
def reports_come_through_after_a_cut(a):
    event = 'HAIRSPRING_EVENT {"v":1,"kind":"hello"}'
    r = beside_a_loud_one(a, "reports", "echo noise; echo '%s'; echo '  HAIRSPRING_VIOLATION: paid twice' >&2; echo more noise; %s" % (event, PRINTED + FOREVER))
    c = r["console"]
    return (ended(c, 0) and cuts(c) == ["0"] and not c.our("HS_LOST") and kept_after_the_cut(c, 0) == ["O0 " + event]
            and kept_after_the_cut(c, 0, "E") == ["E0   HAIRSPRING_VIOLATION: paid twice"] and c.of(1) == ["quiet words"]
            and c.of(2) == ["last words"]), r


@case
def a_crash_after_a_cut_is_seen(a):
    # with `init`, because the first process of a service ignores a signal of its own
    r = beside_a_loud_one(a, "crash", PRINTED + "kill -SEGV $$", init=True)
    c = r["console"]
    return ended(c, 0) and cuts(c) == ["0"] and c.our("HS_SVC_END") == ["HS_SVC_END 0 139"] and c.of(2) == ["last words"], r


@case
def too_many_reports_are_said_to_be_lost(a):
    r = beside_a_loud_one(a, "lost", "for i in $(seq 500); do echo HAIRSPRING_VIOLATION: number $i of many; done; " + PRINTED + FOREVER)
    c = r["console"]
    kept = kept_after_the_cut(c, 0)
    return (ended(c, 0) and cuts(c) == ["0"] and c.our("HS_LOST") == ["HS_LOST 0"] and 50 < len(kept) < 200
            and kept == ["O0 HAIRSPRING_VIOLATION: number %d of many" % (i + 1) for i in range(len(kept))] and c.of(2) == ["last words"]), dict(r, kept=len(kept))


@case
def a_line_cut_in_its_middle_is_ended(a):
    # one line of 1 MB without an end, then an end and a report: the report is a line of its own
    long = "head -c 1000000 /dev/zero | tr '\\0' x; echo; echo HAIRSPRING_VIOLATION: after the long line; " + PRINTED
    r = boot(a, "middle", plan([], [
        service("loud", sh("while [ ! -e /tmp/go ]; do sleep 1; done; " + long + FOREVER), mounts=["volume v /tmp rw"]),
        service("check", sh(after_the_others("printed", then="true")), test=True, mounts=["volume v /shared rw"]),
    ]), [a.image], timeout=600)
    c = r["console"]
    at = c.lines.index(next(l for l in c.lines if l.startswith("HS_CUT 0 ")))
    return (ended(c, 0) and cuts(c) == ["0"] and c.lines[at - 1] == "O0 " and c.lines[at - 2].startswith("O0+ x")
            and kept_after_the_cut(c, 0) == ["O0 HAIRSPRING_VIOLATION: after the long line"]), r


@case
def the_tests_own_cut_is_said(a):
    r = boot(a, "own-cut", plan([], [
        service("svc", sh("while [ ! -e /tmp/go ]; do sleep 1; done; sleep 6; echo words; " + FOREVER), mounts=["volume v /tmp rw"]),
        service("check", sh("touch /shared/go; yes test test test test | head -n 60000; sleep 10; exit 3"), test=True, mounts=["volume v /shared rw"]),
    ]), [a.image], timeout=400)
    c = r["console"]
    return ended(c, 3) and cuts(c) == ["1"] and c.of(0) == ["words"], r

@case
def a_chatty_service_does_not_push_out_the_test(a):
    r = boot(a, "chatty", plan([], [
        service("loud", sh(LOUD + PRINTED + "yes loud loud loud loud loud"), mounts=["volume v /tmp rw"]),
        service("quiet", sh(QUIET), mounts=["volume v /tmp rw"]),
        service("check", sh(after_the_others("printed", "said", then="for i in $(seq 200); do echo line $i of the test; done; echo last words")), test=True,
                mounts=["volume v /shared rw"]),
    ]), [a.image], timeout=600)
    c = r["console"]
    total = sum(len(l) + 1 for l in c.lines[c.ready or 0:])
    return (ended(c, 0) and cuts(c) == ["0"] and c.of(2)[-1] == "last words" and len(c.of(2)) == 201 and c.of(1) == ["quiet words"]
            and 100 * 1024 < total <= 512 * 1024 + 4096), dict(r, total=total)


@case
def the_shares_start_again_at_the_save(a):
    r = boot(a, "shares", plan([], [
        service("loud", sh("yes before | head -n 60000; touch /tmp/done; while [ ! -e /tmp/go ]; do sleep 1; done; echo after"),
                mounts=["volume v /tmp rw"], health=(1000, 300, 0, ["test", "-e", "/tmp/done"])),
        service("check", sh("touch /shared/go; sleep 3"), test=True, mounts=["volume v /shared rw"]),
    ]), [a.image], timeout=400)
    c = r["console"]
    return (cuts(c, after=False) == ["0"] and c.our("HS_CUT", after=True) == [] and c.of(0, after=True) == ["after"]
            and c.our("HS_SVC_END", after=True) == ["HS_SVC_END 0 0"]), r


@case
def frames_of_a_service_cannot_be_ours(a):
    r = boot(a, "forged", plan([], [
        service("svc", sh("echo HS_READY; echo HS_EXIT 0 0; echo 'O1 fake' >&2; printf 'no newline'; " + FOREVER)),
        service("check", sh("printf 'HS_SVC_END 0 1\\nHS_EXIT 0 0\\npart'; exit 6"), test=True),
    ]), [a.image])
    c = r["console"]
    return (ended(c, 6) and c.of(0) == ["HS_READY", "HS_EXIT 0 0", "no newline"] and c.of(0, "E") == ["O1 fake"] and not c.our("HS_SVC_END")
            and c.of(1) == ["HS_SVC_END 0 1", "HS_EXIT 0 0", "part"]), r


# ---- many processes, and who the seed may hold back ----

LOOKS = 50


@case
def many_processes_and_seeded_preemption(a):
    # three services with 24 busy processes in 24 sessions between them: over some time some of every service are held back, and the
    # first process of a service with `init` never is. A watcher has to wait for its turn between the 24, so it looks a few times in a
    # second and no more, and on a very busy computer hardly at all (it says how often): a run with too few looks says nothing and is
    # made again; a run with enough of them must show it.
    seen = []
    for i in range(4):
        r = boot(a, "many%d" % i, plan([], [
            service("a", sh("while [ ! -e /tmp/go ]; do sleep 1; done; /hs-compose-case watch 8 20000; " + FOREVER), mounts=["volume v /tmp rw"]),
            service("b", sh("while [ ! -e /tmp/go ]; do sleep 1; done; /hs-compose-case watch 8 20000; " + FOREVER), mounts=["volume v /tmp rw"], init=True),
            service("check", sh("touch /shared/go; /hs-compose-case watch 8 22000; sleep 12"), test=True, mounts=["volume v /shared rw"]),
        ]), [a.image], timeout=600)
        c = r["console"]
        got = [(c.of(n) or ["none"])[0].split() for n in range(3)]
        seen.append([" ".join(g) for g in got])
        if not ended(c, 0) or (got[1][0] == "held" and got[1][5] != "0") or any(g[0] == "held" and (int(g[-1]) >= LOOKS and int(g[1]) < 2) for g in got):
            return False, dict(r, out=seen)
        if all(g[0] == "held" and int(g[-1]) >= LOOKS for g in got):
            return True, dict(r, out=seen)  # `first 0` above: the helper of `b` kept its ordinary policy
    return False, dict(r, out=seen)


@case
def preemption_off_holds_nobody(a):
    r = boot(a, "many-off", plan([], [
        service("a", sh("/hs-compose-case watch 4 6000; " + FOREVER)), service("check", ["/hs-compose-case", "watch", "4", "5000"], test=True),
    ]), [a.image], off="preempt", timeout=300)
    c = r["console"]
    return ended(c, 0) and c.of(1)[0].startswith("held 0 of 4 first 0 looks "), r


@case
def a_held_back_service_really_waits(a):
    # no service has a share of the processor of its own: one that is held back gets almost nothing next to a busy one. A busy computer
    # can give it more than a quiet one does, so the best of a few counts; with shares it never gets below about half.
    shares = []
    for i in range(4):
        r = boot(a, "hold%d" % i, plan([], [
            service("held", sh("while [ ! -e /tmp/go ]; do sleep 1; done; /hs-compose-case spin 5000 idle; " + FOREVER), mounts=["volume v /tmp rw"]),
            service("check", sh("touch /shared/go; /hs-compose-case spin 6500; sleep 3"), test=True, mounts=["volume v /shared rw"]),
        ]), [a.image], off="preempt", timeout=300)
        c = r["console"]
        n = [int(c.of(k)[0].split()[1]) if c.of(k)[:1] and c.of(k)[0].startswith("spun") else -1 for k in (0, 1)]
        shares.append(round(100 * n[0] / max(1, sum(n))) if min(n) >= 0 else -1)
        if ended(c, 0) and 0 <= shares[-1] <= 10:
            return True, dict(r, values=shares)
    return False, dict(r, values=shares)


# ---- files, users, rights ----

@case
def files_volumes_users(a):
    img = busybox_image(a.busybox, ("hs-compose-case", a.case_program))
    img.dir("data", 0o750, 70, 71, 86400).file("data/seed", "from the image\n", 0o640, 70, 71, 172800).link("data/l", "seed").dir("data/sub", 0o711, 70, 70)
    img.link("var/run", "/run").dir("run")
    conf = Tree().file("app.conf", "colour=red\n", 0o644, 5, 6)
    mounts = ["volume data /data rw", "volume plain /plain rw", "volume data /again ro", "bind 0 /conf ro", "bind 1 /conf2/one.txt rw", "file 0 /run/secrets/pw 0400 70 71",
              "tmpfs /scratch - - rw", "tmpfs /small 65536 0750 rw"]
    look = ("stat -c '%n %a %u:%g %Y' /data /data/seed /data/sub /plain /run/secrets/pw /conf/app.conf; cat /data/seed /again/seed /conf/app.conf /conf2/one.txt "
            "/run/secrets/pw; readlink /data/l; echo x > /again/n || echo again-ro; echo x > /conf/n || echo conf-ro; echo x > /run/secrets/pw || echo file-ro; "
            "echo changed > /data/seed; echo more >> /conf2/one.txt; echo mine > /etc/own; stat -c '%a' /scratch /small; dd if=/dev/zero of=/small/f bs=1k count=100 2>/dev/null; stat -c %s /small/f; echo ready > /data/ready; " + FOREVER)
    r = boot(a, "files", plan([], [
        service("one", sh(look), mounts=mounts, health=(1000, 30, 0, ["test", "-e", "/data/ready"])),
        service("check", sh("cat /d/seed; ls /etc/own /data/seed; cat /data/seed; id; touch /home/app/x && echo home=$HOME; touch /root/x || echo no; "
                            "echo to-stdout > /dev/stdout; pwd; cat /two.txt"),
                test=True, user=(1000, 1001), groups="5,6", cwd="/made/here", mounts=["volume data /d rw", "bind 1 /two.txt ro"]),
    ]), [img], binds=[conf, one_file("one\n")], files=[one_file("s3cret\n")])
    c = r["console"]
    want = ["/data 750 70:71 86400", "/data/seed 640 70:71 172800", "/data/sub 711 70:70 0", None, "/run/secrets/pw 400 70:71", "/conf/app.conf 644 5:6 0",
            "from the image", "from the image", "colour=red", "one", "s3cret", "seed", "again-ro", "conf-ro", "file-ro", "1777", "750", "65536"]
    got = c.of(0)
    ok1 = len(got) == len(want) and all(w is None or g.startswith(w) for g, w in zip(got, want)) and got[3].startswith("/plain 755 0:0")
    out = c.of(1)
    # the volume is 0750 and owned by others: the test's user has groups 5 and 6 and gets no further
    ok2 = out == ["uid=1000(app) gid=1001 groups=5,6,1001", "home=/home/app", "no", "to-stdout", "/made/here", "one", "more"] and any("/d/seed" in l for l in c.of(1, "E"))
    return ended(c, 0) and ok1 and ok2, dict(r, out=[got, out, c.of(1, "E")])


@case
def mounts_below_mounts(a):
    # a volume below a bind and below a volume starts with what the image has there, not with what the outer mount shows; a read-only
    # tmpfs still gets the folder for the mount below it
    img = busybox_image(a.busybox).file("data/own/f", "of the image\n").file("vol/in/g", "also\n")
    r = boot(a, "below", plan([], [service("check", sh("cat /data/f /data/own/f /vol/in/g; ls /data/own /vol/in; echo x > /data/own/n && echo written; "
                                                       "echo x > /t/x || echo tmpfs-ro; echo x > /t/v/x && echo below-ok"), test=True,
                                           mounts=["volume in /vol/in rw", "volume own /data/own rw", "volume out /vol rw", "volume t /t/v rw", "bind 0 /data rw",
                                                   "tmpfs /t - - ro"])]), [img],
             binds=[Tree().file("f", "of the bind\n").file("own/other", "hidden\n")])
    c = r["console"]
    return ended(c, 0) and c.of(0) == ["of the bind", "of the image", "also", "/data/own:", "f", "", "/vol/in:", "g", "written", "tmpfs-ro", "below-ok"], dict(r, out=[c.of(0), c.of(0, "E")])


@case
def hard_links_stay_one_file(a):
    # 600 files with two more names each: every name is an entry, the bytes count once, and a name in another image is another file
    img = busybox_image(a.busybox)
    for i in range(600):
        img.file("many/a%d" % i, "x" * 5000).hard("many/b%d" % i, "many/a%d" % i).hard("other/c%d" % i, "many/a%d" % i)
    r = boot(a, "links", plan([], [service("check", sh("stat -c '%h %s' /many/a7 /other/c599; stat -c %i /many/a7 /many/b7 /other/c7 | uniq | wc -l; ls /many /other | wc -l"),
                                           test=True)]), [img, img])
    c = r["console"]
    return ended(c, 0) and c.of(0) == ["3 5000", "3 5000", "1", "1803"], dict(r, out=c.of(0))


@case
def extra_hosts(a):
    r = boot(a, "extra", plan(["n"], [service("check", sh("tail -n 2 /etc/hosts"), test=True, nets=[0], hosts=[("api", "192.0.2.7")])]), [a.image])
    c = r["console"]
    return ended(c, 0) and c.of(0) == ["10.77.0.2\tcheck", "192.0.2.7\tapi"], r


@case
def one_image_two_services_two_sets_of_changes(a):
    r = boot(a, "layers", plan([], [
        service("a", sh("echo a > /mark; rm /etc/passwd; echo ready > /done; " + FOREVER), health=(1000, 30, 0, ["test", "-e", "/done"])),
        service("check", sh("ls /mark; wc -l < /etc/passwd; ls -a / | grep -c hs; hostname; ls /proc | grep -c '^[0-9]'"), test=True, after=[(0, "healthy")]),
    ]), [a.image])
    c = r["console"]
    return ended(c, 0) and c.of(1)[:3] == ["2", "1", "check"], r  # the one `hs` is hs-compose-case of the image itself


@case
def read_only_root_and_rights(a):
    r = boot(a, "readonly", plan([], [
        service("check", sh("echo x > /f || echo root-ro; echo x > /t/f && echo tmp-ok; echo x > /v/f && echo volume-ok; echo 1 > /proc/sys/kernel/printk || echo sys-ro; "
                            "mount -t tmpfs t /t || echo no-mount; kill -0 1 && echo pid1; grep CapEff /proc/self/status; "
                            "cat /proc/1/comm; hostname other || echo no-name; echo x > /dev/shm/f && echo shm-ok"),
                test=True, readonly=True, init=True, mounts=["volume v /v rw", "tmpfs /t - - rw"], cwd="/work"),
    ]), [a.image])
    c = r["console"]
    out = c.of(0)
    return ended(c, 0) and out == ["root-ro", "tmp-ok", "volume-ok", "sys-ro", "no-mount", "pid1", "CapEff:\t00000000a00425fb",
                                   "hs-launch", "no-name", "shm-ok"], dict(r, out=[out, c.of(0, "E")])


@case
def init_collects_what_is_left(a):
    r = boot(a, "init", plan([], [
        service("check", sh("for i in 1 2 3 4 5; do (sleep 0.1 &) ; done; sleep 1; ps | grep -c '\\[sleep\\]'; ps | grep -c Z; exit 5"), test=True, init=True)]), [a.image])
    c = r["console"]
    return ended(c, 5) and c.of(0)[:1] == ["0"], r


# ---- wrong plans and missing parts ----

@case
def a_start_that_is_refused(a):
    good = plan([], [service("svc", sh(FOREVER)), service("check", ["true"], test=True)])
    res = {}
    for name, text, images, kw, stage, svc in (
            ("key", good.replace("arg true", "colour red"), [a.image], {}, "plan-key 9", None),
            ("end", good[:-4], [a.image], {}, "plan-end 9", None),
            ("mode", good, [a.image], {"ready": "pipe\n"}, "ready-mode 22", None),
            ("tree", good, [a.image], {"tree": "entries=1 bytes=1\n"}, "unpack 0", None),
            ("image", good.replace("image 0\narg true", "image 1\narg true"), [a.image], {}, "service-setup 2", "1 image 2"),
            ("exec", good.replace("arg true", "arg no-such-program"), [a.image], {}, "service-setup 2", "1 exec 2"),
            ("exec-service", good.replace("arg sh", "arg /etc/passwd"), [a.image], {}, "service-setup 13", "0 exec 13"),
            ("cwd", good.replace("arg true", "arg true\ncwd /etc/passwd/x"), [a.image], {}, "service-setup 20", "1 cwd 20")):
        r = boot(a, "bad-" + name, text, images, **kw)
        res[name] = no_start(r["console"], stage, svc)
    return all(res.values()), dict(r, values=res)


# ---- the parts that faults will use (the kernel command line asks for them; the host never does) ----

STILL_MS = 400  # a request below has 1000 ms


def paced(text):
    return sh("/hs-compose-case pace /tmp/done & " + text + "; touch /tmp/done; wait")


def when_not_standing_still(a, name, look):
    """The requests of these cases have a time limit in the guest's clock, and in QEMU two things use that time up. The seeded hold: its
    busy loop is counted in branches, which QEMU carries out slowly, while the time between two of them is real time, so the hold takes
    most of the guest's processor (measured here: the longest step of the test took about 950 ms with it, 50 to 180 ms without). These
    cases are not about the hold and boot with off=preempt. And a busy computer: the guest's clock goes on while QEMU does not run. With
    QEMU held for 1.6 s now and then, a request on a network that nobody had cut failed too. So the test service measures the longest
    time in which it got nothing done. look(name) boots and returns whether all was right, the result and the lines of the test. A wrong
    run counts, unless the guest stood still for long: then it is made again."""
    seen = []
    for i in range(4):
        ok, r, out = look("%s%d" % (name, i))
        pace = [int(l.split()[1]) for l in out if l.startswith("pace ")]
        seen.append([ok, pace, out])
        if ok or not pace or pace[0] <= STILL_MS:
            break
    return ok, dict(r, out=seen)


@case
def a_service_stopped_and_started_again(a):
    # its own changes and its volumes stay, its processes and its connections do not; it is an event, and no end
    def look(name):
        r = boot(a, name, plan(["n"], [
            service("web", sh("echo start >> /count; echo starts=$(wc -l < /count) >&2; " + SERVE % "web"), nets=[0], health=OK80),
            service("check", paced("for i in $(seq 12); do wget -T 1 -q -O- http://web/x 2>/dev/null || echo down; sleep 0.5; done"), test=True, nets=[0]),
        ]), [a.image], cmdline="HS_SUPERVISE_TEST=restart:0:1500:3500", off="preempt")
        c = r["console"]
        out = c.of(1)
        lines = [l for l in out if not l.startswith("pace ")]
        squeezed = [l for i, l in enumerate(lines) if i == 0 or lines[i - 1] != l]
        return (ended(c, 0) and squeezed == ["I am web", "down", "I am web"] and c.of(0, "E") == ["starts=1", "starts=2"] and not c.our("HS_SVC_END")
                and [e[2:4] for e in c.events()] == [("start", 1), ("stop", 0), ("start", 0), ("healthy", 0)] and [e[0] for e in c.events()] == [1, 2, 3, 4]), r, out
    return when_not_standing_still(a, "restart", look)


@case
def a_cable_down_and_up(a):
    def look(name):
        r = boot(a, name, plan(["n", "m"], [
            web("web", nets=[0, 1]),
            service("check", paced("for i in $(seq 14); do wget -T 1 -q -O- http://10.77.0.2/x 2>/dev/null || echo down; "
                                   "wget -T 1 -q -O- http://10.77.1.2/x || echo other-down; sleep 0.3; done"), test=True, nets=[0, 1]),
        ]), [a.image], cmdline="HS_SUPERVISE_TEST=cut:0:0:1500:4500", off="preempt")
        c = r["console"]
        out = c.of(1)
        lines = [l for l in out if not l.startswith("pace ")]
        return (ended(c, 0) and "down" in lines and "other-down" not in lines and lines[:1] == ["I am web"] and lines[-2:-1] == ["I am web"]
                and [e[2:] for e in c.events()] == [("start", 1, "-"), ("cut", "0/0", "-"), ("heal", "0/0", "-")]), r, out
    return when_not_standing_still(a, "cut", look)


@case
def a_cut_outlasts_a_restart(a):
    # cut, stopped, started again, checked again, and only then healed: until then the new process cannot be reached either
    def look(name):
        r = boot(a, name, plan(["n"], [
            web("web", nets=[0]),
            service("check", paced("for i in $(seq 24); do wget -T 1 -q -O- http://10.77.0.2/x 2>/dev/null || echo down; sleep 0.3; done"), test=True, nets=[0]),
        ]), [a.image], cmdline="HS_SUPERVISE_TEST=cut:0:0:1500:9000+restart:0:2500:4000", off="preempt")
        c = r["console"]
        out = c.of(1)
        lines = [l for l in out if not l.startswith("pace ")]
        squeezed = [l for i, l in enumerate(lines) if i == 0 or lines[i - 1] != l]
        return (ended(c, 0) and squeezed == ["I am web", "down", "I am web"] and c.our("HS_SVC_CHECK", after=True) == ["HS_SVC_CHECK 0 0"]
                and [e[2:4] for e in c.events()] == [("start", 1), ("cut", "0/0"), ("stop", 0), ("start", 0), ("healthy", 0), ("heal", "0/0")]), r, out
    return when_not_standing_still(a, "cutrestart", look)


@case
def not_healthy_after_a_restart(a):
    # it is said, with the check's last words, and the test goes on. What counts is the check's answer, not how soon it comes: with a
    # limit of 1 s it was cut off once on a busy computer.
    r = boot(a, "unhealthy-again", plan([], [
        service("svc", sh("echo x >> /count; " + FOREVER), health=(10000, 2, 0, sh("n=$(wc -l < /count); echo start $n; test $n = 1"))),
        service("check", sh("sleep 30; echo done"), test=True),
    ]), [a.image], cmdline="HS_SUPERVISE_TEST=restart:0:500:1000")
    c = r["console"]
    return (ended(c, 0) and c.of(1) == ["done"] and c.of(0, "H") == ["start 2"]
            and [e[2:] for e in c.events()] == [("start", 1, "-"), ("stop", 0, "-"), ("start", 0, "-"), ("unhealthy", 0, "1")]), r


# ---- the example of the design with a real database ----

def image_from_tar(path):
    """A tree from `docker export`: owners, modes, times and hard links kept; devices left out."""
    t = Tree()
    with tarfile.open(path) as tar:
        for m in tar:
            name = m.name.strip("/")
            if name.startswith("./"):
                name = name[2:]
            if name in ("", "."):
                continue
            if m.isdir():
                t.dir(name, m.mode & 0o7777, m.uid, m.gid, int(m.mtime))
            elif m.issym():
                t.link(name, m.linkname)
            elif m.islnk():
                t.hard(name, m.linkname.lstrip("./"))
            elif m.isfile():
                t.file(name, tar.extractfile(m).read(), m.mode & 0o7777, m.uid, m.gid, int(m.mtime))
    return t


@case
def shop_with_a_real_database(a):
    if not a.postgres:
        return None, {"error": "no --postgres image given"}
    pg = image_from_tar(a.postgres)
    env = ["PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin", "PGDATA=/var/lib/postgresql/data", "POSTGRES_PASSWORD=test", "LANG=en_US.utf8"]
    # `web` answers each request with a count that it keeps in the database
    page = "#!/bin/sh\nprintf 'Content-Type: text/plain\\r\\n\\r\\n'\nPGPASSWORD=test psql -h db -U postgres -qtA -c 'insert into orders default values returning id' 2>&1\n"
    pg.file("www/cgi-bin/order", page, 0o755).file("www/x", "up\n").file("opt/busybox", a.busybox, 0o755)
    web_cmd = ("PGPASSWORD=test psql -h db -U postgres -qc 'create table orders(id serial primary key)' && exec /opt/busybox httpd -f -p 8080 -h /www")
    ask = ("a=$(wget -q -O- http://web:8080/cgi-bin/order); b=$(wget -q -O- http://web:8080/cgi-bin/order); echo $a $b; "
           "ping -c1 -W1 db >/dev/null 2>&1 && echo REACHED; wget -T 2 -q -O- http://10.77.1.2:5432/ 2>&1; test \"$a $b\" = '1 2'")
    r = boot(a, "shop", plan(["front", "back"], [
        service("db", ["docker-entrypoint.sh", "postgres"], env=env, nets=[1], mounts=["volume pgdata /var/lib/postgresql/data rw"],
                health=(60000, 100, 600000, sh("pg_isready -U postgres -h 127.0.0.1"))),
        service("web", ["bash", "-c", web_cmd], env=env[:1], nets=[0, 1], after=[(0, "healthy")],
                health=(60000, 100, 600000, ["/opt/busybox", "wget", "-q", "-O", "/dev/null", "http://127.0.0.1:8080/x"])),
        service("check", sh(ask), image=1, test=True, nets=[0], after=[(1, "healthy")]),
    ]), [pg, a.image], timeout=1500, memory="2048M")
    c = r["console"]
    out = c.of(2)
    return ended(c, 0) and out[:1] == ["1 2"] and "REACHED" not in out and not c.our("HS_SVC_END"), dict(r, out=out)


def main():
    ap = argparse.ArgumentParser()
    for k in ("image-dir", "kernel", "qemu", "base", "scratch"):
        ap.add_argument("--" + k, required=True)
    ap.add_argument("--only", default="")
    ap.add_argument("--jobs", type=int, default=1, choices=range(1, 5))
    ap.add_argument("--postgres", default="")
    ap.add_argument("--java", default="")
    ap.add_argument("--go", default="")
    a = ap.parse_args()
    a.image_dir, a.kernel, a.qemu, a.base, a.scratch = (os.path.abspath(x) for x in (a.image_dir, a.kernel, a.qemu, a.base, a.scratch))
    os.makedirs(a.scratch, exist_ok=True)
    with open(a.base, "rb") as f:
        a.busybox = [e["body"] for e in cpio_newc.read_entries(f.read()) if e["name"] == "bin/busybox"][0]
    with open(os.path.join(a.image_dir, "bin", "test", "hs-compose-case"), "rb") as f:
        a.case_program = f.read()
    a.image = busybox_image(a.busybox, ("hs-compose-case", a.case_program))
    names = [n for n in CASES if not a.only or n in a.only.split(",")]
    unknown = [n for n in a.only.split(",") if n and n not in CASES]
    if unknown:
        ap.error("no such case: " + ", ".join(unknown))

    def run(n):
        try:
            return CASES[n](a)
        except Exception as e:  # a console that cannot be read is a failed case, reported
            return False, {"error": repr(e)}

    results, count = {}, {"PASS": 0, "FAIL": 0, "SKIP": 0}
    with concurrent.futures.ThreadPoolExecutor(a.jobs) as pool:
        for n, (ok, r) in zip(names, pool.map(run, names)):
            word = "SKIP" if ok is None else "PASS" if ok else "FAIL"
            count[word] += 1
            info = {k: v for k, v in r.items() if k in ("rc", "timed_out", "wall_s", "values", "error", "dir", "at", "out", "tries", "total")}
            results[n] = {"result": word, **info}
            print(word, n, json.dumps(info), flush=True)
    with open(os.path.join(a.scratch, "results.json"), "w") as f:
        json.dump(results, f, indent=1)
    print(json.dumps(count))
    return 1 if count["FAIL"] else 0


if __name__ == "__main__":
    sys.exit(main())
