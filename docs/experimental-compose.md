# Testing a Docker Compose project

## Experimental, not covered by the support matrix, no results published

For anyone who has a Docker Compose file and wants to run its services under many seeds. All services of the project run together
in one small virtual machine, and one of them is the test. There are three steps:

1. `hairspring compose check` answers every key that `docker compose config` prints for the file.
2. `hairspring compose pack` copies the project's images, files and settings into one file. These two run on the computer
   that has Docker.
3. `hairspring test` runs that file on a FreeBSD machine that is set up for the
   [dhyve backend](experimental-dhyve-backend.md). No other backend can run it.

**What you can do where.** Only the third step needs the FreeBSD machine, but it is the step that looks for bugs.

| | A Mac or Linux computer with Docker | A FreeBSD machine with dhyve: what it is made to do, not yet tested in this version |
|---|---|---|
| Check the file, write the test, try it once in Docker | yes | no: it has no Docker |
| Pack the project | yes | no |
| See whether the packed project starts and its test ends | only with a tool for our own tests, see below | yes |
| Run many seeds from one saved start, run a seed again and get the same run | no | yes |

The tool is `guest/dhyve/tests/qemu_pack.py`. It boots a packed file in QEMU and judges it with the host's own code. It is slow, and it
needs QEMU, a Linux kernel, a guest image and another tool of ours, which you build yourself: the first lines of the script name them. Each seed is a boot of its own and doesn't repeat: it can show you a
failure, but can't bring you back to it.

**State of it:** an early version. This version has not been tested on a real machine. The keys, the messages and the format of the
file may change.

The two commands are off by default, and no release has them. Build them from source:

```bash
cargo build -p hairspring-cli --features compose
```

## An example

```yaml
services:
  db:
    image: postgres:16-alpine
    environment: { POSTGRES_PASSWORD: test }
    healthcheck: { test: ["CMD-SHELL", "pg_isready -U postgres -h 127.0.0.1"] }
  web:
    image: myshop:dev
    environment: { DB_URL: "postgres://postgres:test@db/postgres" }
    depends_on: { db: { condition: service_healthy } }
    healthcheck: { test: ["CMD", "/app/ready"] }
  check:
    image: myshop-tests:dev      # talks to http://web:8080, and ends with 0 when all is well
    profiles: [test]
    depends_on: { web: { condition: service_healthy } }
```

- `check` is the test: an ordinary service that uses the others and ends. Its exit status is the answer.
- Give every service a health check. The seeds start from the moment at which all services are healthy, so a check that says so too
  early gives you seeds that start too early. (`-h 127.0.0.1` is there for that reason: while it sets itself up, the PostgreSQL image runs
  a first server that listens on a local socket only.)
- The test finds its seed in `HAIRSPRING_SEED`. Use it for your own choices, such as the order of requests.

```bash
docker compose --profile test build
hairspring compose pack compose.yaml --profile test --test check -o shop.hspack
```

Copy `shop.hspack` to the FreeBSD machine and name it in `hairspring.toml`:

```toml
[target.shop]
kind = "compose"
backend = "dhyve"
pack = "shop.hspack"
memory_mib = 1024
```

```bash
hairspring test shop --sweep --seeds 1..101
```

## A project whose files you do not want to change

Put the test and every change into a second Compose file, and name both, the project's own first. Docker merges them, and reads paths in
the second file as relative to the first one's folder. A file that a service mounts has to be inside that folder, so give your files one new
folder there, here `hairspring`:

```yaml
# hairspring/compose.yaml
services:
  db:
    healthcheck: { test: ["CMD-SHELL", "pg_isready -U postgres -h 127.0.0.1"] }
  web:
    pid: !reset null             # takes away a key that is refused
    volumes: !reset []           # takes away all mounts, named volumes too: the files in the image are used
    healthcheck: { test: ["CMD", "curl", "-f", "http://127.0.0.1:8080/health"] }
  check:
    build: ./hairspring/check
    profiles: [test]
    depends_on: { web: { condition: service_healthy } }
```

```bash
hairspring compose check docker-compose.yml hairspring/compose.yaml --profile test
docker compose -f docker-compose.yml -f hairspring/compose.yaml --profile test build
docker compose -f docker-compose.yml -f hairspring/compose.yaml --profile test run --rm check
hairspring compose pack docker-compose.yml hairspring/compose.yaml --profile test --test check -o web.hspack
```

The third line tries the test once in Docker, with the services that it waits for; `docker compose down` with the same files stops them
again.

Things to look for in such a project:

- **An image with nothing but the program** (`FROM scratch`) has no shell or `curl` for a health check. Mount a small static program that
  can ask, such as busybox for `linux/amd64`, and call it by its path:
  `volumes: ["./hairspring/busybox:/busybox:ro"]` and `healthcheck: { test: ["CMD", "/busybox", "wget", "-q", "-O", "/dev/null", "http://127.0.0.1:8080/health"] }`.
- **A health check runs as the service's user, often root, from the start on.** One that uses the server's own command-line tool can get
  there before the server and make a file that the server then can't read. A look at the port does no harm.
- **A worker that serves no port** needs a health check too, or the seeds start before it has done anything, and faults that come then
  show nothing about it. Ask for the last thing that it gets at its start, such as its connection to the queue:
  `healthcheck: { test: ["CMD-SHELL", "grep -q ':18EB 01 ' /proc/net/tcp /proc/net/tcp6"] }` (18EB is port 6379 in hexadecimal, and 01 is an
  open connection). A connection is open before the program has logged in, so its first one may be too early. An image without `grep` needs
  the mounted program from above. Then look in the output of a run whether the worker was at work when the faults came.
