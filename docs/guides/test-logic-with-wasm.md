# Test your own logic with wasm, on a Mac

The `wasm` backend lets you explore your own logic on a Mac, or on any machine, without Hermit, Linux or hardware counters. You write
the part you want to test as a WebAssembly module. The module asks Hairspring to make every decision that could differ between
runs, such as which thread goes next or whether a message is lost. Hairspring picks the answers from a seed and records them. It
can replay them later, and it shrinks a failing run to a minimal list of decisions.

This backend works, but it can't run your real program under real threads: see [what wasm cannot do](#what-wasm-cannot-do).
To run an unmodified Linux program you need the `process` backend ([is my machine suitable?](is-my-machine-suitable.md)).

The output below is the same from the v0.1-RC3 download and from a source build. We built the compiled guests later in this
guide in a `linux/amd64` Ubuntu 24.04 container and then ran them on an Apple silicon Mac.

## The guest contract

This comes from `crates/hairspring-wasm/src/lib.rs`. A guest imports these from the module `hairspring`:

| Import | Meaning |
|---|---|
| `choose(n: i32) -> i32` | A decision in `0..n` (scheduling, message loss, ...), recorded for replay and shrinking |
| `rand_u64() -> i64` | Seeded randomness |
| `now_ms() -> i64` | A virtual clock |
| `sleep_ms(ms: i64)` | Advance the virtual clock |
| `log(ptr: i32, len: i32)` | A log line: `len` bytes of UTF-8 at `ptr` in the guest's memory, of which at most 1,024 are kept |
| `fail(ptr: i32, len: i32)` | A violated property, with the message at `ptr`; stops the run |

The guest exports `run() -> i32` and a `memory`. If `run` returns 0, the run succeeded. The backend's source also says:

- A non-zero return from `run` is a failure (`exit code N`).
- A call to `fail` is a failure that carries your message, so use it to say what went wrong.
- A trap is a failure.
- A run that executes more instructions than the step budget is a failure that says `possible infinite loop`.
- A module with no `run` export is refused before any run. `hairspring test` prints
  ``ERROR   norun: module must export a function named `run` `` and exits 2.

Import only what you use. The `choose`, `rand_u64`, `now_ms`, `sleep_ms`, `log` and `fail` functions are the only
things the guest can ask the host for. Everything else in WebAssembly is deterministic, and it has no threads. Your
"threads" are therefore sequences of steps that your own code interleaves, with `choose` deciding the interleaving.

## An example guest: a lost-update counter

Two "threads" each read a counter and then write back the value plus one. Between the read and the write, either one can
move next. The property is that the counter ends at 2. `choose(2)` decides which thread takes each half-step, so the module
explores the interleavings, and one of them loses an update.

This is `guest.wat`. Hairspring reads `.wat` text directly, so you don't need to install any tools:

```wat
(module
  (import "hairspring" "choose" (func $choose (param i32) (result i32)))
  (import "hairspring" "fail" (func $fail (param i32 i32)))
  (memory (export "memory") 1)
  (data (i32.const 0) "lost update")
  ;; Two "threads", each doing: read the counter, then write read+1.
  ;; pa and pb are each thread's progress: 0 = not started, 1 = has read, 2 = has written.
  ;; Every time both threads can still move, choose(2) decides which one takes the next half-step.
  (func (export "run") (result i32)
    (local $counter i32) (local $a i32) (local $b i32) (local $pa i32) (local $pb i32)
    (block $done
      (loop $step
        (br_if $done (i32.and (i32.eq (local.get $pa) (i32.const 2)) (i32.eq (local.get $pb) (i32.const 2))))
        (if (i32.and (i32.lt_u (local.get $pa) (i32.const 2))
                     (i32.or (i32.eq (local.get $pb) (i32.const 2)) (i32.eqz (call $choose (i32.const 2)))))
          (then
            (if (i32.eqz (local.get $pa))
              (then (local.set $a (local.get $counter)))
              (else (local.set $counter (i32.add (local.get $a) (i32.const 1)))))
            (local.set $pa (i32.add (local.get $pa) (i32.const 1))))
          (else
            (if (i32.eqz (local.get $pb))
              (then (local.set $b (local.get $counter)))
              (else (local.set $counter (i32.add (local.get $b) (i32.const 1)))))
            (local.set $pb (i32.add (local.get $pb) (i32.const 1)))))
        (br $step)))
    ;; The property: no update was lost. If it does not hold, report it (this stops the run).
    (if (i32.ne (local.get $counter) (i32.const 2))
      (then (call $fail (i32.const 0) (i32.const 11))))
    (i32.const 0)))
```

The `11` in `(call $fail (i32.const 0) (i32.const 11))` is the length in bytes of the message `lost update`, which
starts at address 0. If you change the message, change that number to match.

Next to it, in the same empty folder, save a `hairspring.toml` with one target. The key for the module is `module`, and
Hairspring reads the path relative to where you run the command. Run `hairspring` from that folder:

```toml
[target.counter]
kind = "wasm"
module = "guest.wat"
```

Run it:

