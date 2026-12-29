# Build a Linux executable for a process target

A `process` target runs an existing Linux x86-64 program under Hermit. The `command` in `hairspring.toml` must point at
something that machine can execute: a native executable, or the interpreter or runtime for your language plus its
arguments. This page shows how to produce that for each language, from a Mac and on Linux, and says which of the steps
we ran.

Before you build, check that the machine that will run it can use the process backend at all:
[is my machine suitable?](is-my-machine-suitable.md). The [support matrix](../support-matrix.md) gives the support
status of each language. This page doesn't change it, and it doesn't say a language works beyond its row.

## Rules of thumb

- **Build for Linux on x86-64.** An executable built on a Mac for macOS won't run. If the language supports
  cross-compiling (Go does), cross-compile. Otherwise build in a `linux/amd64` container or on Linux.
- **Use the distribution you will run on.** The only distribution we've measured is Ubuntu 24.04 (the matrix says Ubuntu
  24.04.5 LTS). A dynamically linked program uses the machine's own C library at run time. Ubuntu 24.04 has glibc 2.39,
  which is what `ldd --version` printed in the `ubuntu:24.04` container we used for this page. Hermit's replay depends on
  the machine's CPU, kernel and loader, and a recording is tied to the loader and libc hashes (see
  [determinism](../determinism.md)). So build and replay on the same distribution release where you can.
- **Use an absolute path in `command`**, and keep it the same for recording and replay. This matters most for a JVM, and
  the Java section below explains why.
- **Static or dynamic.** The repository's own fixtures are built like this. Go is static, and Rust is static against
  musl. C and C++ link the SDK archive into an ordinary dynamically linked executable (see
  [`examples/language-fixtures/c/Makefile`](../../examples/language-fixtures/c/Makefile)). You must link the C SDK into
  the executable itself, not into a shared object ([c-sdk.md](../c-sdk.md)). We show a fully static glibc build below,
  because it doesn't depend on the host's libc. We built it and checked it with `file`, but we haven't run it under
  Hermit, and the matrix result for C and C++ is for the fixtures' build, not for a static glibc build.
- Every build line below that says "run here" ran on an Apple silicon Mac, or in a `linux/amd64` Ubuntu 24.04 container
  on Docker Desktop on that Mac. Nothing ran under Hermit, which needs Linux x86-64 with a PMU.

## Go

Go cross-compiles, so this works from a Mac and needs no container. Run here with Go 1.27.1:

```bash
CGO_ENABLED=0 GOOS=linux GOARCH=amd64 go build -o driver-linux ./driver
file driver-linux
```

```text
driver-linux: ELF 64-bit LSB executable, x86-64, version 1 (SYSV), statically linked, Go BuildID=..., with debug_info, not stripped
```

`CGO_ENABLED=0` keeps the C library out of the result. The Go example in the wiki and the repository's Go fixture use
the longer form, which also makes the build reproducible:

```bash
CGO_ENABLED=0 GOOS=linux GOARCH=amd64 GOAMD64=v1 \
  go build -trimpath -buildvcs=false -ldflags=-buildid= -o seats-linux .
```

For that form, `file` reports `statically linked`. On Linux, leave out `GOOS` and `GOARCH`. If you leave
out `CGO_ENABLED=0`, a Linux build that imports `net` or `os/user` can link the C library dynamically. We haven't run
that case.