- **Tests that call the internet** fail here. Leave them out, or add a service that answers in place of the outside one.
- **Tests that compile when they start** need their tools, memory and time in the virtual machine. Build them into the image instead.
- **Tests that wait a fixed time** and then look may look too early, because faults and a busy core slow things down. Ask again until the
  answer is right or a limit is reached.
- **Programs for development** in the file, such as one that restarts a service when its source changes, hide a crash. Start the
  service as it is started in production.

## Checking a file

You need Docker with its Compose plugin. The Docker engine doesn't have to be running.

```bash
hairspring compose check compose.yaml
```

- Name the file. It must be on this computer: an address is refused. For several files, name them all in Docker's order. `compose.override.yaml` is read only if you name it.
- `--profile NAME` also takes the services of that profile. Services whose profile wasn't chosen aren't looked at, and a notice
  names them. Docker takes profiles from the variable `COMPOSE_PROFILES` too, here or in `.env`.
- `--env-file FILE` reads variables from that file instead of from `.env` in the project folder.

For a file with a database and a web service, where the web service has `ports` and `shm_size`, it prints:

```text
notice: service web: `ports` has no effect: nothing outside can connect. Services reach each other without it
error: service web: `shm_size` is not supported: this command has no rule for it
1 thing in this project is refused.
```

| Exit status | Meaning |
|---|---|
| 0 | No key is refused. There may be notices |
| 2 | Something is refused, a variable has no value, or Docker doesn't accept the file |

The command runs `docker compose config` up to three times, or four if a secret or config comes from a variable. That fills in variables and joins files. It starts no container, and it
doesn't build or pull an image.

- **Nothing is fetched.** A file with an `include` or `extends` that names a Git or OCI address is refused. The command turns off
  Compose's own settings for this (`COMPOSE_EXPERIMENTAL_GIT_REMOTE` and `COMPOSE_EXPERIMENTAL_OCI_REMOTE`). We tried it with Compose
  2.40.3 only.
- **Docker's own messages aren't shown**, because they can quote a password. You get the kind of problem, with a file and a line where
  that's safe. To see Docker's words, run `docker compose config` with the same files.
- **Values and names of variables aren't shown either.** A variable without a value is given by its line. If your password has a `$`
  in it, write `$$`: Compose reads `abc$secret` as `abc` and a variable called `secret`. Paths from your file are shown.
- **Docker gets 30 seconds** for each run and may print up to 8 MiB. After that the command stops it and ends with 2. The memory
  that Docker uses isn't limited, so be careful with a file from somebody you don't trust.
- **Ctrl-C stops Docker too.** If another signal ends `hairspring`, such as SIGTERM, a Docker that hangs may be left running.

**What a 0 doesn't tell you**

- The images weren't looked at. They may be missing, too large, made for another processor, or need the internet when they start.
- `compose pack` looks further and can still refuse the project: at the images, and at how the settings fit together.
- The answer covers what `docker compose config` prints. It leaves out some keys whose value is zero or false, such as
  `mem_swappiness: 0`, so you get no answer for those.
- Only the path you mount is checked. Links inside a mounted folder aren't followed. They are packed as links, and one that leads
  outside the folder leads nowhere, or to something else, in the service.

## Packing a project

**The file holds the values of your services' variables and secrets, readable by anyone who has the file.** Use test passwords
only. The file is made with mode 0600, so other users of your computer can't read it.

You need everything that `check` needs, and:

- The Docker engine has to be running.
- Every image has to be on this computer, for `linux/amd64`. The command never builds or pulls one. On a Mac with an Apple
  processor, Docker usually has images for `linux/arm64`; the error names the command that gets the right one.
- One service has to be the test. It starts when the others are ready, and says with its exit status whether all is well.

```bash
hairspring compose pack compose.yaml --profile test --test check -o shop.hspack
```

`--test` and `-o` are required. `--profile` and `--env-file` are those of `check`. For a project with a web server, a small database
stand-in and a test, it printed this (notices left out):

```text
reading image 1 of 2: busybox:1.36.1
reading image 2 of 2: caddy:2.8.4-alpine
packed 3 services, 2 images, 54 MiB of files. The largest: caddy:2.8.4-alpine (50 MiB), busybox:1.36.1 (5 MiB).
The files need a `memory_mib` of at least 256, much of it only while the guest unpacks them. Your services may need more.
The file holds the values of your services' variables and secrets. Use test passwords only.
```

The machine has no disk, so all files have to fit in its memory. `memory_mib` is the setting for that memory in the target. While the guest
unpacks the files, the archive they come from is in memory too, so the figure is more than twice their size. The archive's part is free
again afterwards, and your services can use it. What they allocate and write may still need more than the figure.

If the files take too much, look at the largest parts that the command names. A common cause is a test image that is built on the
database's image only to have its client: files that two images share are packed twice, so start from a small image.

| Exit status | Meaning |
|---|---|
| 0 | The file was written |
| 2 | There is no file. Something is refused or missing, or the output file was there already: it is never written over |
| 130 | You pressed Ctrl-C. There is no file |

