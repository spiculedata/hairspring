# Support matrix

This page is for anyone choosing a language. It says which languages have passed our acceptance test under Hermit, and on
what. It states only what was measured. The acceptance test is the planted-race fixture described in
[examples/language-fixtures](../examples/language-fixtures/README.md), run under Hermit on the configuration below; that page
says how each fixture is built and judged.

This matrix covers the `process` backend (Hermit, Linux x86-64) only. The experimental route for FreeBSD, in
[experimental-dhyve-backend.md](experimental-dhyve-backend.md), is not in it, and says nothing about any language.

## Results

| Language | Status | Notes |
|---|---|---|
| C | Supported: passed our acceptance test on one configuration (Ubuntu 24.04, one Xeon host, pinned Hermit build); not tested elsewhere. | |
| C++ (clang++ and g++) | Supported: passed our acceptance test on one configuration (Ubuntu 24.04, one Xeon host, pinned Hermit build); not tested elsewhere. | Passed separately with clang++ and with g++. |
| Go | Supported: passed our acceptance test on one configuration (Ubuntu 24.04, one Xeon host, pinned Hermit build); not tested elsewhere. | Passed the acceptance test, with some trials unrated: 3 of the 400 trials (1 in the failing arm, 2 in the passing arm) gave no verdict and are not counted. |
| Rust | Supported: passed our acceptance test on one configuration (Ubuntu 24.04, one Xeon host, pinned Hermit build); not tested elsewhere. | The probe program passed, and the acceptance test passed. |
| Python | Not supported on this build: the probe program did not complete under Hermit. | |
| Java | Supported on a Java-specific configuration: passed our acceptance test on one configuration (Ubuntu 24.04, one Xeon host, pinned Hermit build) with `skid_margin = 35` (the other languages: 25), JVM flags `-Xint -XX:+UseSerialGC -XX:ActiveProcessorCount=1 -XX:-UsePerfData -Xshare:auto`, Temurin 21.0.12.1, and a reduced fixture (50 iterations per worker instead of 1,000); not tested elsewhere. | Trials take about 210 s as run (up to three at once; about 105 s alone); suited to nightly runs. Replaying a recorded run matched only from the same paths as the recording (JDK install, program jar and working directory). At `skid_margin = 25` the probe program did not complete under Hermit. |
| .NET | SDK and fixture available. Not supported on this build: the probe program did not complete under Hermit. | |

The SDKs and fixtures for each language are listed in the [quickstart](quickstart.md#what-is-supported).

## The one configuration

Every result above except Java's was measured on this configuration and no other (Java's exceptions are the last two bullets):

- Ubuntu 24.04.5 LTS, kernel 6.17.0-42-generic.
- One bare-metal host with an Intel Xeon E5-1410 v2 (Ivy Bridge) CPU.
- Hermit executable with SHA-256 `666a8713d510bcd57cf2ea4c419c23368f8e7f5fb6c279a7b4766a142e62674a`, run as root.
- `hairspring 0.1.0` (engine commit `1bae6f7`), chaos mode with `max_timeslice_ns = 100000` and `skid_margin = 25` (Java: see below).
- Measured between 2026-10-21 and 2026-10-25 (Java: see below).
- Java used `skid_margin = 35` and the JVM flags above.
- Java was measured on 2026-10-26 and 2026-10-27.
- These results were measured before Hairspring passed its own variables (`HAIRSPRING_SEED`, `HAIRSPRING_PROC`, the
  events-file path, the pinned `PATH`, `LANG`, `LC_ALL` and `TZ`) and the target's `env` to programs run with
  `--base-env=minimal`. That configuration is `pass_env = false` on the target. The default is now `pass_env = true`,
  which has not been through the acceptance test yet.

The results apply only to that configuration. We make no claim about other hosts, kernels or Hermit builds.
