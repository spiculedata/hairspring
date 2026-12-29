# Supply chain notes

For anyone who deploys Hairspring under a dependency policy: what the project depends on, what CI checks, and what is
pinned.

- `hairspring-core` has **no dependencies** on purpose: it is the part you must be able to trust and read in an hour.
- Rust dependencies are mainstream crates (`serde`, `toml`, `rusqlite` with bundled SQLite, `sha2`, `clap`, `axum`,
  `tokio`, `ureq`, `rust-embed`, `wasmtime`, optional `postgres`/`r2d2`). `Cargo.lock` is committed.
- The web UI depends on React, Vite, TypeScript and Vitest only; `package-lock.json` is committed.
- CI runs `cargo audit` and `npm audit --omit=dev`.
- No commercial dependency scan was run. Choices were made on maturity and `cargo audit`/`npm audit` results. If your policy
  requires a software composition analysis scan, run one on `Cargo.lock` and `web/package-lock.json` before deploying.
- The Hermit backend runs a third-party tool; see [SECURITY.md](../SECURITY.md) and [determinism.md](determinism.md).
- The installers ([quickstart](quickstart.md)) pin what they can: `scripts/install-hermit.sh` builds the
  [maintained fork](https://github.com/spiculedata/hermit) at one commit, verifies the replay patch by sha256 before
  cloning, and builds with `cargo build --release --locked` on a dated nightly toolchain. A rebuilt Hermit is not
  expected to have the same sha256 as ours, so the script prints and records the hash of what it built rather than
  comparing it with a published one. `scripts/install.sh --version <tag>` checks a downloaded binary against the
  release's `SHA256SUMS`, which comes from the same place as the binary: it catches a corrupt download, not a
  compromised release. Pass `--sha256` with a hash you obtained another way to pin it. The release workflow builds with
  `--locked` and publishes nothing to a package registry; it creates a draft release for a maintainer to review.
- The Docker image builds from `rust:1-bookworm` and `node:22-bookworm-slim` and runs as a non-root user; pin
  image digests in your own deployment.

## Known advisory in the pinned Hermit build

The pinned Hermit build includes `ruzstd` versions affected by RUSTSEC-2026-0344 (a decompression bomb: a crafted zstd
input can make the decoder allocate several gigabytes and the process abort; denial of service only, rated CVSS 7.5).
Hermit decodes zstd only when it reads compressed debug sections of the program under test, which happens with Hermit's
`--happens-before` and stack-trace options. Hairspring does not pass these by default, though `hermit_args` can. The
effect is limited to that run failing for lack of memory.

A fix (a lockfile-only update of `ruzstd` to 0.9.1) is carried on the fork's `fix/ruzstd-advisory` branch and will ship
with the next pinned Hermit update. Changing the lockfile changes the built binary, so it is not applied to the current
pin.

`cargo audit` on the Hermit lockfile additionally reports an unused older `ruzstd` copy (0.8.3, reached only through an
`addr2line` feature Hermit does not call) and warnings for unmaintained or yanked crates. These are noted. We have not found them reachable
through Hairspring, but we have not audited every use (the `tokio` warning is about a function Hermit calls with owned
descriptors).