**What it does with Docker.** To read an image's files, the command creates a container from it, exports it and removes it. The
container is never started. It removes only containers that carry its own mark, also after an error.

After Ctrl-C the command says `stopping, removing the container`, and ends when that is done. Pressing it again changes nothing. When Docker is busy
making the container, this can take a while, at most about 10 minutes. If the command is killed (SIGTERM, SIGKILL) or
Docker stops answering, a container can stay behind. Find it with
`docker ps -a --filter label=hairspring.compose.pack` and remove it with `docker rm --volumes`. A folder called
`.hairspring-pack-` and a number can stay behind beside the output file too. **It can hold the values of variables and secrets**, so delete it. The output
file gets its name only once it is whole.

**What is kept of the files**

- Owners (as numbers), modes, times, links and hard links are kept. The files that Docker adds to every container get the time at
  which the image was made. The same images, files and settings give the same bytes.
- Devices and FIFOs are left out, and sockets in a mounted folder, with a notice.
- File capabilities are lost, with a notice that names the files. A service that isn't root may need one, for example to send
  raw network packets. Listening on a port below 1024 needs none, as with Docker.
- A mounted folder is copied as it is now, with everything in it. On Linux the files
  keep their owners. On a Mac, Docker shows every service your files as its own, so your files in a mounted folder get the user of the first
  service that can write to it, or of the first that mounts it. You get a notice for each other service that isn't root and has another user.
- A secret or config from a file keeps the mode of that file, as with Docker Compose; it belongs to root, and `uid`, `gid` and
  `mode` in the Compose file have no effect on it, with a notice. One from a variable has the mode 0444 and belongs to root unless they say
  otherwise. You get a notice when that
  means that the service may not read it. One can be up to 1 MiB.
- When a service mounts a folder and also something inside it, these are separate copies. With Docker, what is written to one is seen in the
  other. You get a notice when a service can write to one of them.

**How the settings become one**