The SDK needs Go 1.24 or newer. See [Guest SDKs by language](https://github.com/spiculedata/hairspring/wiki/Guest-SDKs-by-Language#go).

## Rust

On Linux, a plain `cargo build --release` gives a dynamically linked glibc executable. To get a static one, use the musl
target. We ran this in an Ubuntu 24.04 `linux/amd64` container with Rust 1.99.1 installed by rustup, building a program
that uses the Rust SDK through a path dependency:

```bash
rustup target add x86_64-unknown-linux-musl
cargo build --release --target x86_64-unknown-linux-musl
file target/x86_64-unknown-linux-musl/release/demo
```

```text
.../demo: ELF 64-bit LSB pie executable, x86-64, version 1 (SYSV), static-pie linked, BuildID[sha1]=..., not stripped
```

The native build in the same container gave `dynamically linked, interpreter /lib64/ld-linux-x86-64.so.2`. The musl
build ran in the container and printed its `assert` line. If the target isn't installed, the build stops with
``error[E0463]: can't find crate for `std` `` and the hint `rustup target add x86_64-unknown-linux-musl`.

The static musl build is the one the project's fixture uses (`x86_64-unknown-linux-musl`, and its build record adds only
`--remap-path-prefix`). With musl, the SDK's `end.status` is advisory ([rust-sdk.md](../rust-sdk.md)). The engine always
uses the operating system's wait status.

**From a Mac.** Homebrew's Rust has no rustup and no musl standard library, so the build can't find `std` for the target.
It's the same `error[E0463]` you get in the container above when the target is missing. With rustup you can add the
target, but linking a Linux executable also needs a linker that can produce one, and we haven't tried that. We ran the
container route as one command, with a `Cargo.toml` whose dependency is
`hairspring-sdk = { path = "/hairspring/sdks/rust" }` and the repository mounted at `/hairspring`:

```bash
docker run --rm --platform linux/amd64 -v /path/to/hairspring:/hairspring:ro -v "$PWD":/src -w /src ubuntu:24.04 sh -c '
  apt-get update -qq && apt-get install -y -qq build-essential curl ca-certificates &&
  curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal &&
  . /root/.cargo/env && rustup target add x86_64-unknown-linux-musl &&
  cargo build --release --target x86_64-unknown-linux-musl'
file target/x86_64-unknown-linux-musl/release/demo
```

It exited 0, and `file` on the Mac reported `ELF 64-bit LSB pie executable, x86-64, ... static-pie linked`. The command
downloads the toolchain on every run, so mount a volume over `/root/.cargo` and `/root/.rustup` if you build often.

## C and C++

Build the SDK archive, then link it into your program. On Linux, you need `build-essential` installed. We ran this in an
Ubuntu 24.04 `linux/amd64` container (gcc 13.3), with the demo programs from the wiki's SDK page:

```bash
make -C sdks/c lib CC=cc BUILD=/tmp/csdk                      # writes /tmp/csdk/libhairspring.a
cc  -O1 -pthread -Isdks/c/include demo.c  /tmp/csdk/libhairspring.a -o demo-dynamic
cc  -O1 -pthread -static -Isdks/c/include demo.c  /tmp/csdk/libhairspring.a -o demo-static
g++ -std=c++17 -O1 -pthread -static -Isdks/c/include demo.cc /tmp/csdk/libhairspring.a -o demo-cc-static
file demo-dynamic demo-static demo-cc-static
```

```text
demo-dynamic:    ELF 64-bit LSB pie executable, x86-64, version 1 (SYSV), dynamically linked, interpreter /lib64/ld-linux-x86-64.so.2, ...
demo-static:     ELF 64-bit LSB executable, x86-64, version 1 (GNU/Linux), statically linked, ...
demo-cc-static:  ELF 64-bit LSB executable, x86-64, version 1 (GNU/Linux), statically linked, ...
```

Both static programs ran and printed their `assert` line for `app.counter_exact`. `BUILD=` keeps the library out of
the checkout. Without it, the archive goes to `sdks/c/build/<compiler><optimisation>/`.

**From a Mac**, build in a container. Mount the repository read-only and your source directory for the output. We ran
this with `demo.c` and `demo.cc` in the current directory:

```bash
docker run --rm --platform linux/amd64 -v /path/to/hairspring:/hairspring:ro -v "$PWD":/src -w /src ubuntu:24.04 sh -c '
  apt-get update -qq && apt-get install -y -qq build-essential &&
  make -C /hairspring/sdks/c lib CC=cc BUILD=/tmp/csdk &&
  cc -O1 -pthread -static -I/hairspring/sdks/c/include demo.c /tmp/csdk/libhairspring.a -o demo &&
  g++ -std=c++17 -O1 -pthread -static -I/hairspring/sdks/c/include demo.cc /tmp/csdk/libhairspring.a -o demo-cc'
file demo demo-cc
```

