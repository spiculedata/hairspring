"""What the QEMU tests of the Compose supervisor are written with: image trees and plans made by hand, one archive, one boot, and the
console taken apart by service. The archive is written here because it needs owners and times, which tools/cpio_newc.py leaves out."""
import os
import re
import stat
import sys

sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import hsframe  # noqa: E402
import qemu_boot  # noqa: E402

PAGE = 4096
_SAFE = frozenset(b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789._/:=,@+-")
READY_JOB = qemu_boot.READY_JOB


def word(text):
    """A word of the plan: percent-encoded."""
    data = text if isinstance(text, bytes) else str(text).encode()
    return "".join(chr(b) if b in _SAFE else "%%%02x" % b for b in data)


class Tree:
    """An image, a bind mount or a secret: path -> (mode with type, uid, gid, time, bytes)."""

    def __init__(self):
        self.entries = {"": (stat.S_IFDIR | 0o755, 0, 0, 0, b"")}

    def _parents(self, path):
        d = os.path.dirname(path)
        if d and d not in self.entries:
            self.dir(d)

    def dir(self, path, mode=0o755, uid=0, gid=0, mtime=0):
        if path:
            self._parents(path)
        self.entries[path] = (stat.S_IFDIR | mode, uid, gid, mtime, b"")
        return self

    def file(self, path, data, mode=0o644, uid=0, gid=0, mtime=0):
        self._parents(path)
        self.entries[path] = (stat.S_IFREG | mode, uid, gid, mtime, data if isinstance(data, bytes) else data.encode())
        return self

    def hard(self, path, other):
        """Another name of the file `other`."""
        self._parents(path)
        self.entries[path] = other
        return self

    def device(self, path, major, minor):
        """A character device: an image or a mounted folder may hold one, and it must not work."""
        self._parents(path)
        self.entries[path] = (stat.S_IFCHR | 0o666, 0, 0, 0, (major, minor))
        return self

    def link(self, path, target):
        self._parents(path)
        self.entries[path] = (stat.S_IFLNK | 0o777, 0, 0, 0, target.encode())
        return self


def one_file(data):
    t = Tree()
    t.entries = {"": (stat.S_IFREG | 0o644, 0, 0, 0, data if isinstance(data, bytes) else data.encode())}
    return t


def busybox_image(busybox, *extra):
    """A small image: busybox with its usual links, two users, a folder to serve."""
    t = Tree()
    t.file("bin/busybox", busybox, 0o755)
    for name in ("sh", "cat", "echo", "ls", "sleep", "wget", "httpd", "nc", "ip", "id", "stat", "touch", "mkdir", "mount", "kill", "true",
                 "false", "hostname", "grep", "head", "tail", "seq", "ps", "env", "wc", "ping", "date", "dd", "yes", "awk", "chmod", "rm",
                 "readlink", "pwd", "sort", "uniq", "cut", "test", "setsid", "tr", "sed", "timeout"):
        t.link("bin/" + name, "busybox")
    t.file("etc/passwd", "root:x:0:0:root:/root:/bin/sh\napp:x:1000:1000:app:/home/app:/bin/sh\n")
    t.dir("root", 0o700).dir("home/app", 0o755, 1000, 1000).dir("tmp", 0o1777)
    for name, data in extra:
        t.file(name, data, 0o755)
    return t


def newc(entries):
    out = bytearray()

    def one(ino, mode, uid, gid, nlink, mtime, body, name):
        major, minor = body if isinstance(body, tuple) else (0, 0)
        body = b"" if isinstance(body, tuple) else body
        head = b"070701" + b"".join(b"%08X" % v for v in (ino, mode, uid, gid, nlink, mtime, len(body), 0, 0, major, minor, len(name) + 1, 0)) + name + b"\0"
        out.extend(head + b"\0" * (-len(head) % 4) + body + b"\0" * (-len(body) % 4))

    names, inos = {}, {}  # a hard link is (the first name's place in the archive); its bytes go with that name
    for _, e in entries:
        if isinstance(e, str):
            names[e] = names.get(e, 1) + 1
    facts = dict(entries)
    for ino, (name, e) in enumerate(entries, start=1):
        first = e if isinstance(e, str) else name
        mode, uid, gid, mtime, body = facts[first]
        inos.setdefault(first, ino)
        one(inos[first], mode, uid, gid, 2 if stat.S_ISDIR(mode) else names.get(first, 1), mtime, b"" if isinstance(e, str) else body, name.encode())
    one(0, 0, 0, 0, 1, 0, b"", b"TRAILER!!!")
    out.extend(b"\0" * (-len(out) % 512))
    return bytes(out)


def archive(plan, images, binds=(), files=(), ready="compose\n", tree=None, branch=None, faults=None):
    """The archive of one target: hs/plan.txt, hs/ready, hs/tree, hs/branch and hs/faults when they are given, and hs/root/{images,binds,files}/<k>."""
    d = (stat.S_IFDIR | 0o755, 0, 0, 0, b"")
    f = lambda text: (stat.S_IFREG | 0o600, 0, 0, 0, text if isinstance(text, bytes) else text.encode())
    below = []
    for kind, trees in (("images", images), ("binds", binds), ("files", files)):
        if not trees:
            continue
        below.append(("hs/root/" + kind, d))
        for k, t in enumerate(trees):
            for path in sorted(t.entries, key=lambda p: p.split("/") if p else []):
                e = t.entries[path]
                here = "hs/root/%s/%d" % (kind, k)
                below.append((here + ("/" + path if path else ""), here + "/" + e if isinstance(e, str) else e))
    # every name is an entry; the bytes of a file with several names count once
    nbytes = sum(-(-len(e[4]) // PAGE) * PAGE if stat.S_ISREG(e[0]) else PAGE if stat.S_ISLNK(e[0]) else 0 for _, e in below if not isinstance(e, str))
    counted = tree if tree is not None else "entries=%d bytes=%d\n" % (len(below), nbytes)
    extra = [("hs/" + name, f(text)) for name, text in (("branch", branch), ("faults", faults)) if text is not None]
    return newc([("hs", d), ("hs/plan.txt", f(plan)), ("hs/ready", f(ready))] + extra + [("hs/tree", f(counted)), ("hs/root", d)] + below)


def service(name, args, image=0, test=False, env=(), cwd=None, user=None, groups=None, hostname=None, nets=(), hosts=(), mounts=(), readonly=False,
            init=False, memory=None, health=None, after=()):
    """One service's lines, without its number. nets: (network, "alias,alias") or a number; mounts: plan lines; health: (timeout_ms,
    retries, start_ms, [args]); after: (service, how)."""
    out = ["image %d" % image] + ["arg " + word(a) for a in args] + ["env " + word(e) for e in env]
    out += ["cwd " + word(cwd)] if cwd else []
    out += ["user %d %d" % user] if user else []
    out += ["groups " + groups] if groups else []
    out += ["hostname " + hostname] if hostname else []
    out += ["net %d" % n if isinstance(n, int) else "net %d %s" % n for n in nets]
    out += ["host %s %s" % h for h in hosts]
    out += list(mounts) + (["readonly"] if readonly else []) + (["init"] if init else [])
    out += ["memory %d" % memory] if memory else []
    if health:
        out += ["health %d %d %d" % health[:3]] + ["harg " + word(a) for a in health[3]]
    out += ["after %d %s" % a for a in after]
    return (name, "test" if test else "service", out)


def plan(networks, services):
    lines = ["hs-plan 1"] + ["network %d %s" % (i, word(n)) for i, n in enumerate(networks)]
    for i, (name, role, own) in enumerate(services):
        lines += ["service %d %s %s" % (i, name, role)] + own
    return "\n".join(lines + ["end"]) + "\n"


_FRAME = re.compile(r"([OEH])(\d+)(\+?)(?: (.*))?", re.S)


class Console:
    """The console of one boot. lines: everything; ours: the unframed HS_ lines; out/err/said[n]: the decoded lines of service n, split
    into before and after HS_READY as (before, after)."""

    def __init__(self, text):
        self.lines = text.split("\n")
        self.ready = self.lines.index("HS_READY") if "HS_READY" in self.lines else None
        self.ours, self.frames, held = [], [], {}
        for i, line in enumerate(self.lines):
            m = _FRAME.fullmatch(line)
            if m is None:
                if line.startswith("HS_"):
                    self.ours.append((i, line))
                continue
            key = (m.group(1), int(m.group(2)))
            held[key] = held.get(key, b"") + hsframe.decode_text(m.group(4) or "")
            if not m.group(3):
                self.frames.append((i, key[0], key[1], held.pop(key)))
        self.dangling = sorted(held)

    def of(self, n, tag="O", after=None):
        """The lines of service n. after: None all, True those after the save, False those before."""
        return [t.decode("latin-1") for i, g, k, t in self.frames
                if g == tag and k == n and (after is None or (self.ready is not None and i > self.ready) == after)]

    def our(self, prefix="HS_", after=None):
        return [l for i, l in self.ours if l.startswith(prefix) and (after is None or (self.ready is not None and i > self.ready) == after)]

    def at(self, line):
        return self.lines.index(line) if line in self.lines else -1

    def events(self):
        """(seq, time, kind, service, detail) of every event. The service is its number, or a word: `<n>/<network>`, or `-`."""
        return [(int(s), int(t), k, int(n) if n.isdigit() else n, d) for _, s, t, k, n, d in (l.split(" ", 5) for l in self.our("HS_EVENT "))]


def boot(a, name, plan_text, images, seed=42, off=None, timeout=240, cmdline="", memory="512M", fields=None, icount=None, date="2026-01-01T00:00:00", **kw):
    d = os.path.join(a.scratch, "img-" + name)
    os.makedirs(d, exist_ok=True)
    initrd = os.path.join(d, "initrd.cpio")
    with open(initrd, "wb") as out:
        with open(os.path.join(a.image_dir, "initrd-compose.cpio"), "rb") as f:
            out.write(f.read())
        out.write(archive(plan_text, images, **kw))
    r = qemu_boot.run_qemu(a.qemu, a.kernel, a.scratch, name, initrd, seed=seed, off=off, timeout=timeout, extra_cmdline=cmdline, memory=memory,
                           fields=fields, icount=icount, date=date)
    os.unlink(initrd)  # large, and made again from the same inputs
    r["console"] = Console(r["text"])
    return r
