# HTTP API reference

`hairspring serve` serves a REST API under `/api`, a Model Context Protocol endpoint at `/mcp` and the web UI at `/`.
The web UI is a client of this API, so anything it shows you can be read by a script. This page is the reference for the
REST endpoints: who may call each one, what comes back, and how it fails. The MCP tools are listed in the
[README](../README.md#for-ai-agents-mcp). What the server does behind the endpoints (jobs, workers, storage) is in
[architecture.md](architecture.md); what it defends against is in [SECURITY.md](../SECURITY.md).

Every example below was run against a scratch `hairspring serve` with scratch tokens. Where a reply is long, the
example keeps the fields it is about and says so. JSON object keys come back in alphabetical order, as in the examples.

```bash
hairspring serve --addr 127.0.0.1:7878 --tokens-file tokens   # one `token:role` line each; tokens are 16+ characters, no whitespace
export TOKEN=...                                               # one of those tokens
curl -s -H "Authorization: Bearer $TOKEN" http://127.0.0.1:7878/api/me
```

## Authentication and roles

Every `/api/` endpoint except `GET /api/health` needs `Authorization: Bearer <token>`. (The web UI, once signed in, sends a [session](#apisession) instead; a script should not.) A token has one role, and each
role includes the ones before it:

| Role | May |
|---|---|
| `read` | look at targets, runs, failures, trials, properties, workers and bundles; search; follow a run's events |
| `run` | also start, cancel and replay runs and sweeps, and act as a worker (`/api/worker/...`) |
| `admin` | also change a worker's trust |

Create a token with `hairspring token --role read|run|admin`; it prints the line to give the server
(`HAIRSPRING_TOKENS=token:role`, or one `token:role` per line in `--tokens-file`) and, for a worker, the bare
token (`HAIRSPRING_TOKEN`). A token must be at least 16 characters with no whitespace; `serve` refuses a shorter one,
and `hairspring token` generates valid ones. `serve` warns when the tokens file is readable by other users (mode 644);
run `chmod 600` on it. A server with no tokens is in **open mode**: it listens only on a loopback address, accepts
only same-origin local requests (anything else is a 403), and treats every caller as `admin`.

A missing or wrong token is a `401` with a `WWW-Authenticate: Bearer` header; a token whose role is too low is a `403`
that names the role:

```text
$ curl -s -i http://127.0.0.1:7878/api/me
HTTP/1.1 401 Unauthorized
www-authenticate: Bearer
...
{"error":"a valid bearer token is required"}

$ curl -s -X POST -H "Authorization: Bearer $READ_TOKEN" -H 'content-type: application/json' \
    -d '{"target":"pubsub-buggy"}' http://127.0.0.1:7878/api/runs
{"error":"this endpoint requires the run role"}
```

### Endpoints and the role each needs

Roles are checked in the handler, from the router in `crates/hairspring-server/src/lib.rs`.

| Method and path | Role | What it does |
|---|---|---|
| `GET /api/health` | none | `{"status":"ok","version":"0.1.0"}`; adds `organisation` for a caller with a valid token (see below) |
| `GET /api/me` | any valid token | who the server takes you to be, and what you may do |
| `POST /api/session` | any valid token | [sign a browser in](#apisession); used by the web UI |
| `DELETE /api/session` | the browser's own sign-in | sign this browser out |
| `DELETE /api/session/all` | any valid token, or a sign-in | sign out every browser that signed in with the same token |
| `GET /api/targets` | `read` | the targets the server can run (its configuration and the built-in ones), with their budgets, the backend that runs each one and what it can do |
| `GET /api/runs` | `read` | runs, newest first, with [paging and filters](#paging-and-filters) |
| `POST /api/runs` | `run` | start a search or a sweep |
| `GET /api/runs/{id}` | `read` | one run, with its failures; each has the `seed` its bundle runs, as a string, left out when the bundle cannot be read |
| `POST /api/runs/{id}/cancel` | `run` | cancel a queued or running run |
| `GET /api/runs/{id}/points` | `read` | experimental: whether other seeds can be run from a moment of the run's trials, and the branches there are |
| `POST /api/runs/{id}/points` | `run` | experimental: run other seeds from a moment of a trial |
| `POST /api/runs/{id}/experiments` | `admin` | [experimental](#apirunsidexperiments): run one command, or read one file out, in a copy of a trial's machine; off unless the server was started with `--allow-exec` |
| `GET /api/runs/{id}/experiments`, `GET /api/experiments/{id}`, `GET /api/experiments/{id}/file` | `admin` | experimental: the records of these, one with its answer, and the bytes of a file that was read out |
| `GET /api/runs/{id}/events` | `read` | the run's events as a server-sent event stream |
| `GET /api/runs/{id}/properties` | `read` | the property table (parameters `status`, `kind`, `q`, `sort`, `cursor`, `limit`) |
| `GET /api/runs/{id}/properties/{idx}` | `read` | one property, with a page of seeds |
| `GET /api/runs/{id}/trials` | `read` | judged trials (parameters `verdict` (`pass`, `violation`, `inconclusive`, `cut`, `unusable` or `infra`; `cut` is its own value, never listed under `inconclusive`), `fails`, `hits`, `misses`, `degraded`, `perturbing`, `fp`, `seed`, `cursor`, `limit`); `refused` is true for a trial whose record broke a rule, of which only the number, seed, verdict and reason were kept |
| `GET /api/runs/{id}/trials/{seq}` | `read` | [one trial](#get-apirunsidtrialsseq); `output_omitted_bytes` is what was cut from the middle of each kept stream, and `output_incomplete` is true, and otherwise left out, when more was or may have been lost before it was recorded |
| `GET /api/runs/{id}/trials/{seq}/output/{stream}` | `read` | a trial's kept output as a plain-text download; `?service=N` for the N-th other service of a trial that ran several |
| `GET /api/runs/{id}/output/search?q=...` | `read` | [the lines of the run's kept output that have a text](#searching-a-runs-output) |
| `GET /api/runs/{id}/output/seeds?q=...` | `read` | [which trials have the text, which do not and which cannot be told](#searching-a-runs-output) |
| `GET /api/runs/{id}/strip` | `read` | the seed strip: one code per trial |
| `GET /api/runs/{id}/coverage` | `read` | cumulative coverage over trials |
| `GET /api/runs/{id}/bugs` | `read` | experimental: the run's failures, [each way of failing once](experimental-bugs.md) |
| `GET /api/runs/{id}/bugs/earlier` | `read` | experimental: [those ways beside the earlier runs of the target](experimental-bugs.md#beside-the-earlier-runs-of-the-target); `?with=RUN_ID` chooses the run to compare with |
| `GET /api/targets/{name}/history` | `read` | experimental: [the target's properties over its 12 newest finished runs](experimental-bugs.md#the-properties-of-a-target-over-its-runs) |
| `GET /api/runs/{id}/report?format=junit` or `sarif` | `read` | [a finished run as a JUnit or SARIF file](#a-runs-report-as-a-file) |
| `GET /api/search?q=...` | `read` | [find an id or a name](#get-apisearchq) |
| `GET /api/problems` | `read` | experimental: [each thing that failed, once for each target over all its runs](experimental-bugs.md#problems-each-thing-that-failed-over-all-runs); `?target=NAME` for one target, with `limit` (at most 100) and `cursor` |
| `GET /api/problems/{problem}?target=NAME` | `read` | experimental: the runs of the target that have one of them |
| `GET /api/failures` | `read` | failures, newest first, with [paging and filters](#paging-and-filters) |
| `GET /api/failures/{id}` | `read` | one failure: its steps and bundle, and the `seed` the bundle runs, as a string; left out when the bundle cannot be read |
| `GET /api/failures/{id}/checks` | `read` | the failure's stored confirmation checks and where they leave it |
| `GET /api/failures/{id}/confirm` | `read` | whether a [confirmation started from the API](#post-apifailuresidconfirm) is running |
| `POST /api/failures/{id}/confirm` | `run` | [confirm a failure on the server](#post-apifailuresidconfirm); off unless the server was started with `--max-confirmations` |
| `GET /api/bundles/{hash}` | `read` | a stored bundle as text |
| `POST /api/replay` | `run` | [replay a bundle](#post-apireplay) |
| `GET /api/webhook` | `admin` | [the message sent when a run ends](#get-apiwebhook), and which did not arrive |
| `GET /api/workers` | `read` (worker ids from `run`) | [the workers and the queue](#get-apiworkers) |
| `POST /api/workers/{id}/trust` | `admin` | [set whether a worker is trusted](#post-apiworkersidtrust) |
| `POST /api/worker/register` | `run` | a remote worker registers; the reply holds its secret |
| `POST /api/worker/lease`, `/api/worker/jobs/{job}/progress`, `/complete`, `/fail`, `/trials`, `/inputs`, `/heartbeat` | `run`, plus the worker's secret | the worker protocol; used by `hairspring worker`, not by hand (see [architecture.md](architecture.md#job-lifecycle)) |
| `POST /mcp` | any valid token | one JSON-RPC message per request; each tool checks its own role (`start_run`, `replay_bundle` and `cancel_run` need `run`, the others `read`) |

The role is checked inside each handler, after the body of a `POST` has been read. A caller whose role is too low that
sends a malformed body to `POST /api/runs` or `POST /api/worker/register` therefore gets a 400 before it would get the
403 (checked: a `read` token sending `{"seed":1}` to either gets a 400 naming the missing field). A token that is
missing or wrong is refused with 401 before any body is read.

A request for an id the server does not know, or whose text is not an id, is a `404` (`{"error":"not found"}`).

### `GET /api/health`

```text
$ curl -s http://127.0.0.1:7878/api/health
{"status":"ok","version":"0.1.0"}
```

With `hairspring serve --organisation "Acme Ltd"` (or `HAIRSPRING_ORGANISATION`) the reply has an `organisation` field
for a caller with a valid token, and for anyone when the server has no tokens. A health request that carries a token is
counted against the rate limit like other requests; a request without an `Authorization` header is never limited and
never refused. The rules are in [architecture.md](architecture.md#job-lifecycle) ("Requests to `/api/`") and
[SECURITY.md](../SECURITY.md).

## `GET /api/targets`

Role `read`. The targets this server's configuration and built-in registry define, in name order:

```json
{"targets":[{"backend":"hermit","budget":{"max_steps":200000,"max_trials":200,"wall_secs":60},"capabilities":{"confirm":true,"fault_injection":false,"multi_process":true,"replay":true,"shared_start":false,"shrink":false,"snapshot_branch":false,"strict_verify":true},"description":"","kind":"process","name":"checkout"},{"backend":"sim","budget":{"max_steps":200000,"max_trials":200,"wall_secs":60},"capabilities":{"confirm":false,"fault_injection":false,"multi_process":false,"replay":true,"shared_start":false,"shrink":true,"snapshot_branch":false,"strict_verify":false},"description":"Lease-based lock service; a paused client writes after its lease expired (split brain)","kind":"sim","name":"lock-lease"}]}
```

(Two of the targets, from a scratch server whose config defined only `checkout`.) `name`, `kind`, `description` and
`budget` are as they always were. `backend` and `capabilities` were added later and are additive:

- `backend` is the id of the backend that runs the target: `sim`, `wasm`, or for a `process` target the `backend` key
  of its config, `hermit` when it names none.
- `capabilities` says what that backend can do with a target of this kind: `replay`, `confirm`, `shrink`, `strict_verify`, `snapshot_branch`,
  `fault_injection`, `multi_process`, `shared_start`, each `true` or `false`. A flag is `true` only if the backend has the feature.
  `snapshot_branch` means that other seeds can be started from a moment of a trial, and `fault_injection` that a run can put faults between
  the target's services. Both are experimental and only targets of the `dhyve` backend have them: a `process` target the first, a `compose` target both.
  The flag says that the target can have it, not that it is switched on: that is `branch_points` and `faults` of the target.
  `shared_start` means that every trial of a run starts from one state that is saved before the first of them. An older server does not send it.
  The flags describe the backend, not the machine the server runs on. The value is `null` when this server's engine has no
  backend registered for the target (a worker that has one can still run it), so `null` means "not registered here", not "no".
- `budget` is what the target's runs are held to on this server: a longer `wall_secs` in the configuration is shown as the server's own limit.
- `confirm_wall_secs` is there only when the backend states how long one confirmation gets there, in seconds, in place of the server's
  usual time in `GET /api/me`. Only the experimental `dhyve` backend does.
- `dhyve` is there only for a target of the experimental `dhyve` backend: its guest's `memory_mib`, `branch_limit` and
  `checkpoint_at` (`start` or `ready`), and `ready_timeout_secs` when that is `ready`, with the defaults filled in. A
  `compose` target with faults (experimental) also has `faults`, with the keys of its table. It never names a path on the host.
- `services` is there only for a target that starts several services in one machine (`kind = "compose"`, experimental): each with its
  `name`, the `networks` it is on and the services it starts `after`, each of those with `until` (`started`, `healthy`, or `completed`: ended
  with 0). The one with `"test":true` is the test, which starts when all others are ready. For the project in
  [experimental-compose.md](experimental-compose.md):

  ```json
  "services":[{"after":[],"name":"db","networks":["default"]},{"after":[{"service":"db","until":"healthy"}],"name":"web","networks":["default"]},{"after":[{"service":"web","until":"healthy"}],"name":"check","networks":["default"],"test":true}]
  ```

  They come from the plan in the pack, read for each answer; the pack's other files are not read, so this is no check of the pack. No
  image, command, variable or path is listed. `services` is left out when this server cannot tell: it has no backend for the target, or cannot
  read the pack where it runs, or a network in the pack has a name over 128 bytes. The names are untrusted text.
- `faults` is there only for a target whose runs put faults between its services (experimental): the list of their kinds, such as
  `["restart","pause","cut"]`.

- `branch_points` is there, and `true`, only for a target with `branch_points = true` (experimental): other seeds can be started from a moment of
  its trials. `commands` is there, and `true`, when a command can be run or a file read at such a moment; the server must allow it too
  (`can.exec` in `GET /api/me`). Ask these and not the name of the backend. A server that is older than the two fields says the first only as
  `dhyve.branch_points`, which stays.

The MCP `list_targets` tool returns the same fields.

## `GET /api/runs/{id}/trials/{seq}`

Role `read`. One trial: its row in `trial`, the id of the failure stored for its own seed in `failure_id` (`null` when it did not fail, or when none is stored: a run stores only some of its failures), and what was kept of the program in `guest`, which is untrusted text: `detail` (the property
record) and `schedule` (the scheduler's summary), each `null` when none was kept. For a target that starts several services
(experimental) `guest` can also hold `ends`, how services ended before the machine stopped:

```json
"ends":[{"code":0,"name":"migrate"},{"name":"db","signal":9}]
```

Each has a `name`, and a `code` or a `signal`. A service that is not listed had not ended, and an empty list says that of all of them. `ends` is left
out when it is not known, or when the trial kept no output.

## `GET /api/me`

`GET /api/me` tells a caller who the server takes it to be and what it may do. It needs a valid token like the other
read endpoints, so a missing or wrong token gets the same 401. A real reply for a `run` token:

```json
{"can":{"admin":false,"confirm":false,"read":true,"run":true},"open_mode":false,"role":"run","roles":["read","run","admin"],"run":{"max_wall_secs":600}}
```

- `role` is the caller's role: `read`, `run` or `admin`. `can` spells out what that role allows, and `roles` lists
  the role names in order.
- `can.confirm` is `true` only when the server was started with `--max-confirmations` above 0 **and** the caller's
  role is `run` or `admin`; otherwise it is `false`. A server that predates the setting has no `can.confirm` key,
  which a client should read as `false`. When it is `true` the reply also has `confirm`, with `wall_secs` (the
  budget of one confirmation, in seconds) and `max_running` (how many the server runs at once), for example
  `"confirm":{"max_running":2,"wall_secs":120}`. A server with the setting off says nothing about limits.
- `run` is present for a caller who may start runs: `"run":{"max_wall_secs":600}` is the longest time limit, in seconds, that
  a run may be given here (600, or what the operator set with `--max-run-secs`, at most 86,400). A request for more is held
  to it, not refused. A server that predates the setting has no `run` key and holds every run to 600.
- `open_mode` is `true` when the server has no API tokens and only accepts same-origin local requests. Every caller is
  then treated as `admin`.
- `label` is present only when the operator gave the caller's own token a label in the token configuration (see
  [deploy.md](deploy.md#token-labels-optional)). It is the caller's own label and no one else's, it is not a secret and
  not proof of identity, and a caller cannot set it. A token without a label gets the reply above, with no `label`
  key. In open mode there is none.
- The reply never contains the token, a digest of it, or any other secret.

The web UI asks this when it loads, to disable the Start run button for a `read` token and to show the Run
confirmation control only when `can.confirm` is `true`.

## `/api/session`

How the web UI stays signed in. Scripts, agents and workers use a bearer token and need none of this.

`POST /api/session` takes a valid token in `Authorization` and no body. It must come from a page of the server itself: the browser's `Origin` header is required, and
`Sec-Fetch-Site`, or when the browser sends none the `Host` header, must agree with it. The answer is that of `GET /api/me` with a `session`, and it sets a cookie:

| Field of `session` | Meaning |
|---|---|
| `page_key` | the half of the sign-in that the page keeps and sends as `X-Hairspring-UI`. It is given here and nowhere else |
| `ends_in_secs` | seconds until the sign-in ends, whatever it is used for |
| `idle_secs` | seconds without use that end it earlier |

The cookie is the other half (`__Host-hairspring-<port>` over https, `hairspring-<port>` over http; `HttpOnly`, `SameSite=Strict`). A request counts as signed in only with **both** halves, from
a page of this server, and without an `Authorization` header; when there is one, it alone decides. A session is not accepted on `/mcp` or `/api/worker/`, and cannot be used to make another.
While it lasts, `GET /api/me` has `"session": {"ends_in_secs": N}`. Opening an event stream does not count as use, and a stream ends with its session.

`DELETE /api/session` ends the session the request carries and clears the cookie: `{"ended": true}`, or `{"ended": false}` when there was none. `DELETE /api/session/all` ends every
session made from the caller's token and answers with their number, `{"ended": 2}`. The token stays valid. The rate limit does not refuse these two to a live session.

| Status | `code` | When |
|---|---|---|
| 401 | | the token is missing or wrong |
| 403 | `not_this_page` | the request does not show that it comes from a page of this server |
| 404 | `sign_in_off` | the server has no tokens, or sign-ins are switched off (`--sign-in-hours 0`) |
| 429 | | the [rate limit](#limits-and-errors) |

Sessions are held in the memory of one server: a restart ends them, and another server does not know them. See [deploy.md](deploy.md#sign-ins-to-the-web-ui).

## `POST /api/failures/{id}/confirm`

Starts a [confirmation](determinism.md#confirming-a-failure) of a stored failure on the server and answers at once;
the work goes on in the background. It reruns the failure's seed, replays its bundle and records every check through
the same path as `hairspring confirm`, so the ladder, the claim gate and the trust label are the same. The caller
sends no body and chooses nothing but the failure: the reruns and the wall-clock budget are the defaults of
`hairspring confirm` (3 reruns, 120 seconds), and there is no control target and no environment override. A
confirmation of a bundle recorded on another backend than the target's runs nothing: it is stored as one `inconclusive`
`bundle_replay` check whose `guest.detail` has `ran` `"false"`, and the finding stays as the earlier confirmations left
it.

- **Off by default.** The server must have been started with `hairspring serve --max-confirmations N`, N from 1 to 4
  (see [deploy.md](deploy.md#reference-serve-options)). With the default of 0 the route answers `403` with
  `confirmation from the browser is not enabled on this server` and `"code":"confirm_disabled"`, whatever the id.
- **Role.** `run` or `admin`. A `read` token gets `403` (`this endpoint requires the run role`), checked first.
- **The failure's bundle must be for the failure's target.** A confirmation reruns the bundle's own target. Every way
  of confirming a stored failure (this route, `hairspring confirm <failure id>`, `hairspring confirm <run id>` and
  `hairspring test --confirm`) refuses one whose stored bundle names a different target or cannot be read, before
  anything runs, and this route answers `400`. The server also refuses to store such a failure when a worker reports
  one. So a confirmation cannot record checks against a target they did not run, even for data stored by an older
  version.
- **It runs on the server's own engine, never on a remote worker.** The server needs the failure's target in its own
  `hairspring.toml`, and only `process` and `compose` targets can be confirmed, so on a server that cannot run them (no Hermit, a
  host that is not Linux on x86-64) a confirmation is stored with every check `inconclusive` and says Hermit could not
  be started, exactly as `hairspring confirm` does there; it does not hang. A failure's finding is read from the newest finished confirmation. One in which a check is `inconclusive` is passed over when its other checks show nothing against the finding so far and nothing beyond it: it is stored and listed, and the finding stays as it was. See [determinism.md](determinism.md) for each state.
- **Its checks are trusted.** The server is the runner, as for its own workers, so what a confirmation stores can
  move a failure's state, and a claim, in either direction. Any `run` token can start one while the setting is on.
- **At most one at a time per failure, and at most N at once.** A second request for a failure that already has
  one running is `409`; a request when all N are running is `429` with `Retry-After`. Nothing is queued. A
  confirmation keeps its slot until it ends, even if the client goes away. Stopping `hairspring serve` with Ctrl-C
  or SIGTERM (what systemd sends) ends a confirmation between checks. The run in progress finishes (one of the experimental dhyve backend is ended and not counted). If it was a rerun
  that matched, that check is stored inconclusive (stopped: cancelled) with the runs that did match; if it was a replay
  that reproduced, it is stored pass, and the confirmation counts as finished (that is correct evidence); if it did not
  match or reproduce (for example the stop also killed the Hermit process, as systemd's default
  `KillMode=control-group` does), that check is stored skipped, as `hairspring confirm` stores it on Ctrl-C. Checks
  that did not run are skipped, and the server exits. A confirmation with a
  skipped check is unfinished, so the finding is still read from the newest confirmation that finished and a cut run
  does not change it. This holds when the server hears the stop within half a second of the Hermit process ending
  (it waits that long before treating a run killed by SIGTERM, or a replay that did not reproduce, as a miss); a stop
  that reaches the server later than that is not noticed, and such a run counts as a miss. The strict verify has no
  such handling. See [deploy.md](deploy.md#7-keep-it-running-a-systemd-unit) for `KillMode=mixed`, which signals the
  server alone and so avoids the window.
- The server logs one line when it starts and one when it ends, naming the failure id and the caller as
  `label (t:<key>)` (or the key alone), never the token.

A real reply, for an accepted request:

```json
{"accepted":true}
```

with status `202`. Read the result from `GET /api/failures/{id}/checks`. In that answer `finding` is the state,
`confirmation_id` the confirmation it comes from, and `latest_without_answer` the id of the newest confirmation when it
changed nothing because checks of it were inconclusive, else `null`. When it is set, the last try showed nothing new, whatever
`finding` says.

| Status | When | Message or note |
|---|---|---|
| 202 | accepted | `{"accepted":true}` |
| 400 | the failure's target is not configured on this server, or is neither a `process` nor a `compose` target, or its stored bundle is for another target or cannot be read | `this server has no configuration for the failure's target, so it cannot confirm it`; `only a failure of a process or compose target can be confirmed, and this one is neither`; `the failure's bundle is for a different target, so it cannot be confirmed`; `the failure's bundle cannot be read, so it cannot be confirmed` (no target name is repeated) |
| 401 | no token, or a wrong one | `a valid bearer token is required` |
| 403 | role too low; or the setting is off | `this endpoint requires the run role`; `confirmation from the browser is not enabled on this server` with `"code":"confirm_disabled"` |
| 404 | an id that is not a failure id, or a failure the server does not know | `not found` |
| 409 | this failure already has a confirmation running | `a confirmation of this failure is already running` with `"code":"confirm_running"` |
| 429 | N confirmations are already running | `too many confirmations are running; try again shortly`, `Retry-After: 30` |

In open mode (no tokens) the usual `Host` and cross-site `Origin` checks apply to this route like any other.

### `GET /api/failures/{id}/confirm`

The `read` role is enough. It says whether a confirmation started from the API is running for the failure, as this
server process knows it:

```json
{"enabled":true,"state":"running"}
```

`state` is `idle`, `running` or `failed`. `failed` means the last attempt ended in an error (the reason is in the
server's log) and carries `reason`, a fixed sentence. The state is kept in memory, so a restart forgets it; the
stored checks, which are what counts, come from `GET /api/failures/{id}/checks`. `enabled` is `false` when the server
was started without `--max-confirmations`. An id that is not a failure id, or an unknown failure, is `404`.

## `GET /api/webhook`

Whether the server sends a message when a run ends, and how that goes. Only an `admin` may ask; others get 403. The setting
is the operator's and cannot be changed here: see [deploy.md](deploy.md#a-message-when-a-run-ends). Without it the answer is
`{"on":false}`. With it (an example, not a captured reply):

```json
{
  "on": true, "to": "https://hooks.example.com", "runs": "failed",
  "waiting": 0, "sent": 12, "failed": 1, "dropped": 0, "last_sent_at": 1730000060000,
  "failures": [
    { "run_id": "run_…", "at": 1730000000000, "reason": "the receiver answered 503", "attempts": 3 }
  ]
}
```

- `to` is the scheme and host of the address. The rest of it is never shown, because it may hold a key.
- `runs` is `failed` (runs that failed or ended in an error) or `all`.
- `sent`, `failed` and `dropped` are counted in memory since the server started. `dropped` messages were never tried: 256
  were waiting already, or the server was stopping. `failures` holds the last 20 that did not arrive, newest first, each with a fixed
  reason; nothing of the receiver's answer is kept but its status.

## `GET /api/workers`

`GET /api/workers` lists the workers the server knows and the queue behind them. The `read` role is enough. The list
is not paged: the server holds at most 1000 workers (see [architecture.md](architecture.md)), and a worker that has not
been heard from for 24 hours is removed when the table is full. A real reply from a server with its own worker, for a
`run` token:

```json
{"queue":{"queued":0,"running":0},"workers":[{"capabilities":{"backends":["sim","wasm"]},"caps_json":"{\"backends\":[\"sim\",\"wasm\"]}","current_jobs":[],"id":"wrk_280cd2a30e1c3042","last_seen":1793907940991,"leased_jobs":0,"name":"embedded-0","registered_at":1793907915446,"state":"idle","trusted":true}]}
```

and the shape of a worker that holds a job (a trimmed example, not a captured reply):

```json
{
  "workers": [
    {
      "id": "wrk_…",
      "name": "remote-1",
      "caps_json": "{\"backends\":[\"sim\"]}",
      "registered_at": 1730000000000,
      "last_seen": 1730000060000,
      "trusted": false,
      "state": "busy",
      "capabilities": { "backends": ["sim"] },
      "current_jobs": [
        { "run_id": "run_…", "kind": "run", "lease_until": 1730000180000, "attempts": 1 }
      ],
      "leased_jobs": 1
    }
  ],
  "queue": { "queued": 1, "running": 1 }
}
```

- `state` is `busy` when the worker holds a lease that has not ended, `idle` when it holds none and the server heard
  from it within one lease length (`lease_secs`, 120 seconds by default), and `not_seen_recently` otherwise. It is
  worked out when you ask; nothing is stored. A lost worker is `busy` until `lease_until`, which is up to 30 minutes ahead for a
  worker on another machine ([why](deploy.md#how-long-a-lost-worker-goes-unnoticed)).
- `trusted` is the flag an administrator sets ([`POST /api/workers/{id}/trust`](#post-apiworkersidtrust)). Remote workers
  start untrusted; the server's own workers are trusted.
- `capabilities` is what the worker sent when it registered, when that was valid JSON, and `null` otherwise. The
  original text is `caps_json`. Capabilities are the worker's own statement and are not checked. `backends` names the
  backends whose machine check (`hairspring doctor --backend ID`) found nothing missing when the worker started. Workers
  of earlier versions sent `sim` (the server's own: `embedded`) whatever they could run.
- `current_jobs` names up to three jobs the worker holds, oldest first: the run, the kind of job, when the lease ends
  and how many times the job has been leased. `leased_jobs` counts the live leases the server reads at once, which is at
  most 5000 in all, so a fleet holding more than that is undercounted.
- `queue.queued` is the number of jobs waiting for a worker and `queue.running` the number held under a live lease.
- `id` is left out unless the token has the `run` role or more, because a worker id is a credential for the worker
  endpoints. The same call with a `read` token returns the same worker without `id`. The reply never contains a worker
  secret or its digest, a job payload, an error text or guest output.
- With `Accept: application/x-ndjson` each worker is one line and `queue` is on the closing control line under `page`
  ([ndjson.md](ndjson.md)).

## `POST /api/workers/{id}/trust`

Needs the `admin` role. Claims need trusted workers; data from an untrusted worker is shown, labelled as unverified
(see [architecture.md](architecture.md#job-lifecycle)). The body is JSON
with one field, and the id is the worker's `id` from `GET /api/workers` (which needs a `run` token to see it):

```text
$ curl -s -X POST -H "Authorization: Bearer $ADMIN_TOKEN" -H 'content-type: application/json' \
    -d '{"trusted":true}' http://127.0.0.1:7878/api/workers/wrk_64a2c08046c7c403/trust
{"ok":true}
```

A `run` token gets `{"error":"this endpoint requires the admin role"}` (403). Send `{"trusted":false}` to withdraw
trust. On the Workers page of the web UI an administrator can do the same.

## `GET /api/search?q=...`

`GET /api/search?q=run_2` looks for ids and names that start with, or equal, the text you give. It needs a valid token
(any role), is counted by the rate limit like the other read endpoints, and returns grouped hits. A real reply
(`q=run_2` on a server holding two runs):

```json
{"failures":[],"more":[],"properties":[],"runs":[{"id":"run_26aae667a02bbe2c","state":"failed","target":"pubsub-buggy"}],"schedules":[],"scope":{"per_group":5,"property_runs":2,"recent_runs":1000},"seeds":[],"targets":[]}
```

and `q=pubsub` on the same server:

```json
{"failures":[],"more":[],"properties":[],"runs":[],"schedules":[],"scope":{"per_group":5,"property_runs":2,"recent_runs":1000},"seeds":[],"targets":[{"name":"pubsub-atomic"},{"name":"pubsub-buggy"}]}
```

- `q` is 1 to 64 characters from ASCII letters, digits and `_ - . : /`. Anything else, a missing `q` and an empty one
  are a 400 (`{"error":"`q` is not valid"}`) that never repeats what was sent. `%` and `_` are ordinary characters,
  not wildcards, and matching is case-sensitive.
- What is searched: run ids and failure ids (a whole id or its start), target names (the start of a name), property
  ids (the start of an id), seeds (digits, the whole seed) and schedule fingerprints (16 to 64 lower case hex digits,
  the whole fingerprint). It matches ids and names only. It never reads guest output, kept output, bundles or failure
  messages, and it returns none of them.
- Each group has at most 5 hits. `more` lists the groups that have further hits, so a search box can say "more"
  instead of pretending it showed everything. The order differs by group:
  - `runs` and `failures`: newest first. A whole id of a run or failure older than the window comes after the others.
  - `targets`: in name order.
  - `properties`: each id once, with the newest run whose catalogue holds it; newest run first, then in id order
    (bytewise, so upper case before lower case) within a run. The id is untrusted text from the program under test,
    so it sits under a `guest` object, cut to one line.
  - `seeds`: first the runs started with that seed (`trial` is null), newest first, then the trials that ran it,
    newest run first and then by trial number.
  - `schedules`: newest run first, then by trial number.
- **`scope`** says how far the search looked. It looks at recent work: the start of a run id, a failure id, a seed or
  a schedule fingerprint is looked for in the `recent_runs` newest runs (1000), and a property id in the newest
  `property_runs` of them (10 at most). `scope.property_runs` is the number of runs whose catalogues this search
  read: 10, or fewer when fewer runs are stored, and 0 when the text is a whole run id, a whole failure id, only
  digits, or 16 to 64 lower case hex digits, which are not looked for as property ids. `per_group` is the number of
  hits each group holds at most. A whole run id or failure id is also looked up directly, so one of any age is found.
  An empty answer therefore means "none in the recent runs", not "never stored". To go further back use the filters on
  `GET /api/runs` and `GET /api/failures`.
- `q` given more than once: the last one is used, as with the other query parameters.

The web UI's top-bar search box uses this endpoint. What each group costs a server is in the "Search" section of
[architecture.md](architecture.md#search).

## Searching a run's output

Role `read`, the same as reading one trial's output. Two endpoints look for a text in what the trials of one run wrote to
standard output and standard error:

- `GET /api/runs/{id}/output/search` lists the matching lines, each with the lines around it;
- `GET /api/runs/{id}/output/seeds` lists the trials, each `present`, `absent` or `unknown`.

| Parameter | Value |
|---|---|
| `q` | the text, 1 to 200 characters. A tab can be sent as it is. Other control characters, and the zero-width and direction characters, are refused as they are; write them as answers show them, for example `\u{1B}` or `\u{200B}`, which finds the character and also that spelling. It is looked for within one line, as plain text: it is not a pattern |
| `ignore_case` | `true` or `false` (the default) |
| `verdict` | only trials with this verdict, the values of the trials list |
| `stream` | `stdout` or `stderr`; both when it is left out |
| `seed` | only the trial that ran this seed |
| `context` | lines shown before and after a match, 0 to 5 (default 1); used by `search` only |
| `limit` | matching lines in a page (default 50, at most 200), or trials for `seeds` (default 500, at most 2000) |
| `cursor` | `next_cursor` of the page before, unchanged |

A line in `hits`, from a scratch server (one line here, wrapped for reading):

```json
{"class":"violation","group":"failed","guest":{"after":" update of key 17","after_cut":false,"before":"worker 3 ",
 "before_cut":false,"context_after":[{"cut":false,"line":1201,"text":"step 1201 ok"}],
 "context_before":[{"cut":false,"line":1199,"text":"step 1199 ok"}],"matched":"lost"},"line":1200,"matches":1,
 "path":"/runs/run_5409fa7b93e70505/trials/1?stream=stdout&line=1200","seed":"11","seq":1,"stream":"stdout","verdict":"violation"}
```

- `path` is the page of the web UI that opens the trial's output at that line. `line` counts the kept lines of the stream
  from 1. `matches` is how often the text is in the line; the first place is shown.
- `group` is `failed` (a violation), `passed` (a pass that counts), or `other` (no answer, or a trial that is left out of the
  rates).
- Text from the program is under `guest`. Control characters and the characters that change the direction of text are
  written out, for example `\u{1B}`. At most 160 characters are shown on each side of the match and 240 of a line around
  it; `before_cut`, `after_cut` and `cut` say when there was more.

**What was not read.** Only kept output can be searched: most passing trials keep none, a long stream loses its middle or
its beginning, and a `sim` target keeps output for its failing trials only. Nothing was kept of `sim` and `wasm` trials before this was added. What a `dhyve` target (experimental) printed before it said
`ready` is in no trial's output. Lines that start with `hermit:` are dropped from what a
`process` target prints before anything is kept, and nothing records that, so a text in such a line is reported as absent. Both answers have `read`, the counts for this page:
`trials` looked at, `searched` whole, `searched_in_part`, `not_kept`, `over_allowance` (dropped because the run's allowance
was used up) and `unreadable`. In `seeds`, a trial is `absent` only when all of its output was read; otherwise it is
`unknown`, with the reason in `why` (`not_kept`, `over_allowance`, `unreadable`, `stream_missing`, `cut`, or `lost` when output was lost before it was recorded and nobody
knows how much). A stream whose
length is exactly one at which the recorder cuts is taken as cut, because that cut is not recorded. `run` has the run's
`state`, whether it is `finished`, and `trials_run` beside `trials_stored`. `run.incomplete` says why the stored trials may not be
all that ran: `not_finished`, `ended_in_error`, `cancelled`, `not_stored` or `count_unknown`, and `null` when they are.

**When "none" is an answer.** Each page of `seeds` has `unread`: `null` when all that was asked for was read, or else the reason (one of
`run.incomplete`, or `output_not_read`). No trial has the text only when `unread` is `null` on every page to the last, at least
one trial was looked at and none is `present`. With `verdict`, `stream` or `seed` that is an answer about those trials and that
stream only.

**Pages and limits.** One request reads at most 64 MiB and starts no further trial after 2 seconds. `stopped` says why a
page ended before the last trial (`page`, `bytes`, `time` or `trials`) and is `null` at the end. A page can therefore have
no hits and still have a `next_cursor`: the search is over only when `next_cursor` is `null`. A server runs at most 4 of these
searches at once, and at most 2 for one caller (a token, or an address when the server has no tokens). One more is a `429` with
`Retry-After: 2`.

**Several services.** A trial whose guest ran several services can have a record with the output of each. All of them are searched. A
line of another service than the test service has `service`, its number in the record from 1, the name under `guest.service`, and
`&service=N` in its `path`; `first` in `seeds` has the same. Without these fields the line is from the test service, or from the
only program. Only a Compose project on the `dhyve` backend (experimental) stores such records. `GET /api/runs/{id}/trials/{seq}` lists the other services in
`output_services`, and says `output_incomplete` when output was or may have been lost before it was recorded. `output_cut_at_ns` beside it says from when on, in nanoseconds since the start of the test, nothing but violations and properties was kept, as far as they fitted. All three are left out when they do not apply. Upgrade the server before its workers: an older server refuses a record that has the new time.

**Order.** By trial (`seq`), then the test service before the others, then `stdout` before `stderr`, then line number. Each stream is in the order it was recorded.
No time order between the two streams, or between threads or processes that share one, is recorded, so none is given.

**The order of all services (experimental, not covered by the support matrix, no results published).** `GET /api/runs/{id}/trials/{seq}` has `output_order` for a trial of a Compose project whose record says in which order output and
events reached the machine's console. It is a flat list of pairs of whole numbers, `[what, how many, ...]`. `what` is a stream: twice the service's number (0 is the test service), plus 1 for `stderr`; that many lines of its kept
text come next. Or it is `-1`: that many of `guest.events.list` come next. Every line of every kept text is counted once, the recorder's notes about missing output too, and no stream without lines is named. Two things follow from it: the lines of one
stream are in the order they were written, and a line was written before the machine noted any event after it. The end of a service is noted a moment after it happened, so a line before an end can be a result of it. Of two lines of different streams the later one in the list may have been written first, and a line can be older than events before it, much older when its line end came late.
It is left out when the record does not have it (an older one, or one with no room left: output is never cut for it) or when it does not fit the lines. Upgrade the server before its workers: an older server refuses a record with it.

A 400 names the parameter and never repeats the text. Both endpoints answer as [NDJSON](ndjson.md) too.
`hairspring search-output` does the same search on the command line, and `hairspring trials`, `hairspring output` and `hairspring failures` show what the endpoints for trials, one trial's output and failures do.

### The same over MCP

Three MCP tools read what these endpoints and their neighbours serve, under the same role `read`: `search_output` (`by: "line"` or `"seed"`), `get_trial_output` (one stream of one
service of a trial, by line, with `next_line` to go on from) and `get_bugs` (experimental: [each way of failing once](experimental-bugs.md)). An answer is at most 64 KiB and says when it was
cut. `get_trial_output` shows the first 1,000 characters of a line and marks a longer one `cut`; `GET /api/runs/{id}/trials/{seq}/output/{stream}` (with `?service=N` for another service) has the whole text. Over HTTP, `search_output` and `get_bugs` share the places for output searches with the REST endpoints; a call without a place is an error with `"code":"output_busy"`,
to be tried again after about 2 seconds. `list_runs` and `list_failures` take the filters below.

## A run's report as a file

`GET /api/runs/{id}/report?format=junit` answers with a JUnit XML file (`application/xml`) and `format=sarif` with a SARIF file (`application/sarif+json`), as a download. Role `read`. For the same
stored run it is the file that `hairspring test --format junit` or `--format sarif` writes for one target. The command line can put several targets in one file; this one has one run.
It holds messages of the program under test: treat them as untrusted text.

- Another `format`, or none: 400.
- A queued or running run has no result yet: 409 with `"code":"run_not_finished"`.
- A cancelled run has a report, and it is an error there, not a pass.
- Unknown run: 404.

## Paging and filters

`GET /api/runs` and `GET /api/failures` need the `read` role and list newest first.

| Parameter | Meaning |
|---|---|
| `limit` | Rows per page. Default 50, at most 500; a larger value is lowered to 500 and 0 is raised to 1. Not a whole number: 400 |
| `cursor` | The `next_cursor` of the previous page: a position in the filtered list, a plain number from 0 to 100000. Anything else, or a larger number: 400 |

The reply is `{"runs": [...]}` or `{"failures": [...]}` with `"next_cursor": "<position>"` added when more rows follow;
the last page has no `next_cursor`. A real first page of one run:

```text
$ curl -s -H "Authorization: Bearer $TOKEN" 'http://127.0.0.1:7878/api/runs?limit=1'
{"next_cursor":"1","runs":[{"backend":"sim","build_id":null,"catalog_size":0,"config_json":"{...}","created_at":1793907928428,"distinct_schedules":0,"error":null,"finished_at":1793907929615,"id":"run_0f414ed707f5e05c","inconclusive":0,"ingest_attempt":1,"ingest_incomplete":false,"mode":"sweep","seed":1,"started_at":1793907928522,"state":"passed","steps":200000,"stopped_at_first_failure":false,"target":"pubsub-atomic","trials":2,"work":0}]}
```

(`config_json` is shortened here; it holds the run's request.) Filters are optional and all must match. A value that is
not valid is a 400 whose message names the parameter and never repeats the value:

```text
$ curl -s -H "Authorization: Bearer $TOKEN" 'http://127.0.0.1:7878/api/runs?state=bogus'
{"error":"`state` is not valid"}
```

| Endpoint | Parameter | Meaning |
|---|---|---|
| `/api/runs` | `state` | `queued`, `running`, `passed`, `inconclusive`, `failed`, `error` or `cancelled` |
| `/api/runs` | `target` | the exact target name (1 to 64 bytes, no control characters) |
| `/api/runs` | `mode` | the mode the run was stored with: `search` or `sweep` |
| `/api/failures` | `run` | a run id: only that run's failures |
| `/api/failures` | `property` | a property id prefix (1 to 128 bytes), matched against runs in which a property with such an id is stored as a violation |
| `/api/failures` | `status` | `candidate`, `rerun_repeated`, `confirmed`, `verified`, `not_reproducible` or `control_failed` |

A failure whose run was started from a point of a trial (experimental) has `branch`: `run_id` and `trial` name that trial. It is absent for every other failure.

A `status` filter makes the server read the stored checks of the failures it passes over, so one request reads at most
1000 failures and a page can come back short, or empty, with a `next_cursor` to carry on from: keep following
`next_cursor` until it is absent. A cursor is a position, so a run stored while a client pages moves later rows down
by one; drop ids you already have. The costs, measurements and exact rules are in
[architecture.md](architecture.md#paging-and-filters-on-the-runs-and-failures-lists). There is no "mine" filter: a run
does not record who started it.

### NDJSON

Every list can be read as one JSON object per line with `Accept: application/x-ndjson`. The last line is always a
control line, `{"_next":"<cursor>"}` when there is more and `{"_next":null}` when there is not. Real output:

```text
$ curl -s -H "Authorization: Bearer $TOKEN" -H 'Accept: application/x-ndjson' 'http://127.0.0.1:7878/api/runs?limit=1'
{"backend":"sim","build_id":null,...,"work":0}
{"_next":"1"}
```

The lines, the escaping, the lists that support it and the command-line form are in [ndjson.md](ndjson.md).

## `POST /api/runs`

Needs the `run` role. Starts a run and answers `201 Created` with the run, queued. The body is JSON:

| Field | Meaning |
|---|---|
| `target` | required: a target name |
| `seed` | optional whole number; without it the server picks one |
| `mode` | optional: `search` (the default; stops at the first confirmed failure) or `sweep` (runs the whole trial budget, continues after a failure and stores every trial; see [Over HTTP and MCP](guides/measure-a-failure-rate.md#over-http-and-mcp)) |
| `without_faults` | optional, experimental: `true` runs the one `seed` with the target's faults left out and all else as it is. It needs `seed`, takes no `mode`, is refused for a target without faults, and its trial counts in no rate |
| `budget` | optional object with `max_steps`, `max_trials` and `wall_secs`. Values are clamped to the server's maxima (50,000,000 steps, 10,000 trials, and 600 seconds unless the server was started with another `--max-run-secs`; `run.max_wall_secs` in `GET /api/me` gives the number); an unknown key is a 400. A `max_trials` above 10,000 is held to 10,000, and that is then the number that counts: a sweep that runs all 10,000 has finished. A sweep sent with `max_trials` that ends before its last seed with no failure ends `inconclusive`, not `passed`; without `max_trials` it is `passed` for the seeds it ran. A search is not held to this |

```text
$ curl -s -X POST -H "Authorization: Bearer $RUN_TOKEN" -H 'content-type: application/json' \
    -d '{"target":"pubsub-buggy","seed":5}' http://127.0.0.1:7878/api/runs
{"run":{"backend":"sim",...,"id":"run_26aae667a02bbe2c",...,"mode":"search","seed":5,"state":"queued","target":"pubsub-buggy",...}}
```

An unknown field is a 400, so a limit put beside `budget` instead of inside it is refused and not ignored.

Poll `GET /api/runs/{id}` (or follow the events) until `state` is `passed`, `inconclusive`, `failed`, `error` or `cancelled`. A body that
is not valid is a 400, for example `{"error":"invalid request body: ... missing field `target` ..."}` or
`{"error":"unknown target `nope`"}`. `POST /api/runs/{id}/cancel` (also `run`) answers `{"cancelled":true}` when it
stopped a queued or running run and `{"cancelled":false}` when the run had already ended.

## `/api/runs/{id}/points`

**Experimental, not covered by the support matrix, no results published.** Only for targets of the dhyve backend with
`branch_points = true`; see [experimental-dhyve-backend.md](experimental-dhyve-backend.md#running-other-seeds-from-a-chosen-moment-of-a-trial).

`GET` (role `read`) answers with `available` (and `why_not`, a sentence, when it is false), `input_id`, `save_count`, `branch_of` (set when
the run is a branch itself), `branches` (newest first; `limit` 1 to 200, default 100) and `branch_count`, how many there are in all. A branch has `run_id`,
`state`, `from_run`, `trial`, `trial_seed`, `level`, `at` (the point as it was asked for), `branches` (the point's count), `line` (the output line
right before it; text of the program under test), `point` (a hash that is equal for the same point in any run), `checked` (whether the worker repeated the trial and
found the stored result, output, branch count, registers and memory again; `null` until the run ends, and for a cancelled one), `first_seed`, `seeds`, `trials`, `violations` (`null` unless `checked` is true), `error` and `created_at`. Seeds are strings.

`POST` (role `run`) starts a branch and answers `201 Created` with the new run, queued:

| Field | Meaning |
|---|---|
| `trial` | required: the trial's number in the run |
| `at` | required: `{"branches": 2500000000}`, or `{"after_line": {"text": "job 40 done", "occurrence": 1}}` |
| `seeds` | required: how many seeds to run, 1 to 1000 |
| `first_seed` | optional: the first of them, as a string; without it the server picks one |
| `wall_secs` | optional: the time limit, held to the server's maximum |

A branch whose worker does not say that it repeated and checked the trial (one of an older version, say) ends as an error, and its seeds are
not used as a result.

## `/api/runs/{id}/experiments`

**Experimental, not covered by the support matrix, no results published.** Only for targets of the dhyve backend with
`branch_points = true`, and not tried on a real machine; see
[experimental-dhyve-backend.md](experimental-dhyve-backend.md#running-a-command-or-reading-a-file-at-a-chosen-moment-of-a-trial). An experiment is
never a result: it is in no list of runs or failures, no rate, report or bundle, and the run it starts from does not change.

Every route here needs the `admin` role. `POST` answers `403` with `"code":"exec_disabled"` unless the server was started with `hairspring serve --allow-exec`,
which is refused without tokens. The commands are root in the copy of the machine (in a Compose project, the user of the service). Every admin can read the records, and the kept answers and files, of
what the other admins asked for.

**Put no password in a command.** The command line is stored in the results database as it was typed, every admin can read it there, and it stays after `hairspring gc`,
also when the run itself was removed.

`POST` takes `trial`, `at` (`{"branches": N}` or `{"after_line": {"text": "...", "occurrence": 1}}`, as for points) and one of

- `command`: a list of the program and its arguments, at most 64 (no shell), with `time_ms` (guest time, 5000; at most 10000) and `output_kib` (64; at most 256);
- `copy`: the absolute path of a regular file in the guest, of at most 1 MiB.

For a target that starts several services (`kind = "compose"`) it also takes `service`, the name of one of them: the command runs there as the service's own user, and a file is read as the
service sees it. Without it, or with a name the target does not have, the answer is a `400` that lists the names, and nothing is recorded. For any other target `service` is a `400`. See
[experimental-compose.md](experimental-compose.md#a-command-or-a-file-at-a-moment-of-a-trial).

An unknown field is a `400`, and a body over 64 KiB a `413`. The answer is `202` with `{"experiment": {...}}`; the work goes on, also when the client leaves.
The request and who made it are recorded before anything starts, and nothing starts when that fails (`500`). One runs at a time:
another gets `429` with `Retry-After`, and is not queued. There is no limit on the whole time and no way to cancel: the trial is repeated first, which can take
many minutes, and stopping the server is the only way to end it early.

An experiment never goes beside a dhyve run of the server's own workers. While such a run is going, or a cancelled one is still being ended (it already reads `cancelled`), or any dhyve run waits in the queue, `POST` answers `409` with
`"code":"exec_host_busy"` and nothing is recorded. The queue is that of the results database: when several servers share one, a run that waits for another
server or for a remote worker blocks an experiment here too. While an experiment runs, a worker that takes such a run waits with it (it shows as `running`).
A run that still waits when the server is stopped is not started and goes back to the queue; this counts as one of the three times a run is taken up. It still reads
`running`, and so does not count as waiting: after a restart an experiment may start before it, and the run then waits. A run of another
backend waits only when no worker is left for it. This covers the workers and experiments of this one server only. A replay or a confirmation, another server or a
`hairspring` command on the same machine still share the backend's lock with them: whichever waits too long for it ends with an error, and a sweep ends early and says so.

A server without workers of its own answers `409` with `"code":"exec_remote"`, and a trial that a
remote worker ran is a `400`.

`GET /api/experiments/{id}` gives the record: `id`, `run_id`, `trial`, `who` (the token's label and key, never the token), `request`, `started_at`, `finished_at`,
`experiment` (always `true`), `state` and `end`. `state` is `running`, `ended`, or `interrupted` when no end was recorded (the server was stopped, for example). `end` has
`branches` and either `code`, `signal`, `bytes`, `cut`, `late` and `file_sha256`, or `not_done`, `errno` and `why`, or `error`. The code is the command's
own and means nothing to Hairspring.

Beside it, `answer` has the output as `lines` (`{"stream": "out" | "err", "text": "..."}`; characters that could change a display are `?`) and
`file_bytes`; or `error` says why there is none. An answer is never stored: the last 8 are kept in the server's memory for 10 minutes. Treat it as what the guest said, and show it as text.

`GET /api/experiments/{id}/file` gives the bytes of the file as a download (`application/octet-stream`), while the answer is kept; after that, `404`.

`GET /api/runs/{id}/experiments` gives `{"enabled": ..., "experiments": [...]}`, the newest 100 records without answers. They can be read when the switch is off
again, and after the run was removed. For an admin of a server with the switch on and workers of its own, `GET /api/me` has `can.exec` and the limits under `exec`.

## `GET /api/runs/{id}/events`

A server-sent event stream (`Content-Type: text/event-stream`) of the run's events: the stored events first, then new
ones until the run ends. `?after=N` resumes after event id `N`. A real stream for a finished run:

```text
id: 1
event: started
data: {}

id: 2
event: progress
data: {"message":"violation found","steps":252,"trials":1}

id: 3
event: finished
data: {"distinct_schedules":0,"inconclusive":0,"state":"failed","work":0}
```

A `progress` event is what the backend last said: `message` is one line of at most 500 characters, and `steps` and `trials` are
the counts so far. A backend that takes long to set up also reports before its first trial, with `trials` at 0. The server stores at
most one of a run's reports every half second and drops the others. `input_id` is there only when the backend gave an id for the input the
run executes, normally in one event of each attempt at the run: 1 to 64 ASCII letters, digits, `-`, `_`, `.` or `:`. The first of an attempt is stored
even within the half second; one of another form, or that is not text, is left out and the rest of the event kept. Only the experimental dhyve backend gives one today.
Nothing in a `progress` event has a part in the run's result.

A `failing_trial_dropped` event says that an attempt at the run did not finish, had a failing trial, and lost its rows to a later attempt. `seed`, `trial` and `reason`
are those of the first such trial; `reason` is text from the program under test, so don't trust it or show it as markup. If the later attempt fails nothing, the run still ends `failed`.

A stream ends when its run ends, when the server stops, or after 10 minutes (ask again with `after` to carry on), and the server holds at most 64 open
streams (16 per caller). For a `read` caller the `worker` key is removed from event payloads, as worker ids are left
out of `GET /api/workers`. A bad query string is a 400 (`{"error":"invalid query string"}`).

## `POST /api/replay`

Needs the `run` role, because a replay runs the target's code. The body holds the bundle text, and optionally
`allow_environment_change` (default false), which replays even when the host's dynamic loader differs from the
recording; the differences are still reported.

```text
$ curl -s -X POST -H "Authorization: Bearer $RUN_TOKEN" -H 'content-type: application/json' \
    -d @replay.json http://127.0.0.1:7878/api/replay     # replay.json is {"bundle": "<the bundle text>"}
{"reproduced":true,"steps":[...]}
```

`reproduced` is true when the property is still violated. `environment_changed` is true when the host differs from
the recording; a replay that did not reproduce the failure then shows nothing about whether it is fixed. A bundle
recorded on another backend than the target's is not run: the answer is `200` with `"ran":false`,
`"environment_changed":true`, `"reproduced":false` and no steps, and `warnings` says which backends are involved. `ran`
is left out when the replay ran. `inconclusive` is there when the replay ran, did not reproduce the failure and shows nothing for another
reason than the environment, and says which; only the experimental `dhyve` backend gives it, and a replay there takes minutes. `other_failure` is there when the target still fails but not as recorded, and says how (that backend only); `inconclusive` is then set too. The MCP `replay_bundle` tool returns the same fields. A replay refused because the
loader changed is a `409` with `"code":"environment_mismatch"`. Only a few replays run at once, and one over the cap
is refused with a 429 (below).
The command-line form is `hairspring replay`, with its own exit codes, in the [quickstart](quickstart.md#replay-a-bundle).

## Limits and errors

Every error is JSON, `{"error": "<one short line>"}`, and a few add `"code"`. The text never repeats what the caller
sent beyond a short, single-line, sanitised piece. A `429` and the `503` carry a `Retry-After` header.

| Status | When | Message or note |
|---|---|---|
| 400 | a body, query string, id or parameter that is not valid | names the parameter, for example `` `state` is not valid ``; `invalid query string` |
| 401 | no token, or a wrong one | `a valid bearer token is required`, with `WWW-Authenticate: Bearer` |
| 403 | role too low; or open mode and the request is not same-origin and local; or confirmation is off | `this endpoint requires the run role` (or `admin`); `"code":"confirm_disabled"` |
| 404 | an id the server does not know, or text that is not an id; also a run removed by `hairspring gc` | `not found` |
| 408 | the request body did not arrive within 30 seconds of its head | JSON error, connection closed |
| 409 | a replay refused because the loader differs from the recording | `"code":"environment_mismatch"` |
| 409 | a confirmation of the failure is already running | `"code":"confirm_running"` |
| 413 | a body over 2 MiB | |
| 415 | `/mcp` called without `Content-Type: application/json` | `Content-Type must be application/json` |
| 429 | the per-client rate limit (default 1200 requests a minute) | `rate limit exceeded`, `Retry-After: 60` |
| 429 | too many replays at once (default 2, `--max-replays`) | `too many replays are running; try again shortly`, `Retry-After: 5` |
| 429 | too many confirmations at once (`--max-confirmations`) | `too many confirmations are running; try again shortly`, `Retry-After: 30` |
| 429 | 4 searches of a run's output are already running | `too many output searches are running; try again shortly`, `Retry-After: 2` |
| 429 | 2 searches of a run's output are already running for this caller | `too many output searches are running for this caller; try again shortly`, `Retry-After: 2` |
| 429 | too many open event streams | `too many open event streams` or `too many open event streams for this caller` |
| 429 | a token registered too many workers in an hour (default 100, `--register-limit`) | `worker registration limit reached for this token`, `Retry-After: 3600` |
| 500 | an internal error | `internal error`; the detail is logged by the server, never returned |
| 503 | more open connections than `--max-connections` (default 512) | JSON error with `Retry-After: 1`, then the connection closes |

A real rate-limit refusal, from a scratch server started with `--rate-limit 3` (the fourth request in a minute):

```text
HTTP/1.1 429 Too Many Requests
retry-after: 60
...
{"error":"rate limit exceeded"}
```

`GET /api/health` without an `Authorization` header is never limited. Valid tokens and unauthenticated clients are
counted separately, and the client address is the connecting one unless the connection comes from a proxy named with
`--trusted-proxy`. How the limit, the connection cap, the time limits and the replay cap work, and what they do not
protect against, is written once, in:

- [architecture.md: Connection and request limits](architecture.md#connection-and-request-limits) (503, 408, 413, the
  replay and event-stream caps), and the paragraph on per-caller limits in [Job lifecycle](architecture.md#job-lifecycle)
  (429 and `--rate-limit`, `--register-limit`);
- [architecture.md: Client address behind a proxy](architecture.md#client-address-behind-a-proxy);
- [SECURITY.md](../SECURITY.md): known limitations, the reverse-proxy section and the deployment checklist.

API and MCP responses carry `Cache-Control: no-store` and `Content-Security-Policy: default-src 'none';
frame-ancestors 'none'`.