On the Mac, `file` reported `ELF 64-bit LSB executable, x86-64, ... statically linked` for both.

[c-sdk.md](../c-sdk.md#c-templates-and-the-catalog-section) has the C++ notes: the differences between clang and g++,
templates, and which compilers we tried.

## Java

A Java target runs the JVM, so the executable you point at is `java`, and the program is a jar or class path. The
matrix status for Java is specific:

- The configuration that passed used `skid_margin = 35`, the JVM flags
  `-Xint -XX:+UseSerialGC -XX:ActiveProcessorCount=1 -XX:-UsePerfData -Xshare:auto`, Temurin 21.0.12.1 and a reduced
  fixture. See the [support matrix](../support-matrix.md) for the exact wording and its limits.
- A replay matched only from the same absolute paths as the recording: the JDK install, the program jar and the working
  directory. Keep them fixed.

The SDK builds with `make -C sdks/java jar`, which writes `sdks/java/build/hairspring-sdk.jar`. It's pure Java 21. The
matrix records these settings for the configuration that passed: `chaos = true`, `max_timeslice_ns = 100000`,
`skid_margin = 35` (Java's value, where the other languages used 25) and the JVM flags above. Put together, a target
looks like this. We haven't run this ourselves, because it needs Hermit, and the paths are placeholders:

```toml
[target.my-java]
kind = "process"
command = [
  "/opt/jdk-21/bin/java", "-Xint", "-XX:+UseSerialGC", "-XX:ActiveProcessorCount=1", "-XX:-UsePerfData", "-Xshare:auto",
  "-cp", "/opt/app/app.jar:/opt/app/hairspring-sdk.jar", "com.example.Main",
]
chaos = true
max_timeslice_ns = 100000
skid_margin = 35
# Also set trial_timeout_secs, and wall_secs in [target.my-java.budget]; see below.
```

The matrix doesn't record the trial timeout or the wall-clock budget that were used, so we give no value here. You must
set both, and well above the trial time. The matrix says a Java trial takes about 105 s alone and about 210 s as run (up
to three at once). The defaults are 60 s for one trial and 60 s for the whole run, which a Java trial would exceed. A
trial that times out is inconclusive, never a pass.

The matrix describes the configuration we measured, and [java-sdk.md](../java-sdk.md) covers the SDK.

## Python

Python is **not supported on this build**: the matrix says the probe program did not complete under Hermit. The SDK works
natively and its tests pass ([python-sdk.md](../python-sdk.md)), but don't expect a Python program to run as a `process`
target. If you want to try it on your own machine, the `command` would be the interpreter's absolute path and your
script. We haven't tried that.

## .NET

.NET is **not supported on this build**. The SDK and fixture are available, but the probe program did not complete under
Hermit. The SDK is for `net10.0` and needs a .NET 10 SDK ([dotnet-sdk.md](../dotnet-sdk.md)). A program built with it
runs as `dotnet YourProgram.dll`, so a target would need the `dotnet` runtime installed on the Linux machine. We haven't
tried that.

## What was and was not run

| Step | Run? |
|---|---|
| Go cross-build to linux/amd64 from the Mac, `file` check | Yes |
| Rust musl build and native build in an Ubuntu 24.04 container, `file` check, run in the container; the musl build also as one `docker run` from the Mac | Yes |
| Rust musl cross-build natively on the Mac | No: Homebrew's Rust has no rustup. Only the container route was run |
| C and C++ static builds in an Ubuntu 24.04 container, from the Mac through `docker run` and in a container shell, `file` check, run in the container | Yes |
| Any build for Java, Python or .NET | No |
| Anything under Hermit | No |