- Command, entrypoint, variables, folder, user and health check of the image are used where your file sets none, by Docker's rules. A
  user's name is looked up in the image. Without values of their own, `PATH` and `HOME` get the ones Docker gives. `HOSTNAME` is the
  service's `hostname`, or else the service's name (with Docker it is a part of the container's id).
- Services start in the order of `depends_on`. One that is waited for with `service_healthy` needs a health check. Nothing may wait
  for the test.
- A service without a health check counts as ready as soon as it has started, with a notice.
- A volume starts with what the image has at that place, as with Docker. Two volumes with the same `name` are one.
- Services find each other by service name, `container_name`, aliases, `hostname`, and the name that Compose gives a container, such as `shop-web-1`.
- `HAIRSPRING_SEED` and `HAIRSPRING_PROC` belong to Hairspring, and a service that sets one is refused. The test may set
  `HAIRSPRING_SEED`, so that the same file works with Docker alone: that value isn't packed, and each run gives it the seed.
- Nothing can be mounted over `/`, `/dev`, `/proc`, `/sys`, `/etc/hosts`, `/etc/hostname` or `/etc/resolv.conf`, or at or below `/dev/hs` or `/run/hairspring`.
- A service with something read-only mounted at `/run` needs an empty folder `hairspring` in it, because the guest puts the seed at
  `/run/hairspring/seed`. Without one the start is refused, and the error says so.

**The most there can be:** 32 services, 16 networks, 4096 arguments and variables in all, 512 mounts, secrets and configs in all,
64 groups for a user, 256 `extra_hosts` in all, and files that fit in 3072 MiB of memory.

## Running a packed project

You need a machine that is set up for the [dhyve backend](experimental-dhyve-backend.md), with a `hairspring` built with the `dhyve`
feature (the `compose` feature isn't needed there), and one more thing: a guest image for Compose projects. The script
`guest/dhyve/get_guest_image.sh --compose --compose-kit DIR` makes it, as `initrd-compose.cpio`. `DIR` is the kit that `guest/dhyve/build_kit.sh --compose` builds; no release has it yet. Name it in the environment, beside the other settings:

```bash
export HAIRSPRING_DHYVE_COMPOSE_INITRD=/home/NAME/hs/guest/image/initrd-compose.cpio
```

| Key of the target | Meaning |
|---|---|
| `kind = "compose"`, `backend = "dhyve"` | required |
| `pack` | required: the file that `compose pack` wrote |
| `memory_mib` | the guest's memory, a multiple of 64 from 256 to 3072. The default of 256 is too small for most projects |
| `branch_limit` | how much one seed may do, counted from the save. Default 4000000000 |
| `trial_timeout_secs` | how long one seed may take: 100 by default, and at most 100 unless the machine's operator allows more (see "Trials of more than 100 seconds" in [experimental-dhyve-backend.md](experimental-dhyve-backend.md)) |
| `ready_timeout_secs` | how long the services may take until all are ready, 1 to 3600. Default 900 |
| `branch_points` | `true` to run other seeds from a moment of a trial, see below. Default `false` |
| `faults` | a table: see [Faults between the services](#faults-between-the-services). Default off |
| `checks` | a table that switches single checks off: see [Crashes that are found without a test for them](#crashes-that-are-found-without-a-test-for-them). Default: all on |

Any other key of a target is refused by its name, because the file already says what each service runs. A finding can be looked at again
with `hairspring replay` and checked with `hairspring confirm`, as for a single program: see "Checking a finding again" in
[experimental-dhyve-backend.md](experimental-dhyve-backend.md). Both need the pack as it was. A control is another target of
`kind = "compose"` with a pack of the fixed project, the same `memory_mib`, `branch_limit` and `branch_points`; the services' environment and
directories are in the pack and may differ. `--confirm` on a sweep is refused.

**What happens**

1. The whole file is read and checked, before anything starts. Then the guest's image is built from it.
2. The services start in the order of `depends_on`. When each is healthy, or has run for a second if it has no health check, or has
   ended with 0 if another service waits for it with `service_completed_successfully`, the machine is saved. This start happens once and is the same for every seed.
3. For each seed the saved machine goes on, and the test starts with that seed.

**A difference from Docker:** a service that ends with 0 before the save, while no other service waits for it with
`service_completed_successfully`, stops the start, and no seed runs. Docker would go on without it. It may be a server that ended
without a word, so it is not taken for one that has done its work. If it is meant to do one job and end, name it in the `depends_on`
of the service that needs it, with that condition, and pack the project again.

Nothing is kept from one seed to the next, in files or volumes. The services can't reach the internet, the host or anything else outside
the project.

**What comes out of a seed**

| What happened | Answer |
|---|---|
| The test ended with 0, and no other service ended after the save | pass |
| The test ended with another status, or by a signal | finding, with its last line: `service check ended with code 1: "order 17 was paid twice"` |
| A service that another one waits for with `service_completed_successfully` ended with 0 | no finding |
| Any other service ended by itself after the save, with any status | finding: `service db ended with code 1 while the test was running: "..."` |
| A service reported a failed property or printed a line that starts with `HAIRSPRING_VIOLATION` | finding, unless the seed's time ran out first |
| A service goes on after a crash that it told of in a known form | finding: `service db printed a Go panic: "panic: boom"`, see below |
| A service met its own `mem_limit` | finding: `service db used all the memory it may have`. Inconclusive when files took more than a tenth of the limit, because files are in memory here |
| The whole guest ran out of memory | no answer: raise `memory_mib` |
| The branches of `branch_limit` or the time were used up | no answer |
| The test wrote more output than is kept | no answer, unless the seed has a finding: make it print less, for example with a higher log level or shorter stack traces. The text of a run gives the reason, how many seeds have it and the first of them |
| Another service wrote more output than is kept | the seed keeps its answer, and the run says whose log was cut, in how many seeds and from when. Violations, properties and how the service ended are still seen. A crash that the service told of after the cut and lived through is not |
| A violation or property of a service did not fit after such a cut, or the guest image is an older one that keeps none | no answer, unless the seed has a finding: make the service print less |

A seed without an answer is never counted as a pass. A finding's bundle says for each service how it ended (`service_end.NAME`) and
has its last lines (`service_output.NAME`). When a log was cut, `service_output_cut.NAME` says from when and whether reports were lost too, and the last lines are the last that were kept. For the test it says `not known` when the
trial did not end in the way that the test reported. What packing left out or changed is repeated beside the finding, because it can be the reason for it.

### Crashes that are found without a test for them

Nothing has to be set up for these. They hold for every service but the one with the test, whose exit status says what it found, and only
after the save. With a version from before these checks, a service that went on after such a crash was no finding, so a seed that passed before can be a finding now, and an older finding whose trial also printed such a crash can be said to fail in another way when it is confirmed.

| Check | What it finds |
|---|---|
| `crash` | the service ended by a signal that a crash gives: 4, 5, 6, 7, 8, 11 or 31 (code 132 to 136, 139 or 159) |
| `memory` | a process of the service was killed at the service's own `mem_limit` |
| `go_panic` | on the error output, a line that starts with `panic: ` or `fatal error: `, and within 40 lines the first stack (`goroutine 7 [running]:` or `runtime stack:`) |
| `rust_panic` | on the error output, `thread 'NAME' panicked at FILE:LINE:COLUMN:`, and the form before Rust 1.73 |
| `java_fatal` | `# A fatal error has been detected by the Java Runtime Environment:` |
| `sanitizer` | on the error output, a report of AddressSanitizer, LeakSanitizer, MemorySanitizer, ThreadSanitizer, UndefinedBehaviorSanitizer, HWAddressSanitizer or MemTagSanitizer, or of Go's race detector |
| `assertion` | on the error output, a failed `assert` of glibc, musl or libstdc++, with its file and line |

- The text has to be there in exactly that form, from the start of the line. A log line that talks about a panic is not taken for one. So
  a crash is missed when a program catches it, prints it in its own words, or puts a time or JSON around it. That none is found does not show that there was none.
- Only the text is seen: a service that copies another program's output to its own error output, line by line, is a finding too.
- A service that goes on after the crash, such as one where only a thread or a child process died, is a finding too. When the service ended,
  that is the finding, as it always was, and the bundle names the crash (`service_crash.NAME`).
- **A restart or a kill that Hairspring planned is never counted.** With `init: true` the program is killed a moment before the rest of its service, so what the
  service printed before such a stop is left out as well: everything since anything else was last written to the log, which can be much more than the last moment. A real crash in there is missed. A crash of *another* service
  because its neighbour was stopped or cut off does count: that is what the faults are for.

To switch checks off:

```toml
[target.shop]
kind = "compose"
backend = "dhyve"
pack = "shop.hspack"

[target.shop.checks]
rust_panic = false        # the web server catches panics in its workers, and that is meant
```

The run says at its start which are off, and a finding can only be replayed with the same ones (`checks_off` in its bundle). `crash = false` leaves out only an end
by one of those signals, and `memory = false` only a kill at the limit. **Any other end of a service stays a finding**, so a Go program that ends with code 2 after its panic is found with `go_panic = false` too.
When files took a good part of the limit there is still no answer.

### Other seeds from a moment of a trial

With `branch_points = true` a finished trial of the project can be a starting point for other seeds, as for a single program:
`hairspring branch RUN --trial N --after-line TEXT`. What it checks, what it costs and which VM module it needs is in
[experimental-dhyve-backend.md](experimental-dhyve-backend.md), "Running other seeds from a chosen moment of a trial". It has been tried with stand-in VM programs, and
the guest's part in QEMU; not yet shown on a real machine. For a project:

- The image for Compose projects has to be built with `guest/dhyve/build_image.sh --branch-points --compose MODULES`. With another one the run
  is refused before a VM starts.
- `--list-lines` shows the lines of all services, each with the name of its service in front (`web: order 17 paid`). `--after-line` looks in the
  same text, so `--after-line "web: order 17"` takes only a line of `web`.
- All services stay as they are at the point: their files, their connections, what they hold in memory. Nothing is started again.
- The new seed is in `/run/hairspring/seed` for every service, and the kernel's random numbers and the order in which threads run follow
  from it. A service that has read its seed or drawn its random numbers before the point keeps them, and `HAIRSPRING_SEED`
  of the test stays the first trial's.
- A finding is judged on everything since the first save, also on what the services printed before the point.
- Such a finding can be replayed and confirmed too: both go the way to the point again first. See "A finding of a branch" in the same section there.
- With [faults](#faults-between-the-services), a fault that had begun at the point goes on to its end, and every later one comes from the new seed. A later fault of
  the new seed is left out when it would clash with one that is still on. A time without faults that the test asked for goes on.
  The stored trial holds the seeds and the moment at which each took over (`faults.seeds`), which with the target's settings give its faults
  again, and a finding's bundle has the same on one line (`faults_seeds = 102, then 201 from 1540000000 ns`). A trial whose guest does not say where it took the new
  seed is an error, never a pass. The image has to be built from this version or a later one.
- The trial is repeated with the faults in the target's table. So a run that was given others with `--faults` or `--fault-kinds`, a run with
  `--without-faults`, and a run from before the table was changed are refused.

### A command or a file at a moment of a trial

Experimental, not covered by the support matrix, no results published. Off unless `HAIRSPRING_ALLOW_EXEC=1` is in the environment of the command. Tried with stand-in
VM programs, and the guest's part in QEMU; not on a real machine.

With `branch_points = true` you can also run one command in one service of a finished trial, or read one of its files out:

```sh
export HAIRSPRING_ALLOW_EXEC=1
hairspring exec run_0123456789abcdef --trial 7 --after-line "web: order 17" --service db -- psql -U app -c "select count(*) from orders"
hairspring copy run_0123456789abcdef --trial 7 --at 2500000000 --service web /var/log/app.log app.log
```

What it is, what it costs, its limits and its log are as for a single program: see "Running a command, or reading a file, at a chosen moment of a trial" in
[experimental-dhyve-backend.md](experimental-dhyve-backend.md). For a project:

- `--service` is needed, with the name in the Compose file; the test is a service too. Without it, or with a name that the project does not have, the command is refused before a
  machine starts, and the message lists the names.
- The service must be running at that moment. One that has ended, such as a job that is done, is refused. That is known only in the copy of the machine, so the trial is repeated first.
- No command runs in a service that a `pause` fault holds still at that moment, because it would stand still too. Its files can be read.
- The command runs as the service's health check would: with its files, user, working folder, environment, networks and limits, and it sees only its
  processes. So it is root only where the service is. The memory it takes counts against the service's limit. `HAIRSPRING_SEED` is not set for it; the seed is in `/run/hairspring/seed`.
- The services go on beside a command, but what Hairspring itself does between them waits until it has ended, for at most `--time-ms` (up to 10 s of guest time): no health check
  starts, no planned step is taken, and a service that ends is not noticed. A [fault](#faults-between-the-services) that is on at that moment, such as a cut, a delay or a wrong clock, stays on for the whole command, and no new one comes.
  A command in a service that a fault has paused is refused. What the command sees can therefore differ from what the trial would have come to.
- Everything stands still while a file is read.
- A file is read as the service sees it, also one that only root may read. Nothing can be put in.
- The image has to be built with this version's `guest/dhyve/build_image.sh --branch-points --compose MODULES`, for the run the trial belongs to as well. An older one is refused
  before a VM starts.

On a server with `--allow-exec`, an admin names the service in `service`; see [api.md](api.md#apirunsidexperiments). A trial's page has
a form for it with a list of the services; see [web-ui.md](web-ui.md#ways-of-failing-points-faults-and-services).

### What a run stores

The run also stores what the services printed, for the seeds and in the sizes that [the dhyve page](experimental-dhyve-backend.md) gives.
The stored trial says how each service ended (`ends`: a name, with a `code` or a `signal`). A service that is not in that list had not ended.
Without the list nobody knows, for example because part of the console was missing.

The test's output is the trial's own, and the other services are listed by name (`services`), each with a quarter of the test's room. Only what came
after the save is in it. The record also has in which order the lines of all services and the events reached the machine's console (`order`), so the web UI can
[show them in one list](web-ui.md#ways-of-failing-points-faults-and-services); what that order shows, and what not, is in [the API's page](api.md#searching-a-runs-output). In the trial's record only the test's SDK properties are kept, though a failed one in any service is a finding.

`hairspring output RUN --trial N` prints what was kept, service by service, and `--service NAME` only one of them.

A seed repeats only with the same input: the file, the guest image, the memory and the versions. The start of a run prints a short id of all that.

### Faults between the services

Experimental, not covered by the support matrix, no results published. Off by default. While the test runs, Hairspring can disturb the other services:

| Kind | What happens to a service |
|---|---|
| `restart` | all of its processes are killed (with `init: true` its program first, and the others a moment later), and it is started again a little later with the files it had written |
| `kill` | its processes are killed as for a restart, and it is not started again in that trial. At most one in a trial, and only when you ask for it by name |
| `pause` | it stands still for a while |
| `cut` | nothing gets through between it and one of its networks for a while |
| `delay` | what comes to it from one of its networks comes 1 to 256 ms later for a while. What it sends is not held up. Only when you ask for it by name |
| `loss` | 1% to 50% of the packets that come to it from one of its networks are dropped for a while. TCP sends lost packets again, so over TCP it looks like a slow network. Only when you ask for it by name |
| `clock` | the date and time are wrong for a while, 0.1 s to an hour ahead or back, for all services and the test at once. Only when you ask for it by name |
| `partition` | the services are in two groups, and nothing gets through from one group to the other, on any network, for a while. What a `delay` was already holding back may still arrive. Only when you ask for it by name |

Each seed draws its own faults, and the same seed always draws the same ones. Switch them on for one run, or in the target:

```bash
hairspring test shop --sweep --trials 50 --faults medium
hairspring test shop --sweep --trials 50 --faults high --fault-kinds cut
```

```toml
[target.shop]
kind = "compose"
backend = "dhyve"
pack = "shop.hspack"

[target.shop.faults]
level = "medium"                      # off, low, medium or high
kinds = ["restart", "pause", "cut"]   # which kinds; these three when left out
window_ms = 5000                      # faults happen in this time from the start of the test
quiet_ms = 2000                       # time that must be left after it
start = "test"                        # when that time begins; "asked": when the test asks for it

[target.shop.faults.services]
db = "off"                            # another level for one service
```

The options replace `level` and `kinds` of the table for that run. The service with the test in it is left alone unless you name it in the table.
One that did its one job before the test started (`service_completed_successfully`) always is: it has ended.
A fault lasts at most about a second, and the test should go on longer than `window_ms`: one that ends earlier meets fewer faults. `window_ms`
and `quiet_ms` together must fit into the target's `branch_limit`.

- **What counts as a finding stays the same.** A service that Hairspring stops for a restart or a kill is no finding. One that ends by itself is, also when a
  fault caused it, for example because its database was gone for a moment. A
  service that was ending already when its restart or kill came counts as ended by itself.
- **A finding's bundle** names each fault of its seed and what became of it, such as `fault.1 = restart db at 1.204 s for 0.310 s; over at 1.514 s`.
- **The trial's page** in the web UI lists the faults, with how strong each delay, loss or jump of the clock was, and the events of the services.
- **A trial that does not show that its faults were carried out** is an error, never a pass. A fault may be up to two seconds late. When the
  guest reports nothing more after a fault's moment, the trial is taken to have ended before it, and the bundle and the page say so.
- **The plan depends on the pack.** A service or network more, or in another order, gives every seed other faults.
- **A replay and a confirmation** run the seed with the same faults. They take them from the finding's bundle, which holds the whole plan of each seed
  of its trial (`fault_plan.<seed>`), and say so when this build would draw others. For a bundle of an older version they are drawn again from the seed. The target has to ask for them as it did: when they came from `--faults` or
  `--fault-kinds`, put them into the target's table first, or the replay is refused. The control needs the same table, and the same services and networks;
  with others its seed has other faults, and the check says that it shows nothing. A finding of a run with `--without-faults` is run again without them.

**What a `partition` does and does not do.** The seed picks two services that share a network and puts them into different groups, then puts each other service
that faults may touch into one of the two. Inside its group every service reaches the others as before. At most one partition is on at a time.

- A service that is left alone is in neither group and reaches both: one with the level `off`, and the service with the test unless you name it in the
  table. So a test sees both sides, which is what it takes to notice that each side has chosen a leader of its own.
- It needs two services on one network that faults may touch.
- Packets are dropped, as with a cut. A connection that is open stays open, and TCP sends again what was lost when the groups are together again.
- It lasts about a second at most, as every fault does. A system that waits longer than that before it takes another node for lost does not notice it.
- The bundle names both groups, such as `fault.2 = partition db, cache from web at 1.204 s for 0.310 s; over at 1.514 s`, and so does the trial's page.
- Taking `partition` into `kinds` gives every seed other faults than before. A target without it keeps the faults that its seeds had.
- It has not been shown yet on the dhyve backend that a seed with this kind of fault repeats exactly.

**What a `clock` fault does and does not do.** Programs see the date jump, and jump back when the fault is over. That reaches expiry times,
leases, certificates, file times and rules such as "the newest wins". A program that sleeps until a time of day wakes up early or late.

- The clock that measures how much time has passed (`CLOCK_MONOTONIC`) never jumps, and an ordinary sleep takes as long as ever.
  Measure time in your test with that clock, or the test itself is fooled: `time.monotonic()` in Python, `performance.now()` in Node.
- All services share the one clock, so this can't show what happens when two machines disagree about the time.
- When the clock can't be set, or can't be set right again, the trial is an error, never a pass and never a finding. When the test ends while the
  clock is wrong, the trial ends as usual, with the test's own answer, and the bundle and the page say `still on when the trial ended`.
- It has not been shown yet on the dhyve backend that a seed with this kind of fault repeats exactly.

**A time without faults, when the test asks for it.** Many checks only make sense when nothing is broken, such as "every order is there in the end".
In the service with the test, and only for a target with faults, there are two pipes:

| The test does this | What happens |
|---|---|
| writes the line `quiet` to `/dev/hs/faults` | every fault but a `kill` ends now, a stopped service is started now, and no new fault comes |
| then reads a line from `/dev/hs/faults-done` | it gets `quiet` when all that is done, and each service that was started again is healthy, has failed its health checks for good, or has ended |
| writes the line `go` to `/dev/hs/faults` | faults go on where they stopped, so none is lost. There is no answer |

```sh
if [ -p /dev/hs/faults ]; then
  echo quiet > /dev/hs/faults
  read answer < /dev/hs/faults-done
fi
./check-that-nothing-was-lost
```

- **Try again in the check.** A service without a health check counts as up as soon as its program runs, and one that was killed stays away. Programs may also
  need a moment to connect again.
- Read the answer to each `quiet` before you ask for anything else. A `go` before the answer takes the question back, and no answer comes. A second `quiet` changes
  nothing and is answered too.
- Time without faults is not part of `window_ms`, so the trial gets longer by it, and it counts against `branch_limit`. Waiting for a health check takes at least a second.
- Any other line stops the trial with an error, so that a misspelt `quiet` is never taken for a time without faults. One that the test writes
  just before it ends can go unseen, because nobody reads the pipe any more.
- With `start = "asked"` no fault comes before the test writes its first `go`. **If it never does, the trial had no faults.** The run warns about it beside its result, and the trial's page
  and a finding's bundle (`faults_never_asked = yes`) say so.
- The bundle names these times (`faults_quiet = 2.100 s to 3.400 s`) and each fault that ended early, and so does the page. The times planned for faults do not count them.
  With `start = "asked"` the two do not count from the same moment: the bundle counts from the first `go`, and the page gives events and times without faults from the start of the test.
- The same seed still draws the same faults. That a seed whose test asks for quiet repeats exactly has not been shown yet on the dhyve backend.

**Does a finding need its faults?** Run its seed again without them. Everything else stays as it was: the same image, and the
save of an earlier run when saves are kept. Give the `--faults` and `--fault-kinds` of the first run too, if it had them:

```bash
hairspring test shop --seed 1041 --faults medium --without-faults
```

If the seed fails with the same message, it needs no fault. If it passes, that holds for this seed only: the faults also change when things happen. The
result is named as such and counts in no rate. Over HTTP it is `"without_faults": true` on `POST /api/runs`, with a `seed`.

**Which faults does it need?** To find the smallest set, give a finding's run or failure id, or its bundle:

```bash
hairspring confirm FAILURE_ID --needed-faults
```

After the usual checks this runs the seed again from one save, each time with fewer of its faults: first with all, then with none, then
without ever smaller groups of them. Each step is a real run, at most 40 in all (`--needed-faults-runs`, 2 to 200), and all of it has to fit into the
time of the confirmation (`--wall-secs`). A fault keeps its number and its moment. The check `needed_faults` is stored with the others and shown by the
command and on the failure's page:

| It says | What it means |
|---|---|
| `pass`, `faults_left: 2, 7` | in this trial the seed failed in the same way with faults 2 and 7 alone, and it did not when either of them was left out |
| `pass`, `faults_left: none` | the seed failed in the same way without these faults too, in this trial |
| `inconclusive` | there is no whole answer: the limit on runs or the time was reached, a run gave no answer, the seed has no faults, or it did not fail in the same way with all its faults. `faults_left`, when it is there, names faults with which it did, and some of them may not be needed |

On the failure's page `pass` reads **Answered** and `inconclusive` reads **No full answer**.

- **This is not the cause.** Taking a fault out also changes when everything after it happens. Another seed may fail without any fault, and there can be another set as small.
- The failure has to be the same one: the same kind, exit status and text, except for numbers, times, addresses and ids that change from run to run. The first run, with all faults, is compared with the recording itself. A run that fails otherwise counts as one without this failure, and `failed_otherwise` says so.
- The counts are of runs that gave an answer and runs that gave none. The JSON has the first as `passed`. The check changes nothing in where the finding stands, but without an answer `confirm` exits with 3.
- The faults are those that the finding's bundle holds. `faults_of_bundle` says so when this version would draw others for the seed.
- It is refused for a target without faults, for a finding of a run with `--without-faults`, and for a finding of a seed that ran from a chosen moment of an earlier trial. It can't be asked for over HTTP or MCP.

The guest image has to come from the same version of Hairspring. With an older one the run stops with `The guest image ... cannot carry out faults`, or, for a
target with `partition` in its `kinds`, `The guest image ... cannot split the services into two groups`. A target without `partition` still runs with such an image.

**When it doesn't get that far**

These are errors, not findings, and no seed has run:

| Message | What to do |
|---|---|
| `Service web never became healthy. ... The last output of web: ...` | Read the output. A service that needs the internet for its start (a licence, a download) can't get ready here. A first start, such as a database's, can take longer here than in Docker: give the health check a `start_period`, in a second file if the project isn't yours |
| `Service db ended with code 1 before all services were ready.` | Read the output. A service that ends with 0 also stops the start, unless another service waits for it with `service_completed_successfully`: add that to the `depends_on` of the one that needs it. Start the project with Docker Compose from the same file and see whether it does the same |
| `The services were not ready within 900 seconds from power-on.` | It names what it waited for. Raise `ready_timeout_secs` if they are only slow |
| `` `memory_mib` = 1024 is too small: ... `` | It names a memory that holds the files. Your services may need more |
| A service never becomes healthy, and its output says that it could not write a file | The machine's files may be full. The run's line `dhyve room:` says about how much is left to write. Raise `memory_mib` if your services write more |
| `Service web could not be started: its program is not in its image, ...` | Look at `command` and `entrypoint` |
| `The pack of this target cannot be used: ...` | The file is damaged, or of another version. Copy it or pack it again |
| `The faults of this target cannot be used: there is nothing they could be done to. ...` | Every service is `off` or has done its one job, the project has only the test service, only `cut`, `delay` and `loss` are allowed and no service is on a network, or only `partition` is and no two services share one |
| ``The faults of this target cannot be used: `delay` needs a service on a network, ...`` | You named a kind that nothing in the project can use. Take it out of `kinds`. When you name none, or exactly the usual three, they are used as far as they can be, and the run says at its start which can't |
| `kind = "compose" needs a guest image of its own.` | Set `HAIRSPRING_DHYVE_COMPOSE_INITRD`, see above |

## The keys

Every key gets one of three answers: **taken**, **no effect** (the command prints a notice) or **refused**. A key that
`docker compose config` prints and that isn't in this table is refused.

| Key of a service | Answer | More |
|---|---|---|
| `image`, `command`, `entrypoint`, `working_dir`, `user`, `hostname`, `init`, `read_only` | taken | |
| `tmpfs` | taken | with `ro`, `size` (in bytes, or with k, m, g or t) and `mode`. Any other option has no effect, with a notice |
| `build` | no effect | run `docker compose build` first; its result will be used |
| `environment`, `env_file` | taken | A variable used in the file that has no value is an error. Names passed on without a value (`- TOKEN`) are left out, with a notice that counts them. So is an `env_file` with `required: false` that doesn't exist. An `env_file` outside the project folder is read, with a notice that names it |
| `depends_on` | taken | with `service_started`, `service_healthy` or `service_completed_successfully`. `restart: true` has no effect. `required: false` is refused |
| `healthcheck` | taken | Health is checked about once a second, and only until the seeds start. `interval` times `retries` is added to `start_period`, so that a service gets as long to become healthy as with Docker. `start_interval` has no effect |
| `volumes` | taken: named and unnamed volumes, tmpfs, and files or folders of the project | A path outside the project folder is refused, and so are a link that leads out of it, a full path with `..` in it, a path that can't be read, and anything that is neither a file nor a folder, such as the Docker socket. A missing folder that Docker would create starts empty, with a notice |
| `volumes_from` | refused | |
| `networks` | taken: one or several, with `aliases` | Chosen addresses are refused |
| `network_mode` | `none` is taken | anything else is refused |
| `container_name`, `profiles` | taken | |
| `extra_hosts` | taken | with a plain address. The name `host-gateway` leads nowhere, with a notice |
| `secrets`, `configs` | taken | from an ordinary file or a variable with a value. **The file may be outside the project folder**, unlike a mount: you get a notice with its path. A missing file, a socket or a variable without a value is refused. `uid` and `gid` must be numbers |
| `scale`, `deploy` | 1 copy is taken, more are refused | `deploy.resources.limits.memory` is taken as `mem_limit` is, and the other limits have no effect; `deploy.resources.reservations` for memory and cores has no effect; anything else in `deploy`, such as a reserved device, is refused |
| `ports`, `expose` | no effect | nothing outside can connect |
| `restart` | no effect | |
| `tty`, `stdin_open` | no effect | services run without a terminal, and nothing can be typed to them |
| `mem_limit` | taken | with a notice: the files that the service writes count towards the limit, because all files are in memory. A service that is stopped for using more is a finding, unless files took a part of the limit. It may need a higher limit than with Docker. |
| `pids_limit`, `ulimits` | no effect | |
| `cpus`, `cpu_shares`, `cpuset` | no effect | |
| `stop_signal`, `stop_grace_period`, `logging`, `labels`, `pull_policy`, `dns` | no effect | |
| `platform` | `linux/amd64` has no effect | anything else is refused |
| `cap_drop`, `security_opt` | no effect | the service would have more rights than it has in production |
| `privileged`, `cap_add`, `devices`, `gpus`, `sysctls` | refused | |
| `pid`, `ipc` | refused | |
| `develop`, and any key that starts with `x-` | not used | one notice for the whole file |

At the top of the file, `networks`, `volumes`, `secrets` and `configs` are refused when they are `external`, and `networks` and `volumes` when they
have driver options or a driver other than Docker's ordinary one.
