# The dhyve patch

Experimental, not covered by the support matrix, no results published.

This folder holds one patch file, `dhyve-port.patch` (SHA-256 `2da5de36ad1b59009d8de4fbc5e5a27308276fd8dd5294c4171ce635ab81ab0a`),
that takes the FreeBSD 15.2-RELEASE source to our port of dhyve, a fork of FreeBSD's bhyve for deterministic execution by Peter
Graugaard and Nicholas Kristiansen (<https://github.com/pgraug/dhyve-src>). **It is our port of their work, not theirs**: they have
not reviewed it, and it must not be called dhyve. The patch adds 29 files and modifies 50. Most of it is their code, with their
notices (BSD-2-Clause, "Copyright (c) 2026 dhyve contributors") kept unchanged. `../THIRD-PARTY.md` lists every file, where it
came from and its licence, names the files that are not plainly BSD-2-Clause, and reproduces their licence text.

The earlier patches, which were for FreeBSD 15.0, were removed: they no longer apply. This patch is for 15.2-RELEASE only.
`../dhyve.pin` names it by hash, and `../dhyve-make-tree.sh` refuses any other file.

## Base

The base is the FreeBSD 15.2-RELEASE source archive `src.txz`, unpacked, SHA-256
`721bdb69c0a33db4269120b7870b30a229bbc7d2831faf7fc222eca60984ad1d` (the `src.txz` line of the release `MANIFEST`).
`dhyve-make-tree.sh` applies the patch with `patch -p1 -F 0` from the top of `usr/src`. It does not merge: it checks the hash of
every file before and after.

## Making the patch (maintainers)

`../dhyve-make-patch.sh` makes the patch and `dhyve.pin` from a git repository holding the release source and our port. The
result does not depend on the machine: files in path order, no dates, no git object names. It refuses a deletion, a mode change,
an executable, a binary file and an unusual path.

## Licence

BSD-2-Clause. Our changes are Copyright (c) 2026 Spicule Inc.: see `LICENSE-BSD-2-Clause.txt`. The files the patch adds and
changes keep their own notices; see `../THIRD-PARTY.md`.
