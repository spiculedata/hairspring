#!/usr/bin/env python3
"""A small deterministic newc ("070701") cpio writer and checker for the guest's initial RAM disk archives.

  cpio_newc.py write ROOT OUT [--policy canonical]   build an archive from a directory tree
  cpio_newc.py verify ARCHIVE ROOT                   every entry of ARCHIVE matches ROOT, and the names are equal
  cpio_newc.py list ARCHIVE                          one line for each entry

The one policy, `canonical`: names sorted bytewise with "." first and no "./" prefix, mtime 0, uid 0, gid 0, inodes
numbered from 1 in output order, link count 1 for files and links and 2 for directories, device numbers 0, permission
bits from the tree, only directories, regular files and symbolic links, and the archive padded to a multiple of 512 bytes.
The same tree always gives the same bytes. Standard library only. Exit codes: 0 good, 1 a verify mismatch, 2 bad use or
an input it will not archive."""
import sys

sys.dont_write_bytecode = True
import argparse
import hashlib
import os
import stat

MAGIC = b"070701"
TRAILER = "TRAILER!!!"
FIELDS = ("ino", "mode", "uid", "gid", "nlink", "mtime", "filesize", "devmajor", "devminor", "rdevmajor", "rdevminor",
          "namesize", "check")
HEADER_BYTES = 110
BLOCK = 512


def pad4(n):
    return (4 - n % 4) % 4


def header(ino, mode, nlink, size, name):
    fields = [ino, mode, 0, 0, nlink, 0, size, 0, 0, 0, 0, len(name) + 1, 0]
    out = MAGIC + b"".join(b"%08X" % v for v in fields) + name + b"\0"
    return out + b"\0" * pad4(len(out))


def names_of(root):
    """Names as `find .` prints them, sorted bytewise."""
    names = ["."]
    for dirpath, dirnames, filenames in os.walk(root, followlinks=False):
        rel = os.path.relpath(dirpath, root)
        for n in dirnames + filenames:
            names.append(n if rel == "." else os.path.join(rel, n))
    return sorted(names, key=lambda s: s.encode("utf-8", "surrogateescape"))


def body_of(path, st):
    if stat.S_ISDIR(st.st_mode):
        return b"", 2
    if stat.S_ISREG(st.st_mode):
        with open(path, "rb") as f:
            return f.read(), 1
    if stat.S_ISLNK(st.st_mode):
        return os.readlink(path).encode("utf-8", "surrogateescape"), 1
    raise ValueError("unsupported file type: " + path)


def build(root):
    out = bytearray()
    for ino, name in enumerate(names_of(root), start=1):
        path = root if name == "." else os.path.join(root, name)
        st = os.lstat(path)
        body, nlink = body_of(path, st)
        mode = stat.S_IFMT(st.st_mode) | stat.S_IMODE(st.st_mode)
        out += header(ino, mode, nlink, len(body), name.encode("utf-8", "surrogateescape"))
        out += body + b"\0" * pad4(len(body))
    out += header(0, 0, 1, 0, TRAILER.encode())
    out += b"\0" * ((BLOCK - len(out) % BLOCK) % BLOCK)
    return bytes(out)


def read_entries(data):
    off, entries = 0, []
    while True:
        if data[off:off + 6] != MAGIC:
            raise ValueError("bad magic at offset %d" % off)
        h = dict(zip(FIELDS, (int(data[off + 6 + 8 * i:off + 14 + 8 * i], 16) for i in range(13))))
        off += HEADER_BYTES
        name = data[off:off + h["namesize"] - 1].decode("utf-8", "surrogateescape")
        off += h["namesize"] + pad4(HEADER_BYTES + h["namesize"])
        h["name"], h["body"] = name, data[off:off + h["filesize"]]
        off += h["filesize"] + pad4(h["filesize"])
        entries.append(h)
        if name == TRAILER:
            return entries


def verify(archive, root):
    with open(archive, "rb") as f:
        entries = read_entries(f.read())
    problems, seen = [], set()
    for e in entries:
        if e["name"] == TRAILER:
            continue
        seen.add(e["name"])
        path = root if e["name"] == "." else os.path.join(root, e["name"])
        if not os.path.lexists(path):
            problems.append("missing in tree: " + e["name"])
            continue
        st = os.lstat(path)
        if stat.S_IFMT(e["mode"]) != stat.S_IFMT(st.st_mode):
            problems.append("type differs: " + e["name"])
        elif stat.S_ISREG(st.st_mode) and body_of(path, st)[0] != e["body"]:
            problems.append("content differs: " + e["name"])
        elif stat.S_ISLNK(st.st_mode) and body_of(path, st)[0] != e["body"]:
            problems.append("link differs: " + e["name"])
        elif not stat.S_ISLNK(st.st_mode) and stat.S_IMODE(e["mode"]) != stat.S_IMODE(st.st_mode):
            problems.append("permissions differ: " + e["name"])
    problems += ["missing in archive: " + n for n in names_of(root) if n not in seen]
    for p in problems:
        print(p)
    print("VERIFY %s entries=%d problems=%d" % ("OK" if not problems else "FAIL", len(seen), len(problems)))
    return 0 if not problems else 1


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    sub = ap.add_subparsers(dest="mode", required=True)
    w = sub.add_parser("write")
    w.add_argument("root")
    w.add_argument("out")
    w.add_argument("--policy", choices=["canonical"], default="canonical")
    v = sub.add_parser("verify")
    v.add_argument("archive")
    v.add_argument("root")
    li = sub.add_parser("list")
    li.add_argument("archive")
    a = ap.parse_args(argv)
    try:
        if a.mode == "write":
            blob = build(a.root)
            with open(a.out, "wb") as f:
                f.write(blob)
            print("WROTE %s bytes=%d sha256=%s" % (a.out, len(blob), hashlib.sha256(blob).hexdigest()))
            return 0
        if a.mode == "verify":
            return verify(a.archive, a.root)
        with open(a.archive, "rb") as f:
            for e in read_entries(f.read()):
                print(e["ino"], "%o" % e["mode"], e["nlink"], e["filesize"], e["name"])
        return 0
    except (ValueError, OSError) as e:
        print("ERROR %s" % e, file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
