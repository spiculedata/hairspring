# Experiments

Early measurements and research programs behind [docs/determinism.md](../docs/determinism.md). This is not the product, and
nothing here is a support claim; the supported languages are in [docs/support-matrix.md](../docs/support-matrix.md). Some
scripts carry the paths of the machine they were run on. Each folder says what it is:

- [`sqlite-wal/`](sqlite-wal/README.md): an attempt to reproduce a known SQLite bug under Hermit. Read its status first.
- [`ds-fixtures/`](ds-fixtures/README.md): small distributed-systems fixture programs. Nothing there has been run under Hermit.
- `hermit-suite/`, `src/` and the `*.sh` and `racy.c` files at this level: the first determinism experiments, in the order they
  were done. They have no README of their own.
