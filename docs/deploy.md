# Operate a Hairspring server

This page is for the person who runs `hairspring serve` for other people: the machine, the tokens, remote workers, the
database, keeping it running, backing it up and upgrading it. It describes what the commands do. For the threat model and
the full list of limits read [SECURITY.md](../SECURITY.md); for versions and uninstalling see
[upgrading.md](upgrading.md).

Where we say "We haven't run this ourselves", the commands were written from the code and the existing documentation.

Hairspring is experimental. Before you expose a server beyond one machine, read the [security checklist](#11-security-checklist).

## 1. Pick a machine

- A server that only runs the built-in simulation targets or `wasm` targets runs on macOS or Linux and needs nothing
  special.
- Runs of `process` targets need **Linux on x86-64 with hardware performance counters** and a separately installed
  Hermit. Not every machine can do this, and only one bare-metal host has been measured: see
  [Is my machine suitable?](guides/is-my-machine-suitable.md) and the [support matrix](support-matrix.md).
- The server and the machines that run process targets do not have to be the same machine: a server on any host can
  queue runs for remote workers on suitable hosts (see [Remote workers](#5-remote-workers)). One exception: a **replay**
  of a process-target bundle (`POST /api/replay`, the MCP replay tool, the UI's Replay button) runs on the server itself,
  using the server's `hairspring.toml`. If you want replays of process bundles, the server host must also qualify:
  Linux x86-64, Hermit installed, `HAIRSPRING_HERMIT` set in the server's environment, and the same loader and kernel as
  the recording.

## 2. Install

Install the `hairspring` command on the server and on every worker host. See [quickstart.md](quickstart.md#install) for
the options and [upgrading.md](upgrading.md#which-build-do-i-have) for the difference between the pre-release binary and
a build of `main`. The current pre-release is v0.1-RC3. Several options on this page are not in the older v0.1-RC1, and each
is marked "not in v0.1-RC1". v0.1-RC3 has all of them, `--max-confirmations` included.

```bash
# From a checkout (needs Rust, a C compiler and linker; --with-ui also builds the web UI, which needs Node.js and npm.
# Leave --with-ui out for a server without the UI):
bash scripts/install.sh --with-ui      # builds, installs to ~/.local/bin, then runs `hairspring doctor`

# Or a pre-release binary, checked against the release's SHA256SUMS:
bash scripts/install.sh --version v0.1-RC3

hairspring --version
```

A binary built without the web UI still serves the API and MCP, and shows a placeholder page instead of the UI.

## 3. Create tokens

A server with any token configured requires one on every request. There are three roles, in increasing order of power:
`read` (look at results), `run` (start and cancel runs, replay bundles, and act as a worker) and `admin` (also change a
worker's trust). A token must be at least 16 characters; `hairspring token` makes 64-character hexadecimal ones.

```console
$ hairspring token --role admin
New API token (shown once, store it safely):
  <64 hexadecimal characters>
Give it to the server with:  HAIRSPRING_TOKENS=<token>:admin
Give it to a worker with:    HAIRSPRING_TOKEN=<token>
```

The command only prints a token. It does not store it: the server holds only a SHA-256 digest of each token it is given
at start, so keep the printed value somewhere safe (it is never shown again). `--role` defaults to `run`; an unknown role
gives `error: unknown role `bogus` (use read, run or admin)` and exit status 2. Run it once per token you need. A
typical set is one `admin` token for you, one `run` token for the workers, and a `read` token per dashboard or agent.

### The two token formats

The server and a worker read tokens in different formats. Mixing them up is the most common mistake.

| Who reads it | Where | Format |
|---|---|---|
| The server | `--tokens-file FILE` | One `token:role` per line, optionally `token:role label`. Blank lines and lines starting with `#` are skipped. Keep the file at mode 600 |
| The server | `HAIRSPRING_TOKENS` | The same entries joined by commas: `token1:admin,token2:run,token3:read`, or with labels `token1:admin alice,token2:run ci bot` |
| A worker | `HAIRSPRING_TOKEN`, or `--token-file FILE` | One **bare** token, no `:role`, nothing else in the file |

#### Token labels (optional)

A label is a short name for a token, so that a log line says who did something instead of showing an opaque key. Write
it after the role, separated by one space: `token:run ci bot`. Entries without a label work exactly as before.

- Only you can set a label, in this file or in `HAIRSPRING_TOKENS`. A caller cannot choose or change one.
- A label is 1 to 64 characters: ASCII letters and digits, space, `.`, `_` and `-`. No commas or colons (a comma ends
  the entry), no leading, trailing or doubled spaces, and no other characters, so a label cannot hold control or
  direction-changing characters. Exactly one space separates the label from the role; a tab, a second space or any
  other whitespace there is refused.
- Labels must differ from every other label, ignoring case, and a label must not contain any configured token. A
  label that does is refused at start. Errors read `entry N: ...` and do not repeat the token, the label or the role
  text. N counts entries, not file lines: blank and comment lines are not counted, and a line with commas counts as
  several entries.
- A label is not a secret and does not prove who is calling: two people who share a token share its label. Do not put
  a password, a token or personal data in one.
- The label appears in the server's log lines for creating a run, starting a replay, registering a worker and changing
  a worker's trust, as `label (t:<key>)`, never the token. `GET /api/me` returns it as `label` to the holder of that
  token only. It is not in any other response. Actions taken through MCP over HTTP are not yet logged with the label.
  The `t:<key>` is a prefix of the token's SHA-256 digest, so use tokens made by `hairspring token`.
- An older server refuses a labelled entry (it reads `run ci bot` as an unknown role), so it fails closed.
- Open mode (no tokens) has no labels.

Create the account the service runs as, and the files, so that the file is never readable by others and is owned by the
service user (as root; the commands were run in a Ubuntu 24.04 container, see [the systemd section](#7-keep-it-running-a-systemd-unit)):

```bash
useradd --system --home-dir /var/lib/hairspring --shell /usr/sbin/nologin hairspring
install -d -m 755 /etc/hairspring

# The server's file: one token:role per line. Create it empty with the right owner and mode, then write into it.
install -m 600 -o hairspring -g hairspring /dev/null /etc/hairspring/tokens
printf '%s:admin\n%s:run\n%s:read\n' "$ADMIN" "$RUN" "$READ" > /etc/hairspring/tokens

# The worker's file, on each worker host (run the useradd above there first): only the run token, same way.
install -m 600 -o hairspring -g hairspring /dev/null /etc/hairspring/worker-token
printf '%s\n' "$RUN" > /etc/hairspring/worker-token
```

The service user must own both files, or the service cannot read them. (Under a unit with `StateDirectory=`, systemd
creates the data directory for that user; the `--home-dir` above is only where the account's home would be.)

A server tokens file with a mode that other users can read starts, with this warning on standard error:
`hairspring: warning: tokens is readable by other users (mode 644); run `chmod 600` on it`. A worker token file in
the wrong form is refused before it connects:
`error: /etc/hairspring/tokens: the worker token file must contain one bare token (the server's tokens file has token:role lines)`
(the path is the one you gave). A
worker with no token, or with a `read` token, stops with `error: the server rejected this worker's token`. Do not pass
tokens on a command line, where other users can see them in the process list; use the file or the environment.

Tokens are read once, at start. To add, remove or change one, edit the file and restart the server (token rotation
without a restart is not implemented; see SECURITY.md).

## 4. Start the server

```bash
hairspring serve --addr 0.0.0.0:7878 --tokens-file /etc/hairspring/tokens --workers 0
```

- `--addr` defaults to `127.0.0.1:7878`. A non-loopback address without tokens is refused:
  `error: cannot start the server: refusing to listen on a non-loopback address without API tokens; configure at least one token`
  (exit status 2).
- With no tokens configured the server runs in "open mode": it accepts only loopback connections.
- `--workers N` is the number of worker threads inside the server process (default 1). `--workers 0` means queued runs
  are executed only by remote workers. It does **not** stop the server running target code: a replay
  (`POST /api/replay`, or the MCP replay tool; `run` role, at most `--max-replays` at once) runs the target on the server,
  using the server's `hairspring.toml`, whatever `--workers` says. So does a confirmation, but only when you turn it on
  with `--max-confirmations N` (default 0, off): then any `run` token can start up to N of them at once, each for up to
  two minutes, and the checks it stores are trusted. Leave it off unless every `run` token holder is someone you would
  let move a claim either way. A failure's state is read from its newest finished confirmation (one with no skipped check), so a
  later one replaces the state shown, unless it is passed over because of inconclusive checks (see "The finding" in [determinism.md](determinism.md#confirming-a-failure)); the earlier checks stay stored and listed. The slots are shared, so
  a `run` token can keep every one busy.
- `--config` names the `hairspring.toml` that defines the targets (default `./hairspring.toml`; without one the
  built-in demo targets are offered). Callers of the API choose a target by name only; the commands behind a name
  come from this file, on whichever machine runs the job.
- `--db` is the SQLite results database (default `.hairspring/hairspring.db`, in the directory you start the server
  from).
- Not in v0.1-RC1: `--organisation NAME` (shown in the web UI's top bar), `--max-connections`, `--max-replays` and
  `--trusted-proxy`, `--sign-in-hours` and `--sign-in-idle-hours`; see [`hairspring serve --help`](#reference-serve-options) and [the reverse proxy](#9-reverse-proxy-and-tls)
  below. `--max-confirmations` is also not in v0.1-RC1.

At start the server prints where it is listening. Open the address in a browser for the web UI and sign in with a token.
Everything the server speaks is plain HTTP: put TLS in front of it before the address is reachable beyond one machine.

### Sign-ins to the web UI

Somebody who signs in to the web UI with a token stays signed in, in all tabs of that browser, for 12 hours, or until 4 hours have passed without use.
Not in v0.1-RC1, where each tab asked for the token and kept it.

- `--sign-in-hours N` (or `HAIRSPRING_SIGN_IN_HOURS`), 0 to 168, sets the first time. **0 switches sign-ins off**: each tab then asks for the token and keeps it until it is closed.
- `--sign-in-idle-hours N` (or `HAIRSPRING_SIGN_IN_IDLE_HOURS`), 1 to 168, sets the second.
- A sign-in has its token's role. It is held in the server's memory, so **restarting the server signs everybody out**. Since a token is removed or changed
  only with a restart, no sign-in outlives its token.
- **Several servers behind one address** do not know each other's sign-ins. Send each browser to the same server every time (sticky sessions), or use `--sign-in-hours 0`. Otherwise people
  are asked for the token once or twice more, after which the UI keeps it in the tab for 12 hours. "Sign out everywhere" reaches one server only.
- API clients, agents and workers go on using bearer tokens. A sign-in is not accepted on `/mcp` or `/api/worker/`.
- The cookie is marked `Secure` when the page was opened over `https://`. Over plain `http://` whoever can read the network can take a sign-in over, as they can read the token itself.
- Browsers send cookies to every port of a host name, so give the server a host name of its own. Another service on the same name receives the cookie; it
  is worth nothing without a second value that only the server's own pages have. Do not serve another application under the same name **and** port: it can read that value.

## 5. Remote workers

A worker pulls jobs from a server over HTTP, runs them with its own copy of the engine, and sends the results back.

```bash
export HAIRSPRING_TOKEN=...            # or: --token-file /etc/hairspring/worker-token
hairspring worker --server https://hairspring.example.com --token-file /etc/hairspring/worker-token --name host-a
```

Use `https://`, through the TLS-terminating proxy described [below](#9-reverse-proxy-and-tls), so the token is not sent in
the clear. Given a plain `http://` address that is not loopback, the worker prints
`hairspring-worker: warning: the API token is sent over plain http to a non-local server; use https or a private network`
and carries on (this warning is from the code; it was not seen here, because the runs here used `127.0.0.1`).

Run against a local server, a worker with a valid `run` token prints
`hairspring: worker `host-a` serving http://127.0.0.1:7899` once the server has accepted its registration, and then
shows on the Workers page and in `GET /api/workers` as `"state":"idle"`, `"trusted":false`. When it cannot reach the
server it prints `hairspring-worker: registration failed, retrying: cannot reach the server: ...` and keeps trying.
`--poll-ms` (default 1000) is the wait between polls when the queue is empty.

The `capabilities` a worker reports about itself are not checked by the server. `backends` names the backends whose machine check
(`hairspring doctor --backend ID`) found nothing missing when the worker started, so a host that was set up later shows it only after the
worker is started again. Workers of earlier versions reported `{"backends":["sim"]}` whatever they could run.

### What a worker host for `process` targets needs

A worker runs a job by looking the job's target name up in **its own** `hairspring.toml` and running the command it finds
there. So that host needs (for the Linux x86-64 parts, we haven't run this ourselves):

- Its own `hairspring.toml`, passed with `--config`, that defines every target it should run, under the same names the
  server lists.
- The program under test at the **same absolute path** the target's `command` names, built the same way. A replay of a
  bundle recorded elsewhere is only reliable from the same paths, and for some programs (a JVM, for one) the paths change
  the schedule: see [determinism.md](determinism.md#recorded-environment).
- Hermit installed (`bash scripts/install-hermit.sh install`) and `HAIRSPRING_HERMIT` set to the `hermit` executable in
  the worker's environment.
- The same loader and kernel behaviour for replays. A bundle records hashes of the loader and libc, and a replay on a
  host where they differ is refused or reported as a changed environment. Treat hosts that run replays as a set of
  identical machines.
- A hardware performance counter (see [Pick a machine](#1-pick-a-machine)). Check with `hairspring doctor --process-backend`
  on that host.

### Trusting a remote worker

A remote worker starts **untrusted**: its results are shown, labelled as unverified, and cannot back a claim. Trusting a
worker changes only how its results are labelled and whether they can back a claim; it sends the worker no code. An `admin`
token marks a worker trusted with the API; there is no command-line subcommand for it. Find the worker's id with a `run`
or `admin` token (a `read` token is not shown ids), then post to `/api/workers/<id>/trust` with the JSON body
`{"trusted":true}`:

```console
$ curl -s -H "Authorization: Bearer $ADMIN" http://127.0.0.1:7878/api/workers
{"queue":{"queued":0,"running":0},"workers":[{... "id":"wrk_...","name":"host-a", ... "trusted":false}]}

$ curl -s -X POST -H "Authorization: Bearer $ADMIN" -H 'content-type: application/json' \
    -d '{"trusted":true}' http://127.0.0.1:7878/api/workers/wrk_.../trust
{"ok":true}
```

Run here against a local server: that gave `{"ok":true}` and the worker list then showed `"trusted":true`. `{"trusted":false}`
withdraws trust. A `run` token gets `403` (`this endpoint requires the admin role`), and a body without `trusted` gets `400`
(`missing field `trusted``). The worker's id is a credential for the worker endpoints; do not paste it into chat or tickets.
The trust state is shown on the Workers page ([web UI guide](web-ui.md#the-workers-page)). A `run` token is a trust
domain: give it only to hosts you trust (SECURITY.md).

## 6. PostgreSQL

SQLite is the default and is enough for one server. For a team, or more than one server process, use PostgreSQL by
setting `HAIRSPRING_DATABASE_URL` in the server's environment (and in the environment of `hairspring gc`):

```bash
export HAIRSPRING_DATABASE_URL='postgres://hairspring:PASSWORD@db.internal/hairspring'
hairspring serve --addr 0.0.0.0:7878 --tokens-file /etc/hairspring/tokens --workers 0
```

- `hairspring serve --help` does not list this variable. It is read in `crates/hairspring-cli/src/ctx.rs`, and a `--db`
  value that starts with `postgres://` or `postgresql://` does the same. Prefer the environment variable: a password in
  `--db` is visible in the process list, and the command warns about it.
- `HAIRSPRING_DATABASE_SCHEMA` names the schema to use (default `public`).
- The URL is never printed or logged. A URL that cannot be reached gives
  `error: cannot use the PostgreSQL database: storage error: error connecting to server` (run here, against a closed port).
- The connection has no TLS. Keep PostgreSQL on a private network (SECURITY.md).
- Running against a live PostgreSQL was not done for this page (no PostgreSQL server was available). We haven't run this ourselves.
  `docker-compose.yml` in the repository starts one for you; see [Docker Compose](#12-docker-compose).

Workers do not need the database: they talk to the server over HTTP.

## 7. Keep it running: a systemd unit

A unit for the server. `systemd-analyze verify` (systemd 255, in a container, with a stub executable) accepted it with no
warnings; we haven't run this ourselves, so treat the behaviour as untested. The server unit uses systemd's sandboxing options
(`NoNewPrivileges`, `ProtectSystem=strict`, `ProtectHome`, `PrivateTmp`, and write access only to the data directory),
which keep the process from writing anywhere else. It uses `--workers 0`, so the server itself runs no queued jobs and
workers on other hosts do the work; leave `--workers 0` out to run jobs inside the server (the default is one thread).
A replay still runs target code on the server in either case, using the server's `hairspring.toml`. The server unit sets
no `HAIRSPRING_HERMIT`, and under `ProtectSystem=strict` and `ProtectHome=yes` a replay of a **process** bundle was not tested:
if you want such replays on the server, add `Environment=HAIRSPRING_HERMIT=...` and expect to loosen the hardening
(Hermit may need paths the options restrict). Simulation and `wasm` replays do not involve Hermit.

```ini
# /etc/systemd/system/hairspring.service
[Unit]
Description=Hairspring server
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
User=hairspring
Group=hairspring
StateDirectory=hairspring
WorkingDirectory=/var/lib/hairspring
ExecStart=/usr/local/bin/hairspring serve \
    --addr 127.0.0.1:7878 \
    --tokens-file /etc/hairspring/tokens \
    --config /etc/hairspring/hairspring.toml \
    --db /var/lib/hairspring/hairspring.db \
    --workers 0
Restart=on-failure
RestartSec=5
# Send SIGTERM to the server only, not to every process in the unit (see below).
KillMode=mixed
# Well above --max-connections (512 by default) plus 128.
LimitNOFILE=4096
# Sandboxing: the process may write only to its data directory.
NoNewPrivileges=yes
ProtectSystem=strict
ProtectHome=yes
PrivateTmp=yes
ReadWritePaths=/var/lib/hairspring

[Install]
WantedBy=multi-user.target
```

systemd stops the unit with SIGTERM, and `hairspring serve` treats SIGTERM like Ctrl-C: it stops accepting requests,
ends a confirmation that is running between checks, and exits. With the default `KillMode=control-group` systemd sends
that SIGTERM to every process in the unit at once, so the Hermit run in progress is killed too. The server does not judge a
run that ended with the stop: that check is stored skipped, as for Ctrl-C, so the confirmation is unfinished and the
finding stays where the last finished confirmation left it. This depends on the server hearing the stop within half a
second of the Hermit process dying; with the default mode both signals are sent together, which is well inside that,
but a stop that reaches the server later is not noticed and the killed run counts as a miss. The strict verify has no
such handling. With `KillMode=mixed`, as in the unit above, SIGTERM goes to the server alone: the run in progress
finishes (which takes up to the target's trial time): a matched rerun is stored inconclusive, a replay that reproduced is
stored pass, and checks that did not run are skipped (the experimental dhyve backend ends the run in progress instead, and does not count it); then the server exits, with no window to depend on. Any processes still left after that
get SIGKILL, so keep `TimeoutStopSec` at its default or raise it above your targets' trial timeout, or systemd will
send SIGKILL first and nothing is stored. The unit was edited for `KillMode=mixed` after `systemd-analyze verify` was
run on it, and was not run through systemd again; the behaviour of both modes is from systemd's documentation, and was
checked here only with a test that signals the server and a fake Hermit together. A run that was given more than 600 seconds is
waited for only until its trial in progress has ended: see [long runs](#runs-of-more-than-ten-minutes).

`/etc/hairspring/tokens` must be owned by the `hairspring` user and readable by nobody else (mode 600), as created in
[the token section](#3-create-tokens). The server listens on loopback; the worker's `--server` address is the proxy's
public `https://` name, which forwards to that port ([reverse proxy](#9-reverse-proxy-and-tls)). A worker sends its results to the
server and does not use `--db` (the code does not open the database), so the unit omits it. For PostgreSQL add
`EnvironmentFile=/etc/hairspring/server.env` with a `HAIRSPRING_DATABASE_URL=...` line in it, mode 600, and drop `--db`.

A unit for a worker (checked the same way). It has **no** sandboxing options on purpose: for process targets, Hermit
traces the program under test and may need things those options take away (a writable temporary directory, other
paths, ptrace itself). Whether a sandboxed worker still runs process targets was not tested, so the worker unit is left
as the minimum. If you want to limit what a worker can touch, which is what [SECURITY.md](../SECURITY.md#hardening-checklist-for-a-deployment)
asks for ("give workers only the filesystem access their targets need"), start from this unit, add options one at a
time, and run `hairspring doctor --process-backend` and a real run after each:

```ini
# /etc/systemd/system/hairspring-worker.service
[Unit]
Description=Hairspring worker
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
User=hairspring
Group=hairspring
StateDirectory=hairspring-worker
WorkingDirectory=/var/lib/hairspring-worker
# Only for workers that run process targets.
Environment=HAIRSPRING_HERMIT=/opt/hermit/bin/hermit
ExecStart=/usr/local/bin/hairspring worker \
    --server https://hairspring.example.com \
    --token-file /etc/hairspring/worker-token \
    --config /etc/hairspring/hairspring.toml \
    --name %H
Restart=on-failure
RestartSec=5
# Send SIGTERM to the worker only, so that the trial in progress can finish (see "Stopping a worker" below).
KillMode=mixed
# Longer than your longest trial, or systemd ends the worker before it has given its run back. The default is 90 seconds.
TimeoutStopSec=300

[Install]
WantedBy=multi-user.target
```

Then `sudo systemctl daemon-reload && sudo systemctl enable --now hairspring`. Whether a worker for
process targets should run as `User=hairspring` or as root is not settled by the documentation: see
[Root or not?](#10-root-or-not-for-process-target-workers).

## 8. Logs, backups, upgrades and retention

**Logs.** Startup lines go to standard output; warnings and internal errors go to standard error. The server writes no
request log that this page knows of. Under systemd both streams reach the journal (`journalctl -u hairspring`). Internal errors are logged on the server and reported to callers generically (SECURITY.md).

**Backups.** Everything the server knows is in the results database.

```bash
# SQLite: SQLite's online backup (made for a database that is in use; not tried here against a busy server).
(umask 077; sqlite3 .hairspring/hairspring.db ".backup 'hairspring-backup.db'")

# PostgreSQL. Keep the password out of the process list: put it in ~/.pgpass (mode 600) or a file named by
# PGPASSFILE, then pass no password on the command line.
(umask 077; pg_dump -h db.internal -U hairspring hairspring > hairspring-backup.sql)
```

The SQLite command was run: it produced a database that `hairspring --db hairspring-backup.db results` reads back. The
backup holds your results, so it is created readable by its owner only (`umask 077`); copy it off the machine the same way. Bundle files that `hairspring test` writes to `.hairspring/bundles` are separate files; copy
that directory too if you rely on them. Tokens and `hairspring.toml` are not in the database: back those up separately.

**Upgrades.** Back up first, stop every server and worker, upgrade them all, then start them. A newer build migrates the
database in place and an older build then refuses it. The CLI has no downgrade command: to go back, restore the backup. Details and
the exact error are in [upgrading.md](upgrading.md#the-schema-version-error).

### Retention: `hairspring gc`

Stored runs pile up over time. `hairspring gc` (not in v0.1-RC1) reports what it could remove, and it removes nothing unless you ask:

```bash
hairspring gc --older-than 30d
```

The report lists the runs (by state), failures, stored check results, trials, events, jobs, trial trees, stored blobs
with their size, and the bundle files in `.hairspring/bundles` that it would delete. It also says what it's leaving alone
and why. This command changes nothing. Its last line gives the arguments that remove exactly what it showed, for example:

```text
nothing was removed. To remove exactly these 2 runs, run again with --apply --cutoff 1791256734719 --expect-runs 2 --expect-digest 5def881df86a09f0.
```

Repeat the command with those arguments:

```bash
hairspring gc --older-than 30d --apply --cutoff 1791256734719 --expect-runs 2 --expect-digest 5def881df86a09f0
```

`--cutoff` is the report's cutoff (milliseconds since 1970, UTC), so the same runs count as old. `--expect-runs` and
`--expect-digest` are the number of runs and a digest of their ids. If any of the three is missing, or the runs found
aren't the runs the report showed, nothing is removed and the exit status is 2. If a run stops qualifying while
Hairspring is removing it (because a job was queued for it, say), Hairspring keeps it, says why under "kept when
removing", and exits 2. These are the other options:

| Option | Meaning |
|---|---|
| `--older-than 30d` | Required. A whole number and `h`, `d` or `w`. Measured from when the run finished (from its creation, if it never did), by this computer's clock |
| `--cutoff T` | Use the cutoff a report printed instead of taking the time again. It may not be later than `--older-than` allows |
| `--state passed,error,cancelled` | The states to remove (`inconclusive` is also accepted). By default it leaves failed runs alone, because they hold the evidence, and it leaves inconclusive runs alone, because one may hold the only record of an UNPROVEN trial. Add `failed` or `inconclusive` to include them. A sweep over a named range that ended early is stored as `inconclusive`, so the default keeps it. One stored by an older version is `passed`, and the default removes it although `show` calls it INCONCLUSIVE |
| `--bundle-dir DIR` | Where bundle files are looked for (default `.hairspring/bundles`, as for `hairspring test`) |
| `--json` | One JSON document instead of text |

Hairspring never removes queued or running runs, or runs with a queued or running job. It removes a trial tree whole or
keeps it whole. The command works the same on SQLite and PostgreSQL (`HAIRSPRING_DATABASE_URL`).

There are a few things it doesn't do. The database file doesn't shrink. SQLite reuses the space, and you can run `VACUUM`
to give it back. It never touches files outside the bundle directory, and it never follows a symbolic link. Run `--apply`
when no worker is running jobs. If a failure turns up while `gc` runs, and its bundle text is identical to one being
removed, it can be left without its stored bundle. The report takes no lock that a server or worker waits for, so its
counts are an estimate as of the moment it read them, and `--apply` checks everything again. An apply holds its locks in
short batches, but each batch reads the whole trials table, so on a large store, run it off-peak. Only one `gc` can run
against a database at a time. A second one says "another hairspring gc is running against this database", changes nothing
and exits with status 2. After a removal, the web UI and API answer 404 for that run, and the UI says "This run does not
exist here. It may have been removed." It doesn't yet say that retention removed it. See
[Retention](architecture.md#retention-hairspring-gc) for the rules and the failure cases.

## 9. Reverse proxy and TLS

There is no built-in TLS. Put a TLS-terminating reverse proxy (nginx, Caddy, or a load balancer) in front of the server,
bind the server to loopback or a private address, and let only the proxy reach it. The nginx and Caddy configurations,
including the event-stream timeouts, are in SECURITY.md under
[Running behind a reverse proxy](../SECURITY.md#running-behind-a-reverse-proxy); they are not repeated here so that
there is one copy.

In short: without `--trusted-proxy` the server counts every request under the address it is connected from, so every
caller behind a proxy shares one rate-limit allowance. With `--trusted-proxy ADDR[,ADDR...]` (not in v0.1-RC1; also
`HAIRSPRING_TRUSTED_PROXY`) the server reads the right-most `X-Forwarded-For` entry that is not itself a listed proxy,
but only on connections that come from a listed proxy. Configure the proxy to **overwrite** `X-Forwarded-For` with the
address it saw, list only proxies you control, and keep the server's port unreachable except through them.

Signing in to the web UI needs to know that the request comes from the server's own page. Over `https://` the browser says so. Over plain `http://` the server compares the `Origin` and `Host`
headers, so a proxy must pass on `Host` with its port: in nginx, `proxy_set_header Host $http_host;` when the port is not 80, since `$host` has no port. If the two
differ no sign-in is made, and the UI keeps the token in the tab instead. The UI cannot be served under a path prefix.

## 10. Root or not, for process-target workers

The documentation says two things that do not fit together, and this page does not choose between them:

- [quickstart.md](quickstart.md#what-you-need) says: "The measurements behind this project ran Hermit as root. Running it
  as an unprivileged user was not tested."
- [SECURITY.md](../SECURITY.md#known-limitations-read-these) says to run workers as an unprivileged user and protect
  `hairspring.toml`, because process targets execute its commands with the server's privileges; its hardening checklist
  says "Run the server and workers as unprivileged users". The provided Docker image runs as an unprivileged user
  (uid 10001), and it contains no Hermit.

The server runs target code in three ways: its own worker threads (`--workers`, default 1), replays (`POST /api/replay`
and the MCP replay tool, `run` role, at most `--max-replays` at once) and, only when `--max-confirmations` is above 0,
confirmations (`POST /api/failures/{id}/confirm`, `run` role), which use the server's `hairspring.toml`. So the
advice to run the server unprivileged applies in every case, including `--workers 0`.

For a worker that runs `process` targets under Hermit, the unprivileged case has not been tested, and whether to run it
as root is your decision as the machine's owner. Know the consequence: a worker run as root runs every command in its
`hairspring.toml` as root whenever anyone holding a `run` token queues a run of that target. The example worker unit above
uses an unprivileged user as the checklist says; change `User=` knowing it is untested.

## 11. Security checklist

[SECURITY.md](../SECURITY.md#hardening-checklist-for-a-deployment) has the list. In short: generate tokens with
`hairspring token`, keep them out of command lines, terminate TLS in front of the server, keep PostgreSQL private, give
`read` tokens to anything that only analyses, keep `hairspring.toml` under review, give workers only the filesystem access
their targets need (the worker unit above is deliberately not sandboxed, see [section 7](#7-keep-it-running-a-systemd-unit)),
raise the file-descriptor limit above `--max-connections` plus 128, give the proxy its own per-client connection and rate
limits, and name your reverse proxy with `--trusted-proxy`.

## 12. Docker Compose

`docker-compose.yml` starts PostgreSQL, one server and two workers:

```bash
cp .env.example .env          # then replace every value; tokens must be at least 16 characters
docker compose up --build -d
```

(We haven't run this ourselves: we didn't start the stack for this page.) What to know before you rely on it:

- The image contains the `hairspring` binary and the simulated Dapr sidecar only. It has **no Hermit and no
  `hairspring.toml`**, so out of the box the workers run only the built-in simulation targets. `process` targets need
  workers on Linux x86-64 hosts with Hermit, as in [Remote workers](#5-remote-workers).
- Remote workers start untrusted, so results from the compose workers are labelled unverified until an admin trusts each
  worker ([Trusting a remote worker](#trusting-a-remote-worker)).
- The server is published on `127.0.0.1` only. Put a TLS-terminating proxy in front before exposing it.
- Generate the token values with `openssl rand -hex 24`, as `.env.example` says. The image runs as an unprivileged user.
- `hairspring --version` inside an image built without the build arguments in the Dockerfile prints `(unknown)` for the
  commit.

## Runs of more than ten minutes

A server holds every run to 600 seconds. `hairspring serve --max-run-secs SECS` sets another limit, up to 86400 (one day).
Only whoever starts the server can set it: a caller of the API, the MCP endpoint or the web UI is told the limit, and a
request for more is held to it. A target's own `wall_secs` still applies to a run that names no time limit.

Know this before you raise it:

- **A run keeps one worker for as long as it takes.** Anyone with a `run` token can keep a worker busy for the whole limit,
  and every worker by starting as many runs. Other runs wait in the queue meanwhile. Give `run` tokens accordingly, or
  start more workers. Anyone with a `run` token can also cancel a run.
- **A run that is started again begins at its first seed.** When its worker is lost, a run is given to another worker, at
  most three times in all; losing the third worker, or stopping its server, ends the run as an error. The new attempt has the whole time limit again, and its trials replace those of the attempt
  before; only the failures that were already found are kept. So a run of eight hours that loses its worker after seven starts from nothing.
- **Stopping the server.** A run that was given 600 seconds or less is finished before the server stops, as before. One that
  was given more goes back to the queue after the trial in progress, and begins again at its first seed when a server or a
  worker takes it. That counts as one of the three times. Some backends notice the stop only after a group of trials, and
  a target with a long `trial_timeout_secs` can make that wait long too. The experimental dhyve backend ends such a run's trial at once instead.
- A run keeps the time limit it was accepted with, also when the server is started again with a lower one.
- A worker on another machine must be as new as the server: an older one stops a run after 600 seconds. It keeps the
  result of a run for a server it cannot reach for as long as the run took, at least two minutes and at most one hour.
- **A finished result can still be refused** when the server could not be reached for longer than the time in the next section. The
  run is then given to the next free worker, also one of the server's own, which begins at the first seed. What the first
  worker sends after that is refused, and its work is lost, except for failures stored before.

### How long a lost worker goes unnoticed

The server gives a run to another worker when it has not heard from the run's worker for a while. How long depends on the worker:

| Worker | The server waits |
|---|---|
| On another machine (`hairspring worker`) | a tenth of the time the run has gone on, at least two minutes and at most 30 |
| One of the server's own (`--workers`), or `hairspring test` | two minutes |

- So the server can be away for 6 minutes when a run on another machine has gone on for an hour, and for 30 after five hours, and the run
  goes on and keeps its result. The time counts from the worker's last sign of life, which it gives at least every 30 seconds.
- The price is that a worker on another machine that is really gone is noticed as late as that. Until then its run
  does not go on, and the Workers page shows the worker as Busy. A worker that you stop in the ordinary way is not lost: see the next section.
- A server's own workers end with the server, so after a crash their runs go to another worker after two minutes. They also lose a run
  when it is the PostgreSQL database that is away for more than two minutes.

### Stopping a worker

Stop `hairspring worker` with Ctrl-C (SIGINT) or with SIGTERM, which is what a service manager sends:

- **The first signal** lets the trial in progress finish. The worker then gives its run back to the queue and ends with exit status 0,
  and another worker can take the run straight away (the run's page says running meanwhile). The worker prints one line that says so. A worker without a run stops at once.
- **A second signal**, either of the two, ends the worker immediately. So does SIGKILL. Its run then waits as for a lost worker.
  The trial in progress is not ended with it: outside a service manager that cleans up, it can go on with no time limit, so look for it and end it yourself.
- The run begins again at its first seed, and being given back counts as one of its three times: a run that is given
  back the third time ends as an error. A run that stops at its
  first failure, and finds it in the trial in progress, is finished instead. One that would have passed is given back, even when that was its last trial.
- **A long trial delays the stop**, by up to the target's `trial_timeout_secs`; with `parallelism` the trials that run together all finish.
  A run that stops at its first failure reruns it and stores it first. A sweep is given back: its failed trials stay listed until the next attempt
  replaces them, and that attempt makes their failure records again. If the server cannot be reached, the worker tries for two more minutes to
  give the run back, and for longer to deliver the result of a run that was finished.
- **A service manager's own time limit may cut it short.** systemd sends SIGKILL after `TimeoutStopSec`, 90 seconds by default, and a container runtime
  often after 10. Set that limit above your longest trial, or the worker counts as lost.
- Ctrl-C in a terminal does not reach the trial, which runs in a process group of its own. systemd's default
  `KillMode=control-group` does signal it, so the unit above sets `KillMode=mixed`. Without that, a Hermit trial that dies of the signal
  is not recorded as a failure and the run is given back, if the worker hears the stop within half a second of the trial's end. A program that
  handles the signal and exits with an error is still recorded as a failure, and other kinds of process target have no such check.

## A message when a run ends

The server can send one signed HTTP `POST` to one address of yours when a run ends. It is off unless whoever starts the
server sets it; no caller of the API can turn it on, change it or see the whole address.

```bash
openssl rand -hex 32 > /etc/hairspring/webhook-secret      # mode 600, owned by the service user
export HAIRSPRING_WEBHOOK_URL='https://hooks.example.com/hairspring'
hairspring serve --webhook-secret-file /etc/hairspring/webhook-secret --public-url https://hairspring.example.com
```

- `--webhook-url` sets the address too, but other users of the machine can read a command line, so use the environment variable
  for an address with a key in it. It must be `https://`. `http://` is accepted only for this machine (a loopback address).
  An address with a user name or password is refused.
- The secret is needed: at least 16 characters, from the file or from `HAIRSPRING_WEBHOOK_SECRET`. It is never logged or shown.
- `--webhook-on failed`, the default, sends for runs that failed or ended in an error. `all` sends for every run, cancelled ones
  included.
- `--public-url` is the start of the link in the message. The default is the address the server listens on; it is needed
  when that is `0.0.0.0` or `[::]`.

The message is this and nothing else (an example):

```json
{"run_id":"run_…","target":"checkout","status":"failed","counts":{"trials":120,"inconclusive":2,"steps":0,"failures":1},"link":"https://hairspring.example.com/runs/run_…"}
```

`status` is the run's state: `passed`, `inconclusive`, `failed`, `error` or `cancelled`. There is no output of a program in it, no error
text, no seed and no token; whoever follows the link needs a token as usual.

**Check the signature.** `Hairspring-Timestamp` holds the time of sending, in seconds since 1970, and `Hairspring-Signature` holds `v1=` and
the HMAC-SHA256, in hex, of the timestamp, a full stop and the body as it was sent. In Python:

```python
import hashlib, hmac, time

def is_genuine(secret: bytes, timestamp: str, signature: str, body: bytes) -> bool:
    expected = "v1=" + hmac.new(secret, timestamp.encode() + b"." + body, hashlib.sha256).hexdigest()
    return hmac.compare_digest(expected, signature) and abs(time.time() - int(timestamp)) < 300
```

The secret is used without spaces or line ends around it, so strip what you read from the file. A message can arrive twice (its
answer was lost, say), so treat a second one for the same run as the first.

**Delivery.** An answer of 200 to 299 counts as delivered. Each attempt may take 5 seconds. After no answer, or 408, 429 or 500 and above, it is
tried again after 5 seconds and once more after 30; any other answer is final. A redirect is not followed. Messages are sent one
after another from a queue of their own, so a slow receiver never holds up or fails a run. What is not delivered is dropped: it is one
line in the server's log, and an admin sees it on the Workers page and in [`GET /api/webhook`](api.md#get-apiwebhook). The queue is in
memory, at most 256 runs long. A server that stops tries each waiting message once, for about 5 seconds in all; one
that is killed sends nothing more. The server that ends
a run sends its message, so give each server on one database these settings. Runs that end in `hairspring test` send nothing.

**What you must trust.**

- The server sends wherever you point it, also to an address inside your network that it can reach and others cannot. Only
  someone who can set its flags or its environment can choose that, so protect the unit file and the environment file.
- The receiver learns the names of your targets, when runs fail and the address of this server. Anyone who can start a run can
  cause a message, so a `run` token can make the receiver busy.
- Anyone with the secret can make a message that looks genuine. Act on a message by asking the server, not by what it says.
- Certificates are checked against the public authorities built into Hairspring, not those of the machine, so a receiver with a private one is
  refused. An `https://` message goes through the proxy that the server's environment names (`HTTPS_PROXY` and the like), if any.

## Reference: serve options

From `hairspring serve --help` on a build of `main`:

| Option | Meaning |
|---|---|
| `--addr ADDR` | Address to listen on (default `127.0.0.1:7878`). Non-loopback needs tokens |
| `--config FILE`, `--db PATH` | Target configuration, and the SQLite results database |
| `--workers N` | Worker threads inside this process; 0 means remote workers only (default 1) |
| `--rate-limit N` | Requests per minute per caller; 0 disables (default 1200) |
| `--register-limit N` | Workers one token may register per hour; 0 disables (default 100; counted in memory) |
| `--tokens-file FILE` | `token:role` or `token:role label` lines, an alternative to `HAIRSPRING_TOKENS` |
| `--max-connections N` | Open connections at once, 1 to 1000000 (default 512). Not in v0.1-RC1 |
| `--max-replays N` | Replays at once, 1 to 64 (default 2). Not in v0.1-RC1 |
| `--max-confirmations N` | Confirmations a `run` token may start from the web UI or `POST /api/failures/{id}/confirm`, at once, 0 to 4 (default 0, which turns it off). Each runs a failure's `process` target, or its `compose` target on the experimental [dhyve backend](experimental-dhyve-backend.md) (off by default, not covered by the support matrix), on this server for up to two minutes, and its checks are trusted like the server's own workers'; see [SECURITY.md](../SECURITY.md#known-limitations-read-these). Not in v0.1-RC1 |
| `--max-run-secs SECS` | Longest time limit a run started through this server may be given, 1 to 86400 (default 600). See [long runs](#runs-of-more-than-ten-minutes). In no release yet |
| `--webhook-url URL`, `--webhook-secret-file FILE`, `--webhook-on failed\|all` | Send one signed message when a run ends (also `HAIRSPRING_WEBHOOK_URL`, `HAIRSPRING_WEBHOOK_SECRET`). Off by default; see [a message when a run ends](#a-message-when-a-run-ends). In no release yet |
| `--public-url URL` | Address under which people open this server, for the link in that message. In no release yet |
| `--organisation NAME` | Name shown in the web UI's top bar (also `HAIRSPRING_ORGANISATION`). Not in v0.1-RC1 |
| `--trusted-proxy ADDR[,ADDR...]` | Proxies whose `X-Forwarded-For` is read (also `HAIRSPRING_TRUSTED_PROXY`). Not in v0.1-RC1 |
| `--sign-in-hours HOURS` | Hours until a browser signed in to the web UI is asked for a token again, 0 to 168; 0 keeps no sign-ins (default 12; also `HAIRSPRING_SIGN_IN_HOURS`). Not in v0.1-RC1 |
| `--sign-in-idle-hours HOURS` | Hours without use that end a sign-in earlier, 1 to 168 (default 4; also `HAIRSPRING_SIGN_IN_IDLE_HOURS`). Not in v0.1-RC1 |