```text
$ hairspring test counter --seed 1
hairspring: exploring counter (seed 1)
FAILED  counter (wasm)
  lost update; shrunk from 4 to 1 choices
  steps (5):
      1. choose(2) -> 1
      2. choose(2) -> 0
      3. choose(2) -> 0
      4. choose(2) -> 0
      5. result: lost update
  bundle:
    hairspring-bundle v2
    seed=1
    build=0.1.0
    target=counter
    backend=wasm
    param.failure_key=violation:lost update
    param.fuel=200000
    param.module_hash=8c0847418e2fb3c5
    path=0000000000000001
  bundle written: .hairspring/bundles/counter-2727de2a.hairspring  (replay with `hairspring replay .hairspring/bundles/counter-2727de2a.hairspring`)
$ echo $?
1
```

The run found the failure on the first try. It made four decisions, and shrinking found that only the first one matters, so
the bundle keeps just that one (`path=0000000000000001`). The steps are still listed in full because they come from replaying the
shrunk run. When the stored decisions run out, every later `choose` answers 0, so the replay makes all four decisions, and
three of them are the default 0. Exit status 1
means a property was violated. Exit status 0 means a pass, and 2 means an error.

Now replay it:

```text
$ hairspring replay .hairspring/bundles/counter-2727de2a.hairspring
replaying 5 steps on target `counter` (backend wasm)
    1. choose(2) -> 1
    2. choose(2) -> 0
    3. choose(2) -> 0
    4. choose(2) -> 0
    5. result: lost update
reproduced: the property is still violated
$ echo $?
1
```

Next, ask whether the target is deterministic. The same seed must give the same run every time.

```text
$ hairspring doctor counter
counter: deterministic over 8 seeds
```

The exit status is 0.

Here are other results, for a one-instruction module that returns 3 and for a module that loops
for ever:

```text
$ hairspring test three
FAILED  three (wasm)
  exit code 3; shrunk from 0 to 0 choices
$ hairspring test spin
FAILED  spin (wasm)
  did not finish within 200000 instructions (possible infinite loop); shrunk from 0 to 0 choices
$ hairspring test missing                # the module path does not exist
ERROR   missing: cannot read module `nope.wat`: No such file or directory (os error 2)
```

The last one exits 2, and the first two exit 1. The 200,000 is the default step budget, which the bundle records as
`param.fuel`.

## Compile your own logic to wasm

A `.wat` file is fine for a small model. For anything larger, write the logic in a language that compiles to
WebAssembly and point `module` at the `.wasm` file. The guest in both outlines below is the same lost-update
counter. We built it in the container and copied it to the Mac, where `hairspring test` found the same
failure. The machine that runs `hairspring` doesn't need the compilers.

### From C

You declare the imports with the `import_module` and `import_name` attributes, and you export `run` by name. This is
`guest.c`:

```c
#define IMPORT(name) __attribute__((import_module("hairspring"), import_name(name)))

IMPORT("choose") int choose(int n);
IMPORT("fail") void fail(const char *message, int length);

static const char LOST[] = "lost update";

/* Two "threads", each doing: read the counter, then write read+1. phase is each thread's progress
   (0 = not started, 1 = has read, 2 = has written); choose(2) picks who takes the next half-step. */
__attribute__((export_name("run"))) int run(void) {
    int counter = 0, seen[2] = {0, 0}, phase[2] = {0, 0};
    while (phase[0] < 2 || phase[1] < 2) {
        int t = phase[0] == 2 ? 1 : phase[1] == 2 ? 0 : choose(2);
        if (phase[t] == 0) seen[t] = counter; else counter = seen[t] + 1;
        phase[t]++;
    }
    if (counter != 2) fail(LOST, sizeof LOST - 1);
    return 0;
}
```

Build it with clang and wasm-ld. The container had Ubuntu's `clang` 18.1.3 and `lld`, which we installed with
`apt-get install -y clang lld`:

```bash
clang --target=wasm32 -O2 -nostdlib -Wl,--no-entry -Wl,--allow-undefined -o guest-c.wasm guest.c
```

That gave a 529-byte module. `-Wl,--allow-undefined` leaves the `hairspring` imports for the host to provide, and `wasm-ld`
exports the memory as `memory` by default. On the Mac:

```text
$ hairspring test counter-c --seed 1
FAILED  counter-c (wasm)
  lost update; shrunk from 3 to 1 choices
```

and `hairspring doctor counter-c` printed `counter-c: deterministic over 8 seeds`. The Mac's Apple clang knows the
`wasm32` target but has no `wasm-ld` on its path, so we didn't run the link step there.

### From Rust

On a Mac you need Rust installed with [rustup](https://rustup.rs) for this, because the Rust from Homebrew has no wasm
target. Use the `wasm32-unknown-unknown` target and a `cdylib`. This is `Cargo.toml`:

```toml
[package]
name = "guest"
version = "0.1.0"
edition = "2021"

[lib]
crate-type = ["cdylib"]

[profile.release]
panic = "abort"
opt-level = "s"
```

`src/lib.rs`:

```rust
#[link(wasm_import_module = "hairspring")]
extern "C" {
    fn choose(n: i32) -> i32;
    fn fail(message: *const u8, length: i32);
}

const LOST: &str = "lost update";

// Two "threads", each doing: read the counter, then write read+1. phase is each thread's progress
// (0 = not started, 1 = has read, 2 = has written); choose(2) picks who takes the next half-step.
#[no_mangle]
pub extern "C" fn run() -> i32 {
    let (mut counter, mut seen, mut phase) = (0, [0, 0], [0, 0]);
    while phase[0] < 2 || phase[1] < 2 {
        let t = if phase[0] == 2 { 1 } else if phase[1] == 2 { 0 } else { unsafe { choose(2) as usize } };
        if phase[t] == 0 { seen[t] = counter } else { counter = seen[t] + 1 }
        phase[t] += 1;
    }
    if counter != 2 {
        unsafe { fail(LOST.as_ptr(), LOST.len() as i32) }
    }
    0
}
```

```bash
rustup target add wasm32-unknown-unknown
cargo build --release --target wasm32-unknown-unknown       # target/wasm32-unknown-unknown/release/guest.wasm
```

That gave a 22 KB module. We built it in the container, with Rust 1.99.1 from rustup. On the Mac,
`hairspring test counter-rs --seed 1` printed `FAILED  counter-rs (wasm)` and `lost update; shrunk from 3 to 1 choices`, and
`doctor` printed `counter-rs: deterministic over 8 seeds`. The released binary found the same failure in a fresh directory.

### Other languages

You can write a guest in any language that compiles to WebAssembly and can import functions by module and name. We haven't
tried any others. A guest needs to export `run` and `memory`, and it should import only the functions above.

## How often, not just whether

A single `test` stops at the first failing seed. A sweep runs a range of seeds and counts them. This is a sweep:

```text
$ hairspring test counter --sweep --seeds 1..21
hairspring: sweeping counter (seeds 1..21)
FAILED  counter (wasm)
  lost update; shrunk from 4 to 1 choices
  ...
  sweep: 20 trials: 9 pass, 11 violation, 0 inconclusive, 0 unusable, 0 infra
  failing seeds: 1, 4, 10, 12, 13, 14, 15, 16, 18, 19 (first 10 of 11 violations)
  hits: 11/20 rated trials (55.00%), Wilson 95% interval [34.20%, 74.19%]
  bundle written: .hairspring/bundles/counter-2727de2a.hairspring  (replay with `hairspring replay .hairspring/bundles/counter-2727de2a.hairspring`)
```

That is 11 of the 20 seeds, from 1 up to but not including 21. The `...` stands for the bundle block shown earlier. The seeds
that passed are runs where the interleaving didn't lose an update. A pass says only that the seeds we tried didn't fail. The wiki's
[Sweeps and confirmation](https://github.com/spiculedata/hairspring/wiki/Sweeps-and-Confirmation) page explains how to read a sweep and how `confirm` works. We haven't tried `confirm` on a wasm
target.

A sweep keeps what the module wrote with `log`, as the trial's standard output: for every trial that failed, for the first 32, and for
about one in a hundred of the rest. `hairspring search-output RUN_ID TEXT` finds a line in it (it counts the passing trials of a `wasm` target under `other`), and the trial's page in the web UI shows it. A trial keeps
64 KiB, from the beginning and the end, and a run 64 MiB in all. What was left out is counted or marked. The steps of a failure show fewer of the
lines: the first 200, and 200 bytes of each.

A target can run several seeds at once: put `parallelism = 4` (1 to 64, default 1) in its table. The trials are still judged in the order of their seeds, so
the results are the same as with one at a time, as long as no time limit ends the run or the shrinking of its failure. Keep it at or below the number of your processor cores.
Each running trial can use up to 64 MiB of memory, so 64 at once can need 4 GiB. A run that is cancelled, or a search that has found its failure, waits until the trials that are still running end, at
their step limit or at the time limit of the run at the latest.

## What wasm cannot do

- **It isn't your real program.** The guest is a model you write, or logic you compile for the purpose. It doesn't include real threads,
  real sockets, the operating system's scheduler, libc or the kernel, so a pass says nothing about them.
- **It has no threads.** WebAssembly in this backend runs one flow of control. Your guest simulates concurrency by
  interleaving steps with `choose`. If your guest interleaves wrongly, you're testing the wrong model.
- **Hairspring controls only what the host provides.** Time, randomness and decisions must come from the imports. A guest
  that computes its own pseudo-randomness from a fixed seed is deterministic, but Hairspring can't explore it.
- **There are limits.** The default step budget is 200,000 instructions. The module can be at most 16 MiB, and the guest's
  memory is capped at 64 MiB. These are the defaults in the backend's source.
- **It isn't the `sim` backend.** `sim` targets are state machines that you write in Rust against the `Sim` trait and
  register in your own binary. `wasm` targets are modules that Hairspring loads from a file.

To run an unmodified program, use the `process` backend. See [build a Linux executable](build-a-linux-executable.md),
[testing a service](testing-a-service.md) and [is my machine suitable?](is-my-machine-suitable.md).
