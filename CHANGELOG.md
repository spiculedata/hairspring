# Changelog

## Unreleased

### Documentation

- The FreeBSD set-up page (`packaging/dhyve/README.md`) is easier to follow for a new tester. Step 3 starts in its own folder and says `MISSING` for an absent file. The `/boot/loader.conf` edit and restart are the administrator's job in step 7. The network list names `release-assets.githubusercontent.com`. Step 14 uses your own failing seed and shows how to read the program's own text. The copy-and-check block of step 8 ends with a failing status when a file differs. The page also says how to run on a machine that already has an earlier set-up, and that the checksums come from the same place as the downloads.

### Added

- Experimental, off by default: the operator of a FreeBSD machine can allow trials of up to 600 seconds on the dhyve backend with
  `HAIRSPRING_DHYVE_MAX_TRIAL_SECS`, and a target then asks for them with `trial_timeout_secs`. The default stays 100. More than the machine allows is
  refused before anything starts, also by `replay` and `confirm` of a finding that had a longer limit, which was cut to 100 before. A cancel
  or Ctrl-C now ends a dhyve trial that is running, within seconds, instead of waiting for its end; that seed counts as inconclusive. See
  "Trials of more than 100 seconds" in `docs/experimental-dhyve-backend.md`.
- Experimental, off by default: `hairspring compose pack` names the largest parts of what it packed, and when the files don't fit, what
  was read before there was no more room. A Compose file that reserves memory or cores (`deploy.resources.reservations`) is no longer
  refused: they have no effect, and `compose check` says so. A reserved device is still refused. `docs/experimental-compose.md` says at its
  start what needs the FreeBSD machine, and how to bring a project without changing its files. The last line of `hs-run` now
  says which command failed, because a verdict quotes the test's last line. The quoted line is part of how failures are
  grouped, so the same failure found before and after this change can be listed as two groups.
- Experimental: the **Failures** page opens with **Problems**, one row for each thing that failed in the runs of a target: in how many trials and runs, first and last seen, and the best state that a stored failure of it reached. A row opens its runs. It is not proof of
  one bug, and a trial in which several things failed counts in the row of each. The list of every stored failure is under **Stored failures**, and now says when a failure is from a branch. Also as `GET /api/problems` and
  `GET /api/problems/{problem}`, and `branch` in `GET /api/failures`. The results database gets two more small tables, `run_problems` and `run_problem_failures`, outside the schema version; on PostgreSQL a role that does not own the tables needs the same rights on them as on
  `run_ways`. See `docs/experimental-bugs.md`.
- Experimental, off by default: `snapshot_branch` and `fault_injection` in the capabilities of `GET /api/targets` and of the MCP `list_targets` tool
  are now `true` for the targets that can have them, both of the dhyve backend: other seeds from a moment of a trial for a `process` and for a `compose`
  target, faults for a `compose` target only. The flags say what the kind of target can have, not that it is switched on. See `docs/api.md`.
- `parallelism` (1 to 64, default 1) is now also a setting of `sim` and `wasm` targets: that many trials run at once. Results are judged and stored in the order of the
  seeds and are the same as with one at a time, unless a time limit ends the run or the shrinking of a failure.
- A sweep of a `wasm` target keeps what the module wrote with `log`, and a sweep of a `sim` target keeps the steps of each failing trial's walk, as the trial's standard
  output. The output search, the ways a run failed and the trial's page show it. The limits are those of the other backends. Trials stored before have none, and are shown as before.
- Experimental, off by default: a target with `branch_points = true` says so itself in `GET /api/targets` and in the MCP `list_targets` tool (`branch_points`, `commands`), and the web UI
  goes by that and not by the backend's name. `dhyve.branch_points` stays. See `docs/api.md`.
- `hairspring targets --json` prints the objects of `GET /api/targets`, one in a line. Without it, a target that can have moments or faults
  (experimental) gets a second line that says whether they are on.
- `hairspring trials RUN` lists a stored run's trials with the filters of the API, `hairspring output RUN --trial N` (or `--seed S`) prints what one trial wrote, as far as it was
  kept, and `hairspring failures` lists stored failures across runs by run, property or confirmation status. Each has `--json`. Control characters in text of the program
  under test are spelled out. For a Compose project (experimental) the output comes by service. See `docs/quickstart.md` and `docs/ndjson.md`.
- MCP tools that only read: `search_output`, `get_trial_output` and, experimental, `get_bugs`. `list_runs` and `list_failures` take the filters and the cursor of the API.
  They need the role `read`, and over HTTP they share the limit on output searches with the API. See "The same over MCP" in `docs/api.md`.
- `GET /api/runs/{id}/report?format=junit` or `sarif` gives a finished run as the file that `hairspring test --format` writes for it. Role `read`. See `docs/api.md`.
- The web UI says and does several things more exactly. A failed trial leads to its own stored failure, and a failure to its own trial; before, both could open another trial's. A
  cancelled run with a failure no longer says that it is not known whether the target fails. The steps of the confirmation ladder say what each takes. A branch (experimental) says under its title that it is one. A run that is going
  says how many trials it has at most. **Copy summary** now holds the failure's message, which it left out before, the target of a trial, and the seed of a failure and where it stands at that moment. The message comes from the program under test: read it before you paste it. It and the property id are written as Markdown code, so that where Markdown is read they can notify nobody and load nothing. A stored failure says how many reruns failed in the same way, and not that the others did not fail. Start a run shows a target's faults (experimental). There is a **Help** link to the wiki. Start a run no longer
  runs off a narrow screen, and the property table no longer cuts words. `GET /api/runs/{id}/trials/{seq}` has the new key `failure_id`, and `GET /api/failures/{id}` has `seed`. See `docs/web-ui.md` and `docs/api.md`.
- Experimental: a run's **Failures** tab marks each way of failing as new, not seen before (with the number of complete earlier runs that rests on), seen before (with the first stored run that shows it) or not known (with the reason), and lists the ways of an earlier run that were not seen in this one. It
  compares with the newest earlier run of the target that came to a result, or with one you choose, gives the seeds of both, and says where the two are not alike or nobody knows. "Not seen" is not "fixed". A target's page shows
  its properties over its newest finished runs. Also as `GET /api/runs/{id}/bugs/earlier` and `GET /api/targets/{name}/history`, and each group of `/bugs` has an id, `way`. The results database gets
  two small tables for it when it is opened, outside the schema version: an older version still opens it. On PostgreSQL a role that does not own the tables needs `SELECT`, `INSERT` and `DELETE` on `run_ways` and `run_way_signs`; without, it works more slowly and says what it did not look at. See `docs/experimental-bugs.md`.
- The server sends the web UI compressed to a browser that takes gzip, and lets it keep the files whose names change with their contents. `npm run build` writes the compressed copies.
- A run on a worker on another machine survives a longer time without the server: a tenth of the time it has gone on, at least two minutes as before and
  at most 30. The worker also keeps its run until the server has taken the result. In return, a worker that is really gone is noticed as late as
  that. The server's own workers keep two minutes. See "How long a lost worker goes unnoticed" in `docs/deploy.md`.
- `hairspring worker` gives its run back when it is stopped: the first Ctrl-C or SIGTERM lets the trial in progress finish and returns the run to the queue at
  once, where until now it waited for two minutes as if the worker were lost. A second signal ends the worker immediately. It now ends with exit status
  0 after the first one. Under systemd set `KillMode=mixed` and a long enough `TimeoutStopSec`. See "Stopping a worker" in `docs/deploy.md`.
- `hairspring serve --webhook-url URL` sends one signed message when a run fails, or when any run ends (`--webhook-on all`), with the run's id, target,
  status and counts and a link, and no program output. Off by default, and only whoever starts the server can set it. What did not arrive is
  shown to an admin on the Workers page and in `GET /api/webhook`. See "A message when a run ends" in `docs/deploy.md`.
- `hairspring serve --max-run-secs SECS` lets runs started through the server take longer than 600 seconds, up to 86400. The default is unchanged.
  The API, the MCP tools and the start form say the server's limit, and a run's page says how long it has gone on and whether it was started
  again. A run that was given more than 600 seconds goes back to the queue when the server stops, and begins again at its first seed. Upgrade
  remote workers too: an older one stops a run after 600 seconds. See "Runs of more than ten minutes" in `docs/deploy.md`.
- The web UI has controls for what so far needed the HTTP API or the command line. A run's page shows what was asked for, and **Run again with these settings** opens the start
  form filled in from it. The output search takes a seed and the number of lines around a match. The seed explorer filters degraded and perturbing trials. A replay
  that was refused because the machine or its software changed can be run all the same, and is labelled so. An administrator can trust a worker, or stop trusting it, on the Workers page. See `docs/web-ui.md`.
- Experimental, off by default: in the web UI, other seeds from a moment of a trial can be given their first seed and a time limit, and a target's page says whether its runs can start from
  a moment and have faults, and if not, why. See `docs/web-ui.md`.
- The web UI explains itself better to somebody new. Signing in says where a token comes from and when one was not accepted; an empty
  Overview starts with the browser; Targets says how one is added and shows kinds and limits in words; Start a run says what the target is and
  what a seed is for; Seed, Backend and Input id open their definition, and the Glossary has thirteen more words. A run that is still going no longer says that it
  stopped. Two runs without a common seed get a sentence on how to start two that can be compared. See `docs/web-ui.md`.
- The web UI stays signed in: a token is pasted once, and new tabs of the browser do not ask again for 12 hours, or until 4 hours without use. The left column says
  who is signed in, with which role and until when, with **Sign out** and **Sign out everywhere**; the sign-in page has **Only this tab** for a shared computer. The token is no longer
  stored in the browser, except in the tab where a server keeps no sign-ins. `hairspring serve` has `--sign-in-hours` (0 switches it off) and `--sign-in-idle-hours`. A restart signs everybody out; several servers behind one address need
  sticky sessions or `--sign-in-hours 0`. Bearer tokens for the API, MCP and workers work as before. See `docs/web-ui.md`, `docs/deploy.md` and `docs/api.md`.
- Experimental, off by default: the web UI shows the ways a run failed, once each, in its **Failures** tab; the points inside a trial by the
  output line before them; "No answer" for a replay that shows nothing; what happened to the services of a trial in guest time, with a way to run
  its seed again without the faults; for an admin, where the server allows it, a command run or a file read in a copy of a trial's machine,
  in the service you choose when it is a Compose project; and
  a page for each target. A part is shown only where the server says that it is there. See `docs/web-ui.md`.
- Experimental, off by default: the page of a Compose project's trial shows the output of all services in one list, with the events, faults and ends of services and
  the moments from which other seeds were run between the lines. It says what is certain of that order and what is not. A trial's stored record has the new key `order`, and `GET /api/runs/{id}/trials/{seq}` has
  `output_order`; older records are shown as before. **Upgrade the server before its workers:** an older server refuses a record with the new key. See `docs/web-ui.md` and `docs/api.md`.
- A backend says whether every seed of a run starts from one state that is saved before the first of them: `shared_start` in the
  capabilities of `GET /api/targets` and of the MCP `list_targets` tool, `true` for the dhyve backend (experimental, off by default). The
  web UI's "Where the seeds start" goes by it, not by the backend's name, and is left out for a backend without it. See `docs/api.md`.
- Experimental, off by default: the dhyve backend works with either of two versions of its VM module, which write saves of different sizes. It asks the
  running kernel which one is loaded, uses a save only with the version that made it, and refuses a run when the version cannot be told. A finding
  made with the other version is one from a changed environment. See "The two versions of the VM module" in `docs/experimental-dhyve-backend.md`.
- Search what the trials of a run wrote to standard output and standard error: the **Output** tab of a run's page,
  `hairspring search-output RUN_ID TEXT`, and `GET /api/runs/{id}/output/search` and `/output/seeds`. It lists the matching lines with a link to
  each, and which failed and passed seeds have the text. It says what could not be read, because most passing trials keep no output,
  and never reports a text as absent when something was left unread. The server runs at most 4 such searches at once, 2 for one caller, and
  answers 429 beyond that. Line numbers on a trial's page now count the kept lines from 1, and `?stream=...&line=...` opens the
  page at a line. See `docs/web-ui.md` and `docs/api.md`.
- Experimental, off by default: a finding of the dhyve backend can be replayed (`hairspring replay`) and confirmed (`hairspring confirm`, with
  `--control` and `--strict-verify`). A replay prepares the machine from the beginning. A bundle now holds how its run ended, and one from
  an earlier version can be replayed too. A seed that fails in another way than recorded is
  neither: the command says so and exits with 3. A confirmation gets 1,800 seconds there and at most 7,200 (`--wall-secs`);
  the limits of the other backends are unchanged, and `test --sweep --confirm` is still refused there. A control that is the same program with only another
  `cwd` is not run. See "Checking a finding again" in
  `docs/experimental-dhyve-backend.md`.
- Experimental, off by default: a run on the dhyve backend stores what each seed's program printed, its exit code or signal and
  what its SDK properties reported, for every trial that did not pass and some that did. Its trials are still in no property
  rate. See "What is stored of a trial" in `docs/experimental-dhyve-backend.md`. A trial that kept nothing because its run had used its
  allowance of 64 MiB is now marked as dropped, for the Hermit backend too. **Upgrade the server before its workers:** a server
  older than this refuses the output record of such a worker when it has the new key `incomplete`, and all trials of that batch with it.
- Experimental, off by default: other seeds can be run from a chosen moment of a finished trial of a dhyve target with
  `branch_points = true`. `hairspring branch RUN --trial N --at COUNT` (or `--after-line TEXT`) repeats the trial, checks that it is the same run, saves
  the machine at that point and runs `--seeds` others from there, as a run of its own; `GET` and `POST /api/runs/{id}/points`
  do the same over HTTP. It needs a guest image built with `build_image.sh --branch-points` and a VM module that this version can use to save
  at a chosen moment; none is released yet, and without one the command is refused with an error that says so. Not yet shown on a real machine and not covered by the support matrix; see `docs/experimental-dhyve-backend.md`. Without the
  setting nothing changes: images, input ids and results stay as they are.
- Experimental, off unless `HAIRSPRING_ALLOW_EXEC=1` is set: `hairspring exec RUN --trial N --at COUNT -- COMMAND` runs one command in a copy of a finished
  trial's machine at a chosen moment, and `hairspring copy` reads one file out of it (dhyve targets with `branch_points = true`). The answer is
  marked as an experiment and stored nowhere; each use is written to `exec.log`. Not yet shown on a real machine and not covered by the support
  matrix; see `docs/experimental-dhyve-backend.md`. A guest image for branch points must be built again; other images do not change.
- Experimental, off by default: `hairspring serve --allow-exec` gives callers with the `admin` role the same over HTTP (`/api/runs/{id}/experiments`). It needs
  tokens and the server's own workers. Each use is recorded with who made it before it starts, in a table of its own that no list or report reads. It never goes
  beside a dhyve run of the server's workers. See `docs/api.md`.
- Experimental, off in the same way: `hairspring exec`, `hairspring copy` and the API also work on a trial of a Compose project with `branch_points = true`. `--service NAME`
  (`service` in the API) says in which service; one that has ended, or that the project does not have, is refused. The command runs as a health check of that
  service would. The image for Compose projects must be built again with `--branch-points`. Not yet shown on a real machine; see `docs/experimental-compose.md`.
- A run's **Seeds and trials** tab in the web UI shows what its seeds start from: for the dhyve backend (experimental, off by default),
  its one saved point with a line to each seed, labelled with the seed's result, or one line for each result when there are many.
  See `docs/web-ui.md`.
- dhyve backend (experimental, off by default): a machine whose guest began before the machine was set up is no longer saved. It is started again,
  three times at most, and then the run ends with an error that says so. See `docs/dhyve-internals.md`.
- dhyve backend (experimental, off by default): a trial whose VM did not end in one of its two normal ways is an error and no longer a
  finding, whatever the program had printed. A machine that did not stop at the count it was told to has an error of its own, and its seed is run once
  more. See `docs/dhyve-internals.md`.
- dhyve backend (experimental, off by default): `hairspring replay` and `hairspring confirm` also run a seed once more when the machine did not stop at the
  count it was told to, and the answer says so. A kept save is no longer removed because every run from it ended that way.
  See `docs/experimental-dhyve-backend.md`.
- Experimental: `hairspring bugs <run id>` and `GET /api/runs/{id}/bugs` show each way a stored run failed once, with its seeds, the lines
  that were in none of the passing outputs read and the command that runs the first seed again. They read what is stored and change no result. Not covered
  by the support matrix; see `docs/experimental-bugs.md`.
- Experimental: `hairspring test TARGET --sweep --for 8h` goes on over new seeds until the time is spent and shows each new way of
  failing when it is found; `--stop-after N` ends it after N of them. See `docs/experimental-bugs.md`.
- Experimental: `hs-run` and `hs-choose` (`guest/commands`), two small static programs for x86-64 Linux. `hs-run` runs the test commands you already have in an
  order, at moments and side by side as the trial's seed decides; `hs-choose` lets a script pick its inputs from the same seed.
  No results are published. See `docs/experimental-commands.md`.
- Experimental, off by default: `HAIRSPRING_DHYVE_KEEP_SAVES=N` makes the dhyve backend keep up to N saves, so that a later
  command with the same input starts its seeds at once and does not prepare again. Tried on one real machine
  with one 3 GiB target: a second command with the same input started from the kept save and gave the same results, and a save with
  one changed byte was refused and made again. See `docs/experimental-dhyve-backend.md`. Without it nothing changes.
- The web UI has a new look and a clearer way through it. There is a mark and a pair of bundled typefaces (served by the program
  itself). Starting a run has a page of its own (`/start`, from the Start a run button on every page), and Compare and the Glossary are in
  the navigation. Pages below a section start with a trail back. A run's page shows a mark for every judged trial and leads to its
  failure in one step, its seeds are in their own tab, a trial links to the failing ones beside it, and a failure's page starts
  with its steps. Run states: "No failure seen" is grey, not green. See `docs/web-ui.md`.
- A run whose trials sent no usable property report now says "No property was rated" instead of "Nothing was rated", in the web UI and
  wherever else that headline is shown: its sweep can still have rated trials. The counts have not changed.
- Experimental, off by default: `HAIRSPRING_DHYVE_SEEDS_AT_ONCE=N` (2 or 3) makes the dhyve backend run N seeds at once, each on a host
  core of its own. No results are published. See `docs/experimental-dhyve-backend.md`. Without it nothing changes.
- The web UI's start form takes a time limit, and names the seeds that a sweep will run.
- The web UI has a page that puts two runs side by side (`/compare?a=...&b=...`, or **Compare with another run** on a run's
  page): their facts and counts, their properties, and each seed with both results (same, different, cannot tell, or only in one
  run). It says that it cannot tell what a difference means when the inputs differ or are not known to be equal. See `docs/web-ui.md`.
- Experimental, off by default (build with `--features compose`): `hairspring compose check compose.yaml` says which keys of a Docker
  Compose file could be taken, which would have no effect and which are refused, with a reason for each. It asks
  `docker compose config` to read the file, fetches nothing, and does not show Docker's messages, which can quote a password.
  `hairspring compose pack` copies a project's images, files and settings into one file. It builds, pulls and starts nothing, and
  removes the containers it creates to read the images. That file holds the values of variables and secrets, so use test passwords
  only. Not covered by the support matrix; see `docs/experimental-compose.md`.
- Experimental: a target of `kind = "compose"` runs such a file on the dhyve backend, with all services in one machine. It is saved
  once they are ready, and each seed starts the test service from there. A test that fails and a service that ends are findings,
  with the end and the last output of each service in the bundle. It needs a guest image of its own, named by
  `HAIRSPRING_DHYVE_COMPOSE_INITRD`. This version has not been tested on a real machine. Other targets, their input
  ids and their results are unchanged. The files go into the machine's image without compression; when
  `memory_mib` is too small for them, the error names one that would do. A finding can be
  replayed and confirmed like one of a single program, also from the server; a control is another target of this kind.
- Experimental, off by default: other seeds can be run from a chosen moment of a finished trial of a Compose project too, with
  `branch_points = true` on the target and `hairspring branch`, as for a single program. All services stay as they are at that point. It
  needs a guest image built with `build_image.sh --branch-points --compose MODULES` and the same VM module as for a single program. Not yet
  shown on a real machine and not covered by the support matrix. Each service of any Compose target can now read the present seed in
  `/run/hairspring/seed`; one with a read-only mount at `/run` needs an empty folder `hairspring` in it, or the start is refused with
  an error that says so. A program of a target with `branch_points = true` has the file too. See `docs/experimental-compose.md`.
- Experimental, off by default: a finding of `hairspring branch` can now be replayed and confirmed, for a single program and for a Compose project.
  Its bundle holds the way to the moment its seed started from, and `hairspring replay` and `hairspring confirm` go that way again and check it before they run
  the seed; when it is not the recorded way, the result is inconclusive. A bundle from an earlier version does not hold the way and is refused: run the
  branch again. The bundle of a finding with faults now holds the faults themselves, so a replay does not depend on how a build draws them. Not yet
  shown on a real machine and not covered by the support matrix; see `docs/experimental-dhyve-backend.md`.
- `GET /api/targets` and the MCP `list_targets` tool list the services of a target of `kind = "compose"` (experimental) with their networks and
  what each waits for, before any run, and `GET /api/runs/{id}/trials/{seq}` says in `guest.ends` how a trial's services ended. See
  `docs/api.md`.
- Experimental, off by default: a seed of a Compose project keeps its answer when the log of a service beside the test was longer than what is kept.
  The run, the finding's bundle and the trial's page say whose log was cut and from when. After a cut violations and properties are still kept, in a small room of their own. That room comes out of the
  quarter that the services share, so a service that writes more than its own part can be cut a little earlier; the parts that the test and each service are sure of are as large as before. When a violation or property is lost, or the test's own output is cut, a seed without a finding has no answer, as before. This changes the guest image for Compose projects, so
  **seeds found with the earlier image do not carry over to it**; an earlier image is judged as before. Upgrade the server before its workers. See `docs/experimental-compose.md`.
- Experimental, off by default: `hairspring test --faults LEVEL`, or a `faults` table in a target of `kind = "compose"`, restarts, pauses and
  cuts off services while the test runs. The kinds `kill`, which stops a service for the rest of a trial, and `delay` and `loss`, which make packets to a service late or lose some, and `clock`, which sets the date and time of the whole guest wrong for a while, and `partition`, which splits the services into two groups that cannot reach each other for a while, have to be asked for. `partition` needs the guest image of this version, and the server has to be upgraded before its workers. Each seed has its own faults, always the same ones, and they are kept with the trial and named in
  a finding's bundle. The test can ask for a time without faults (`/dev/hs/faults`), for example before its last check, and with
  `start = "asked"` no fault comes before it says so. With `branch_points = true` as well, a seed that runs from a moment of a trial keeps the faults that had begun and
  brings its own later ones. `compose pack` refuses a mount at or below `/dev/hs`. Not covered by the support matrix; see "Faults between the services" in `docs/experimental-compose.md`.
- Experimental, for targets of `kind = "compose"`: a service that goes on after a Go or Rust panic, a fatal error of the Java machine, a sanitiser's report or a failed assertion is a finding, without a
  test for it. Only the exact forms that these print count, and never what a service said while Hairspring was killing it. **A seed that passed before can therefore be a finding now.** A `checks` table in the target switches each off, and also
  the findings for a crash signal and for a service's memory limit. See "Crashes that are found without a test for them" in `docs/experimental-compose.md`.
- Experimental, only for a target with `faults`: `hairspring confirm --needed-faults` runs a finding's seed with fewer and fewer of its faults, at most 40 times (`--needed-faults-runs`), and stores without
  which ones the seed did not fail in the same way in this trial, or that it did without any. It names no cause and changes nothing in the finding. See "Faults between the services" in `docs/experimental-compose.md`.
- A run's page says under **Now** what a run is doing before its first trial, and shows the run's **Input id**, for a backend that
  reports them; today that is the dhyve backend (experimental, off by default), which can take minutes to get ready. Both are in the
  run's `progress` events, the id as `input_id`; a remote worker passes the id on when both it and the server are of this version. A
  dhyve run that was cancelled now also stops before its image is built and before its machine starts.
- The web UI's Targets page shows each target's backend, what that backend can do and, for a dhyve target (experimental), its
  memory, branch limit and save point; `GET /api/targets` has these in `dhyve`. A failure's page no longer offers Replay or
  `hairspring confirm` where the backend has neither, and says why.
- Experimental, off by default: a dhyve target can ask to be saved once its program says it is ready, with
  `checkpoint_at = "ready"` (and `ready_timeout_secs`, 1 to 3600, default 900, only with it). The program starts first, writes
  `ready` to `/dev/hs/ready` when it can take its work, and reads its seed from `/dev/hs/seed` afterwards; every seed carries on
  from that point, and `branch_limit` is counted from the save. A run says on standard error while it waits (at the start, then every 30 seconds), refuses a guest image from before the
  mode, ends with an error, never a finding, when the program ends, never says `ready` or fills the VM's log first (with the end of its output), and warns
  beside its result when the program never picked up its seed (`warnings` in the JSON, in `GET /api/runs/ID` and on the run's page). An example is
  `guest/dhyve/programs/ready_server.c`. It has been tried with one small Java web server on one machine. Not covered by the
  support matrix; see `docs/experimental-dhyve-backend.md`. Targets without the key run as before.
- Experimental, off by default: a dhyve target may ask for up to 3072 MiB of memory (`memory_mib`; the most was 2048), which takes a
  folder of up to 1504 MiB and 180,000 entries. What has been tried is in `docs/experimental-dhyve-backend.md`. A run now says at its start when unpacking
  a large folder is likely to use up nearly all of `branch_limit`; `checkpoint_at = "ready"` counts the limit from the save instead.

### Fixed

- Experimental, off by default: naming a moment of a dhyve trial by an output line no longer mixes up the two output streams of a single
  program. When a line of over about 2,000 characters (fewer when it is not plain ASCII) was still being written to one stream and a line of the other ended, `--list-lines`
  showed a part of the long line in place of the other one. `--after-line` could then miss a line, or start at another than the one it
  named. Branch counts were right, and runs that were started from one (`--at`) began at the right place, but the output line shown with
  one may be wrong. Compose projects were not affected.
- A worker that could not reach the server for longer than its lease, and whose run was given to another, stops that run at its next progress
  report. Before, it went on to the end, and a worker inside the server could overwrite the trial and step counts of the finished run with its
  own. What it sent after the run was taken over was otherwise refused, before this change too.
- A run that was started again, because its worker was lost or its server restarted, and then used up its time or step limit is shown as limited, like
  any other. Before, it was marked as having incomplete trial data, and what it could say about properties never reached was withheld.
- The text of a run says why a seed that ended gave no answer, such as output that was cut, how many seeds have that reason and the first of
  them; before, it gave only the count. So does the error of a run in which no seed gave an answer. The dhyve backend (experimental, off by default) no longer advises deleting a
  kept save when the program came to its end and only its output could not be used.
- Experimental, off by default: `packaging/dhyve/dhyve-build.sh` compiles `bhyve`, `bhyvectl` and their libraries with the kernel headers of
  the patched source. Before, most of them came from `/usr/include`, and the build said nothing. In `bhyvectl`, `--run` then printed
  wrong details of an exit, and `--getcap` and `--get-all` left out two entries. Hairspring uses none of the three. The script now stops
  if a part would take, or took, an installed header in place of a patched one. The recorded hashes in `dhyve.pin` change with this,
  all but that of `vmm.ko`: files built with the earlier script must be built again before they can be installed.
- The server no longer drops the connection after `POST /api/runs/{id}/cancel` or `POST /api/failures/{id}/confirm` when the
  request's body comes a moment after its head. The work was done, but the client could lose the answer. The
  server now reads and throws away what the client still sends, up to 2 MiB and for at most 3 seconds, before it answers. See
  `docs/architecture.md`.
- A replay or confirmation could say that the environment differs (`hermit.version (recorded ..., now unavailable)`) although nothing
  had changed. That happened when `hermit --version` could not be started for a moment, for example while another process
  still had the file open for writing, and a server then went on saying it until it was restarted. It is now tried again. See `docs/determinism.md`.
- One trial record that the server cannot take no longer costs the whole batch it was sent in (up to 256 trials). The server stores a
  marked stand-in for that trial, which counts for nothing (`refused` in the API), and keeps the others. A run with such a trial
  never ends as passed, and a warning on it says how many there were and why. See `docs/architecture.md`.
- A trial on a remote worker whose program declares so many SDK properties that their catalog is over the server's 2 MiB request limit is stored
  like any other. Before, that trial was lost, every later trial that used one of the properties was stored as refused, and a run that passed
  ended inconclusive. The worker now sends such a catalog ahead of the trial, in parts. **Upgrade the server before its workers:** with an older
  server the worker says that the server is too old for it, and the run is marked incomplete as before. The limits are unchanged.
- One odd line printed by the program under test no longer costs a run its results. A count of work or a source line number above
  2^63-1, or an invisible character (such as a zero-width space) in the text of a violation, made the server refuse the trial, so
  the run ended in an error and the finding was not shown. Such a number is now capped, and the character becomes a space.
  The same went for counts of one property that add up past 2^64-1 (now capped), for a violation text that starts with
  words only the server writes (now shown with `reported: ` in front), and for a program with more than 8,192 properties
  that first times out and then finishes (its records are now sent in more parts).
- Experimental, off by default: `HAIRSPRING_DHYVE_CORE` now decides which host core runs a dhyve guest's processor. Before, it held only
  the VM program's process, and the guest ran on host core 0. By default the guest now runs on core 1. Every dhyve input id changes
  once, so saves kept by an earlier build are not used, and a kept save is used only on the core it was made on.
- `POST /api/runs` refuses an unknown field with a 400. Before, a `max_trials` put beside `budget` was ignored and the run used the
  target's own number.
- A sweep whose caller said how many seeds to run, and which ends before its last seed with no failure, is now stored as
  `inconclusive`. Before, it was stored as `passed`: `hairspring test` and `show` said `INCONCLUSIVE`, but `hairspring results` and
  the API said `passed`, and the web UI showed "Finished" in its list and "Stopped early" on the run's page. The web UI now shows
  "Inconclusive", and the run's page still says how many of the planned trials ran. The same now holds for a sweep started with
  `max_trials` over HTTP or MCP, or from the web UI's form; for those, `show` said `PASSED` too. A script that starts such a sweep
  and waits for `passed` must expect `inconclusive` too. `hairspring gc` keeps inconclusive runs unless told otherwise, so it now
  keeps these. The exit codes of `hairspring test` are the same, and runs already stored keep their state.
- A run's page no longer stops following the run's events after ten minutes, when the server ends each event stream, or after a
  failed request for them; and the Activity tab no longer lists every event twice once the run ends.
- Experimental, off by default: with `checkpoint_at = "ready"`, a dhyve program that took more than about five minutes to say `ready`
  was ended because the virtual machine's log was full, whatever `ready_timeout_secs` said. The log's limit now grows with
  `ready_timeout_secs`, so a run needs more free disk space while it waits (1.5 GiB for the log at the default 900 seconds, 6 GiB at
  3600).
- Experimental, off by default: now and then a dhyve trial was counted as a host error ("the resume command was not taken (another
  line came first)") though nothing was wrong with it. Two lines at the start of the virtual machine's log can come in either order,
  and the trial was ended when they came in the less usual one. Every order seen is now accepted, also when a trial uses up its
  `branch_limit`.
- dhyve backend: a trial whose VM would not end left a copy of the guest's memory (`state_mem.bin`) under the state directory. It is now
  removed; the logs are still kept.

### Changed

- The web UI has one page for a failure and the trial that ran it, at both of their addresses. What failed and its most important limit come first, then one button for what to do next,
  then what was recorded, with replay, confirmation and the bundle beside it. A run's page also starts with its answer, and a failure with its seed comes first in it. Pages use the width of the
  window up to 1,440 pixels. A trial that did not fail is called "did not fail" in the trace, the tables and the searches. A check says what happened to the failure, for example "Failed again", and not "Pass". The failures in `GET /api/runs/{id}` have the new key
  `seed`. See `docs/web-ui.md` and `docs/api.md`.
- A check without an answer no longer moves a failure's finding. A confirmation in which a check is inconclusive is passed over when its
  other checks show nothing against the finding so far and nothing beyond it, for every backend. Before, a server that could not start
  Hermit moved a confirmed failure back to candidate, and a "not reproducible" one too. A miss or a control that failed counts as before,
  and so does a seed that failed in another way than recorded: it takes a "not reproducible" failure back to candidate. It no longer lowers
  a stronger finding.
  The try is still stored and listed: the failure page, `hairspring confirm` and `hairspring show` say that the latest confirmation
  changed nothing, and `GET /api/failures/{id}/checks` and the MCP tool `get_failure_checks` name it in the new field
  `latest_without_answer`. Findings are worked out when they are read, so
  a failure that an earlier version showed as candidate for this reason shows its earlier state again. When a failure holds the most
  checks it can, confirmations without an answer are dropped first and the ones that its finding rests on last.
- `hairspring confirm` takes its exit code from the checks of the confirmation it has just made, not from what earlier ones found. It
  exits 3 when a check that was asked for gave no answer or did not run. Before, it exited 1 when the reruns and the replay repeated the
  failure and `--strict-verify` or `--control` gave no answer, and 0 when one of the reruns and the replay missed and the other gave no answer.
  A confirmation that ran out of time exited with the code of the earlier finding.
- A worker says which backends its machine can run (`capabilities` in `GET /api/workers`): the ones whose machine check finds
  nothing missing. Before, a remote worker always said `sim` and the server's own said `embedded`. The dhyve backend
  (experimental) now says that a target may have several processes.
- Trials, and the failures of a run on this machine, are stored as they are judged, on every backend, instead of when the run ends. A run that is
  cancelled from the web page or the API, or that crashes, keeps what it had judged, and its trials can be read while it goes on. A finished
  run holds the same rows as before. A run that is started again after a crash and then fails nothing is stored as failed if its first attempt had found a failure. The bundle of a failure found by a remote worker still arrives with the run's result.
- A run that crashed after it had seen a failure, and passes when it is tried again, now ends as failed instead of passed. If only the failing
  trial was stored, and no failure record, a new `failing_trial_dropped` event of the run names its seed, trial and reason.
- Experimental, off by default: the dhyve guest image changed, and **seeds found with the earlier image do not carry over to it**
  (nor do the earlier image's results). Before the program starts, the launcher now turns scheduler autogroups off. Linux put
  each session in a group of its own, so a thread held back by a seed (demoted to `SCHED_IDLE`) still got about half the
  processor against a thread of another session; with autogroups off it gets almost none. This is the fix for issue 331.
  On one Intel Xeon machine a held-back process stayed held back
  for longer, but about as many seeds found the planted bug as before (36 and 37 of 50). The guest kit is rebuilt (new size and
  SHA-256 in `guest/dhyve/get_guest_image.sh`, and `KIT_TAG` is now `v0.1-RC4`, which is the name the next release must
  have). `get_guest_image.sh` refuses a kit from an older release, such as the v0.1-RC3 kit, with a message that says so.
  The published v0.1-RC3 kit still works with the published v0.1-RC3 program. Old bundles still read.
- Experimental: a ready mode for the guest launcher (`hs-launch ready-run`), off unless the archive says so, so that a program
  can say when it is ready and read its seed afterwards, with a line at the end of a trial (`HS_SEED_READ 0` or `1`) that says whether the seed was handed to a process that had the pipe open (a hint, not proof that it was read). A target asks for it with `checkpoint_at = "ready"` (see the entry above and `docs/experimental-dhyve-backend.md`); see `docs/dhyve-internals.md`.
- The GitHub Action's `version` input now defaults to `v0.1-RC3` (it was `v0.1-RC2`). A workflow that does not set it gets
  the new release, in which an undecided run exits 3 and not 0.
- Experimental, off by default: the dhyve backend checks the checkpoint before each trial much faster. The check still
  covers every byte, but it hashes only the memory pages that are not all zeros, on up to four threads. On the one machine we
  have timed, a seed of a small program took about 2 seconds at 256 MiB (it was about 3) and about 6 at 2048 (it was about
  19). The guest, the bundle format and `checkpoint_sha256` are unchanged. Not covered by the support matrix.
- Experimental, off by default: dhyve targets can now hold about twice the files at the same `memory_mib`. The program's archive
  is compressed (gzip, a fixed level, the same bytes for the same tree on every host) and the kernel is told, on its command
  line, to let the RAM disk take the memory that is free while the archive is unpacked. The tree limit is now half of the memory
  above 64 MiB: 96, 224, 480 and 992 MiB at 256, 512, 1024 and 2048 (with v0.1-RC3 it was 48, 112, 240 and 496); the entry limit
  is unchanged. The archive and the files are also checked together against the memory before any VM starts (the files, the
  archive and a reserve of `88 MiB + memory_mib / 20 + 3 KiB for each entry`), and the refusal names the smallest `memory_mib`
  that would do, or says that none does. A run now prints at its start about how much room is left to write (25, 48, 94 and 185
  MiB at the limits, measured under QEMU, and 25 MiB confirmed on a real machine at 256 MiB), and what a full disk does to the program. A guest that panics while it unpacks is no
  longer reported as an image that cannot run programs. The new limits were run once on one Intel Xeon machine (real software files at the limit at 256, 512, 1024 and 2048 MiB, and the worst case at 256, 1536 and 2048): the guest unpacked and ran them and every seed repeated over three fresh prepares. The checkpoint used 0.68, 1.03, 1.68 and 3.02 billion branches, so at 2048 MiB with full files about 0.98 billion of the default 4 billion are left for a seed.
  **Seeds recorded with an earlier build do not carry over**: the archive and the kernel command line are part of the input id
  and have changed. The bundle gains `archive_encoding`, which names the
  compressor's version. `docs/experimental-dhyve-backend.md` now says what shares the memory, that a full disk can look like a
  bug, that `fsync` has no effect on a RAM disk (so power-cut bugs cannot be found), that the guest has one core, how much of the
  branch limit a big unpack uses (measured on one machine), and what fits at each size, and corrects the reason given for the limit.

## v0.1-RC3 (2026-12-29)

### Added

- Experimental: the release attaches `hairspring-freebsd-x86_64` (the `dhyve` backend and web UI included) and
  `hairspring-dhyve-guest-kit.tar.gz`, each with a `.sha256`. `packaging/dhyve` holds our port of dhyve as one patch for
  FreeBSD 15.2-RELEASE, and scripts to build, install, check, load, unload and remove it. `guest/dhyve/get_guest_image.sh`
  builds the guest image from two pinned Ubuntu packages.
- Documentation: a new index at `docs/README.md` that starts with which route fits your machine; the FreeBSD (dhyve) pages are
  rewritten for a new reader, with the maintainer detail moved to `docs/dhyve-internals.md`; the early design papers `SPEC.md`
  and `PLAN.md` moved to `docs/design/`.
- Experimental, off by default: dhyve targets can run real programs from container images without trimming them. New target
  keys `memory_mib` (256 to 2048 in steps of 64; the default, 256, is unchanged) and `branch_limit` (1,000,000,000 to
  4,294,967,296 (2^32, the width of the kernel module's counter); default 4,000,000,000) are refused on other backends and kinds. The tree limit follows the memory (a quarter
  of the memory above 64 MiB, 15,000 entries per 256 MiB), is checked before any VM starts, and a refusal names the
  `memory_mib` that would fit; the run's waits, free-space check, input id and bundle follow the memory. The guest now brings
  loopback up, sizes the root RAM disk at 60% of the memory, gives `/dev/shm` a tmpfs of 25%, adds `/dev/ptmx` and `/dev/tty`,
  and the host adds `etc/hosts`, `etc/passwd` and `etc/group` when the tree has none (an empty `hosts` is filled). The guest
  image and kit change, so seeds from an earlier image do not carry over (no release has carried the earlier one).
  A prepare now checks free space for twice the memory plus logs plus the image before it starts, and a trial that does not
  pass no longer keeps `state_mem.bin`, a full copy of the guest's memory. `dhyve-host-check.sh` gains `--memory MIB`. Not covered by the support matrix; see `docs/experimental-dhyve-backend.md`, "The guest's memory" and
  "Bringing a program from a container image". All four sizes in the table there have been run on one real machine.
- The release now also attaches `hairspring-src.tar.gz` (the source of the tagged commit, with its `.sha256`), which holds the
  FreeBSD set-up scripts for the experimental dhyve backend; `packaging/dhyve/README.md` fetches it from the release.
- Experimental, off by default: the dhyve guest kit now holds an example, `lost-update` (a static Linux x86-64 program with a
  planted race, built twice and compared like the kit's other programs), its source `lost-update.c` and a ready
  `hairspring.toml`, so a first run needs no program of your own. The kit archive is now ten files, 74,297 bytes (with the guest changes in the first entry above). Not covered by the support matrix; see `packaging/dhyve/README.md`.
- Experimental: `packaging/dhyve/README.md` is now one path in order, each step marked "ordinary user" or "administrator":
  get and check the release files and the source archive, unpack the kit, build, have root check the hashes and run a root-owned
  copy, load the module, make the guest image, write and load the settings file, `hairspring doctor`, a first run, a sweep,
  repeat a failing seed, what to do after a restart, and unload. It has a table of times, download sizes and free space.
  Root works from a copy in `/root`, checks copies of the five built files against the pin before installing, and the check is run
  from the README itself by a script test. `docs/experimental-dhyve-backend.md` now says where `hairspring.toml` is read from, shows the real summary lines of a sweep
  and the shape of a sweep's text output, the real text of a refused run, and records that an account outside `wheel` and one restart have now been tried.
- Experimental, off by default: the dhyve backend can run a Linux program of your own. A `process` target with
  `backend = "dhyve"` and a `rootfs` directory builds a reproducible archive of that tree, appended to the guest image, and
  judges each trial from the program's exit status and framed output. Hermit-only keys are refused for such a target,
  `rootfs` is refused elsewhere, and a default build loads the file and runs its other targets. The tree is counted the way the guest counts it (48 MiB in whole pages, 15,000 entries), the guest recounts it before
  running, and a tree the guest could not unpack whole is never run. Not covered by the support
  matrix; see `docs/experimental-dhyve-backend.md`.
- Experimental: `python -m hairspring.explore` (in `sdks/python`) explores the schedules of an asyncio scenario on a
  deterministic event loop (virtual time, one seed), searches by seed or by cancelling a named task at each of its
  suspension points, and writes a failure file that replays the same steps. Standard library only, no Hermit. One loop in
  one process; separate from the `process` backend; Python's status in the support matrix is unchanged. See
  `docs/python-asyncio.md`. By default it explores only schedules the stock loop could produce; a cancel is never
  injected into a task that is already being cancelled; replay checks the program's hash before importing it.
- `hairspring check TARGET [--max-states N] [--max-depth N] [--format json]` visits every reachable state of a
  simulation target, breadth-first, and says one of three things: a violation exists (with a shortest trace, a bundle
  file and `hairspring replay` on it fails), no violation exists within these limits (every reachable state was
  visited), or a limit was reached and nothing is concluded. Exit 0 only for a completed search with no violation, 1 a
  violation, 2 an error, 3 nothing concluded. It is about the model, not the real program. States are told apart by a
  new opt-in `Sim::state_key` (exact bytes, default "not provided"; a target without it is refused), not by
  `signature`, and the check stops with an error if a key is shown to leave something out (compared against the enabled
  actions and the state text) or two enabled actions share an id. The built-in `lock-lease`, `pubsub-buggy` and
  `pubsub-atomic` targets provide it. See `docs/check.md`.
- `hairspring doctor --backend NAME` runs that backend's machine check and prints what is met and what is missing, with
  how to fix each. Exit 0 when nothing is missing, 4 when something is, 2 for a name no backend has (the error lists the
  names). `--backend hermit` prints exactly what `--process-backend` prints, which is unchanged. Every backend now has a
  `probe()`; the default has nothing to check, and only the Hermit backend and the experimental dhyve backend (in builds that have it) check anything. The Hermit host
  checks moved from the CLI crate into `hairspring-hermit` with their output unchanged.
- Backends are now chosen by id. A `process` target may carry an optional `backend` key; without it the target runs
  under Hermit, as before, and every existing config means what it did. `"hermit"` is the only value a default build runs (`"dhyve"` needs a build with that feature); any
  other value is refused when the config is read, and, for a string value, the message does not repeat it (a value of another type gets the TOML library's snippet, as for every other key). A target is never moved to
  another backend when the one it names is missing: the run stops with `backend choice refused: ...`. Two backends
  registered under one id, or a backend that cannot run the target's kind, are refused the same way.
- Each backend now states its identity (id, display name, version), its capabilities (`replay`, `confirm`, `shrink`,
  `strict_verify`, `snapshot_branch`, `fault_injection`, `multi_process`, all `false` unless the backend has the
  feature) and its limits. `GET /api/targets` and the MCP `list_targets` tool add `backend` and `capabilities` to each
  target; `capabilities` is `null` when the server's engine has no backend registered for the target (not "no capabilities"). A flag
  `snapshot_branch` means the feature is exposed to callers, which no backend does today. The existing fields are
  unchanged.
- Confirming a failure from the web UI or the API, off by default. `hairspring serve --max-confirmations N` (0 to 4,
  default 0) turns on `POST /api/failures/{id}/confirm` for the `run` role. It runs the confirmation pipeline on the
  server's own engine with the defaults of `hairspring confirm` (3 reruns, 120 seconds) and stores the checks the same
  way, as a trusted runner; nothing is queued to a remote worker. A failure has at most one confirmation running, at
  most N run at once, and a request beyond either is refused with `409` or `429` and `Retry-After`. With the default
  of 0 the route answers `403` with `confirmation from the browser is not enabled on this server`. `GET
  /api/failures/{id}/confirm` says whether one is running. `GET /api/me` adds `can.confirm`, true only when the
  setting is on and the role allows it, and `confirm` with the budget and the cap; the failure page shows a Run
  confirmation control, with a step that says what it costs, only when `can.confirm` is true. SECURITY.md states that
  with the setting on any `run` token can move a claim either way and keep the confirmation slots busy.
- `hairspring serve` now stops on SIGTERM as it does on Ctrl-C, ending a running confirmation between checks (the run
  in progress finishes: a matched rerun is stored inconclusive, a replay that reproduced is stored pass, and checks that
  did not run are skipped). A run cut short by the stop itself (for
  example when systemd also signals the Hermit process) is not judged: its check is stored skipped, as Ctrl-C does for
  `hairspring confirm`, so the confirmation stays unfinished and the finding does not change. The server waits up to
  half a second for the stop to be heard before it treats a run killed by SIGTERM, or a replay that did not reproduce,
  as a miss, so a stop that reaches it later than that is not noticed; the strict verify has no such handling. The
  systemd unit in docs/deploy.md now sets `KillMode=mixed`, which avoids the window.

### Changed

- **Exit status change.** `hairspring test --sweep` with a named `--seeds` range that stops before its last seed, with no
  failure, is now `INCONCLUSIVE` and exits 3; it printed `PASSED` and exited 0. The output says how many seeds ran, why it
  stopped and where to go on from. `--budget-secs` goes up to 86,400 for a local run; the server, its workers and MCP keep 600.
- A run (a sweep, or a plain search on the Hermit and dhyve backends) with no failure in which any trial gave no answer
  is now `inconclusive`, not `passed`: `hairspring test` exits 3 and says how many seeds gave no answer and why (a trial that reached its own limit, output that could not be used, a
  failure in the host). A trial that ran out of time after printing a violation marker is named UNPROVEN, with a hint to
  allow a longer `trial_timeout_secs`, and is not a violation. Runs now have a state `inconclusive` (`gc --state` takes it,
  but `hairspring gc` keeps it by default, as it may hold the only record of an UNPROVEN trial); runs already stored keep
  the state they were saved with. Upgrade the server, workers and CLI together: an older server refuses a newer worker's
  `inconclusive` report, and an older CLI shows such a run as `error`. A search stored by an older worker reads as
  `inconclusive` when it reports any trial without a verdict, including one cut by the run's own limit; that is the safe
  way to read it. A run the server finds to have a violation row but no failure record from its worker is `failed`, and
  its text says so and names the lowest violating seed. A search on the WebAssembly backend whose first trial runs out
  of the run's time is now an error (nothing was tested), not `PASSED`.

- First-run documentation. The web UI sections of `docs/quickstart.md` moved to `docs/web-ui.md`; the quickstart now
  has a section on confirming a failure and a ready config for the C example
  (`examples/language-fixtures/c/hairspring.toml`). The README has prerequisites, a line on who can use the `process`
  backend, the output `hairspring test pubsub-buggy --seed 5` prints today and the missing crates in its layout.
  `docs/testing.md` says which tests need PostgreSQL, Hermit, Docker or a language toolchain. The scripts in
  `scripts/` are now executable. No language's support status changed.
- wasmtime moves from 49.0.7 to 48.0.12, the long-term support line, which carries the fixes for the December 2026
  advisories (RUSTSEC-2026-0633 to 0643, 0646 to 0648, 0691 to 0693); no fixed 49 release is listed. The `wasm` backend uses
  only the core-module API with Cranelift, so most of them cannot be reached from it; the two Cranelift code-generation
  advisories (RUSTSEC-2026-0634 and 0637) can, by a guest module large enough to hit them, which is why the update
  matters. serde_json goes to 1.0.157 (RUSTSEC-2026-0649, 0650, 0659), rustix to 1.1.6 (RUSTSEC-2026-0486), and serde,
  serde_core, serde_derive and pin-project-lite to releases that are not yanked. A bundle does not record the wasmtime
  version, and a bundle recorded on 49 replays on 48. One fuel difference: 48 charges fuel for the whole size of a
  `table.grow` before trying it, so a guest asking for billions of elements now stops on fuel instead of being refused
  with -1; a request above the table cap but within the fuel budget is still refused.
- Replaying or confirming a bundle recorded on a different backend than the target's now runs nothing and reports a
  changed environment, instead of failing with an `invalid bundle` error. `hairspring replay` and `hairspring confirm`
  exit `3` (they exited `2`). `POST /api/replay` and the MCP `replay_bundle` tool answer with `ran` false,
  `environment_changed` true, `reproduced` false and no steps; the `ran` field is new and is left out when the replay
  ran, so existing replies are unchanged. A confirmation stores one inconclusive `bundle_replay` check with the detail
  `ran: false`. The message names the two backends only when this build knows them.
- Replaying a bundle that records an environment field this build does not know no longer ends in `NOT reproduced`.
  Bundles now carry `param.env.fields`, the list of the environment fields they recorded; a build that finds a name it
  does not know (in that list, or as a `host.`, `hermit.`, `env.` or `target.` param) warns that the bundle may have been
  written by a newer build and counts it as a changed environment, so a replay that does not reproduce exits `3`, and one that
  reproduces still exits `1`. An unknown field is treated as one that must match unless the bundle marks it
  informational. A list that names a field twice, or names a known field the bundle does not record, counts as changed.
  Builds from before this change do not read the list and cannot give this protection. The environment
  fields are now declared in a registry, one table per owner, with a comparison rule each; all existing fields keep
  their names, value forms and results.

### Fixed

- `hairspring test` on the experimental dhyve backend now says why a host is refused (the `vmm` module is not loaded, or
  the device or socket directory is not this account's) and what to do, in place of "the result was refused: error text
  exceeds 500 characters". Any backend's error text over 500 characters is cut with `...` at the end and no longer lost.
  The text names `dhyve-module.sh load`. A finding with a long message, such as a guest violation line of 600
  characters, is kept as a finding with its bundle and exit status 1, and no longer refused for being too long. The same
  goes for a simulation whose state or action label is long: it is cut to the server's limits (4,000 and 500
  characters) with `...` at the end.
- On the experimental dhyve backend, the wall budget now starts after the prepare, and a run that judged no trial, or
  only inconclusive trials, is an error and no longer a pass.
- Opening a file the guest controls now sets `O_NOFOLLOW | O_NONBLOCK` on FreeBSD, OpenBSD, NetBSD and DragonFly BSD as it
  already did on Linux and macOS, so a symlink or a FIFO left at the path is refused there too. A platform with no known
  flag values (including Linux architectures other than x86, x86-64, riscv64, arm and aarch64) is now refused with an
  error instead of being opened with no flags. Linux and macOS behave as before.
- The web coverage gate (`scripts/check-coverage.mjs`) now validates every configured web threshold before comparing
  it with a report: each must be a finite number greater than 0 and at most 100. A malformed value (`null`, a numeric
  string, zero, a negative number or a number above 100) used to be coerced in the comparison and silently disabled
  that metric's floor; the checker now refuses it with exit 2.
- The error for a target whose backend is not available in the build now reads `backend choice refused: backend
  `hermit` is not available in this build`; it used to read `no backend available for target kind `process``. The
  same words are used when a hand-built target names a backend this build does not know, without repeating the name.
- A worker's failure report is now refused when the bundle it carries names a different target from the failure's, and
  every way of confirming a stored failure (the API, `hairspring confirm` by failure id or run id, `hairspring test
  --confirm`) refuses a stored failure whose bundle is for another target, before anything runs. `hairspring confirm
  <run id>` goes on past a failure the service refuses, names it, and exits with an error at the end; a failure whose
  bundle is missing is refused in the same words as the server's. A confirmation whose every check is inconclusive
  still counts as finished and can move a confirmed failure back to candidate; that rule is unchanged.
- Programs run with `--base-env=minimal` or `--base-env=empty` now receive the target's `env`, `HAIRSPRING_SEED`,
  `HAIRSPRING_PROC`, the events-file path (when the events file is on) and the pinned `PATH`, `LANG`, `LC_ALL` and
  `TZ`. Before, Hermit dropped them under those modes, so `env` entries and the events file silently did nothing there.
  Hairspring adds one `--env=NAME` per variable. Values stay out of the command line. A name you already pass with
  your own `--env` keeps your value. Nothing changes under the default base environment, or with a Hermit `--config`,
  `--from` or `--image`, where you get a warning instead. This changes what such programs see, so their schedules
  change. The new target key `pass_env = false` restores the previous behaviour. Bundles now record the setting
  (`env.guest.passed`). Replaying an older `--base-env=minimal` bundle with the new default reports a changed
  environment, and a replay that does not fail exits 3 (inconclusive). `--base-env` is now read case-insensitively, as
  Hermit reads it, so `env.base_env` records the real mode for a spelling such as `Minimal`. A target `env` key, or an
  `--env` in `hermit_args`, that names `HAIRSPRING_PROC`, `HAIRSPRING_PROC_PID` or `HAIRSPRING_EVENTS_FILE` is now a
  configuration error.
- The GitHub Action's `version` input now defaults to `v0.1-RC2` (it was `v0.1-RC1`). A workflow that does not set
  `version` downloads the v0.1-RC2 binary, checked against that release's `SHA256SUMS`; set `version: v0.1-RC1` to keep
  the old one. `docs/ci.md`, `docs/deploy.md`, `docs/quickstart.md` and `docs/upgrading.md` and the installer's help now
  name v0.1-RC2 as the current pre-release.

## v0.1-RC2 (2026-11-05)

### Added

- Token labels. An entry in `--tokens-file` or `HAIRSPRING_TOKENS` may carry a label after the role, separated by one
  space (`token:run ci bot`). Entries without one are read as before. A label is 1 to 64 characters from ASCII
  letters, digits, space, `.`, `_` and `-`, must differ from every other label (ignoring case), and must not contain a
  configured token; otherwise the server does not start, and the error does not repeat the token. Only the operator
  can set a label. `GET /api/me` returns `label` to the holder of that token and to no one else, and the server's log
  lines for creating a run, starting a replay, registering a worker and changing a worker's trust now name the caller
  as `label (t:<key>)` or, without a label, by the key alone. A replay is logged once a replay slot is held. Actions
  taken through MCP over HTTP are not yet logged with the label. A label is not a secret and not proof of identity.
  The message for an unknown role no longer repeats the text in the role slot.
- `hairspring serve --trusted-proxy ADDR[,ADDR...]` (or `HAIRSPRING_TRUSTED_PROXY`) names reverse proxies, by
  address or network, whose `X-Forwarded-For` header gives the client address for the rate limit, for the check that
  refuses a valid token while its address's anonymous budget is used up, and, without tokens, for the per-caller
  event-stream cap. The header is read only on connections from a listed proxy, from the right, skipping listed
  proxies and stopping at the first address that is not one; entries further left are never decoded or parsed, so
  malformed text there, including bytes that are not ASCII or not valid UTF-8 on the same line as the proxy's
  entry, no longer causes a fallback. With a network of up to /8 (IPv4) or /32 (IPv6) listed, a client inside it
  can still choose its counted address through an appending proxy; SECURITY.md lists this and two further cases. A missing header, a malformed entry on the way to the client
  address, one that needs more than 1024 bytes or 16 entries counted from the right, or a header of only listed
  proxies falls back to the connecting address. `Forwarded` and `X-Real-IP` are not read, and the open-mode `Host`
  and `Origin` checks never use forwarding headers. Refused at startup: networks wider than /8 (IPv4) or /32 (IPv6),
  the unspecified address and ranges starting at it, and IPv4-mapped or IPv4-compatible IPv6 entries; a repeated
  entry is listed once, and an error message repeats at most 16 characters of the entry, control characters
  escaped; for an IPv4-mapped entry the message suggests the IPv4 form only when that form would be accepted,
  and the unspecified address and ranges starting at it are explained as addresses no proxy connects from. Without the flag nothing changes: forwarding headers are ignored and all callers
  behind a proxy share its address, so unauthenticated traffic through the proxy can cause valid tokens arriving
  through it to be refused. SECURITY.md describes how to configure nginx and Caddy to overwrite the header.
- `GET /api/workers` also reports, for each worker, a `state` (`busy`, `idle` or `not_seen_recently`), the parsed
  `capabilities`, the jobs it holds (`current_jobs`, at most three, and the count `leased_jobs`), and the response has a
  `queue` with the number of jobs waiting and the number held. The `read` role is enough; `id` is still left out for
  that role, and no secret, digest, job payload, error text or guest output is returned. Existing fields are unchanged.
  Both stores answer the same way (two new read-only queries on the job table; no schema change).
- `hairspring gc --older-than 30d` reports what retention would remove and removes nothing by default: runs by state,
  failures, stored check results, trials, events, jobs, trial trees, stored blobs and bytes, and bundle files in
  `--bundle-dir`. The report ends with `--apply --cutoff T --expect-runs N --expect-digest D`: the report's cutoff
  (milliseconds since 1970, from this computer's clock), the number of runs and a digest of their ids. With those, the
  apply looks at the runs that were old at that cutoff and removes them only if they are the runs the report showed;
  otherwise nothing is removed. A run that stops qualifying while it is being removed is kept and listed with its
  reason. Queued and running runs and runs with a queued or running job are never removed; failed runs are kept
  unless `--state failed` is given; a trial tree is removed whole or kept whole; blobs go only when nothing refers to
  them; a symbolic link is never followed, and a bundle file is removed only if the bundle directory and the file are
  still the ones that were read and hashed. `--json` prints one JSON document; exit 2 for an error, a refused
  `--apply`, an apply that removed fewer runs than the report showed, or a removal that stopped part-way. Run
  `--apply` when no worker is running jobs: a new failure whose bundle text is identical to one being removed can be
  left without its stored bundle. The report takes no lock that a worker or the server waits for (its counts are an
  estimate as of one snapshot, which the apply checks again); the apply works in short batches, each checking the
  blobs of its runs together, but each batch reads the whole trials table, so run it off-peak on a large store. Only
  one `gc` runs against a database at a time; a second one says another is running and exits 2. No schema
  change; SQLite and PostgreSQL behave the same. The database file does not shrink, and the UI still shows a removed
  run as "may have been removed" (no "expired" state yet). See "Retention" in `docs/architecture.md`.
- `GET /api/me` returns the caller's role (`read`, `run` or `admin`), what that role may do, and whether the server is
  in open mode. It needs a valid token like the other read endpoints (401 otherwise) and never includes the token or a
  digest of it.
- `GET /api/runs` and `GET /api/failures` page with `cursor` and `next_cursor`, as the property and trial lists do, and
  take filters: runs by `state`, `target` and `mode`; failures by `run`, `property` (a prefix) and `status`. `limit`
  defaults to 50 and is at most 500. A value that is not valid is now a 400 with a JSON body that names the parameter.
  A list can be read down to position 100000; a page that would continue past that has no `next_cursor`.
  Both stores give the same rows in the same order. See "Paging and filters on the runs and failures lists" in
  `docs/architecture.md`.
- `GET /api/search?q=...` finds ids and names: run ids, failure ids, property ids and target names by their start, and
  seeds and schedule fingerprints exactly. It returns hits in groups of at most 5, with `more` naming the groups that
  have others, and never returns guest output, bundles or failure messages. Runs and failures are newest first, targets
  in name order, properties by newest run and then by id within a run, seeds as the runs started with the seed and then
  the trials that ran it, and schedules by newest run and then by trial. The text is 1 to 64 characters from ASCII
  letters, digits and `_ - . : /`; anything else is a 400 that does not repeat it. It needs a valid token (any role) and
  counts against the rate limit. It looks in the 1000 newest runs (10 for property ids, which are not looked for when
  the text is a whole run or failure id, digits or a fingerprint), plus a direct lookup of a whole run or failure id of
  any age, so an empty answer means "none among the recent runs"; `scope` in the answer says how far, including how
  many runs' property catalogues were read. Both stores give the same hits. No schema change. See "Search" in
  `docs/architecture.md` for the measured worst-case cost.
- The web UI's top bar has a search box over `GET /api/search`: debounced, grouped hits (runs, failures, targets,
  properties, seeds, schedules) in a listbox you can drive from the keyboard (Down, Up, Enter, Escape), with an honest
  "No matches." that says how far the search looked. It fits a 320 px screen, shows property ids as escaped text, stops
  after a 429 until the server's retry time, and is not drawn at all when the server answers 404 to `/api/search`.
- A Hermit bundle records hashes of the target's command line and working directory (`target.command.sha256`,
  `target.cwd.sha256`; no paths or arguments are stored). Replay warns when either differs, still runs from the current
  configuration, and a miss then exits 3 (inconclusive). Older bundles replay as before and say the fields were not
  recorded.
- `hairspring test --sweep --confirm` runs the confirmation pipeline (the defaults of `hairspring confirm`) on every
  failure row the sweep stored, once the sweep ends, and prints each result. It works on the command line only: the
  server does not confirm sweeps by itself and workers do not run confirmations. A `sim` target is skipped with a
  note, since it cannot be confirmed, and the sweep carries on to the later targets with its own exit status.
- The Runs and Failures pages of the web UI have filter bars (runs by state, run type and target; failures by run id,
  property id prefix and state) kept in the address, and a **Load more** button that adds older pages. The newest page
  still refreshes by itself, a failed load keeps the rows already shown, and a list filtered by state shows a State
  column. The "Showing the newest 50 failures" note is gone: the server now says whether older failures exist. This
  needs the paging parameters of `GET /api/runs` and `GET /api/failures`.
- The run page's activity panel shows each event as a titled line with labelled facts instead of raw JSON, with the raw
  event behind a "Raw event" disclosure.
- The run page has four tabs under the run's facts: Properties, Seeds and trials, Failures (with a count) and Activity.
  The chosen tab is kept in the address as `?tab=...`, and the plain run address opens Properties. The tab row scrolls
  sideways on a phone. The run page now also shows the coverage chart, on the Properties tab, so it makes a new request,
  `GET /api/runs/{id}/coverage`, which is repeated while the run is live. The page's event stream stays open for the
  whole page, whichever tab is showing.
- `scripts/check-embedded-ui.sh` checks that a release binary serves the web UI built from the repository's `web/`
  source, and fails on an older UI. The release workflow runs it after each binary is built, `make release` runs it
  after the build, and `make check-ui` runs it on its own.
- `hairspring serve --organisation NAME` (or `HAIRSPRING_ORGANISATION`) shows an organisation name in the web UI's top
  bar. It is plain text of at most 80 characters, with no logo. `GET /api/health` carries it as `organisation`, only for
  a caller with a valid token (or any caller when the server has no tokens), and leaves the field out when no name is
  set. A health request that carries a token is counted as other endpoints count it: a valid token's health requests
  count against that token's own allowance, and a wrong token's against the client address's allowance. The field is
  left out (the answer is still 200) once the token's own allowance is used up, or while the address's allowance is,
  so health cannot be used to guess tokens, and one token polling health does not use up the address's allowance
  for other tokens. A request without a token is never limited.

- The web UI asks `GET /api/me` for the caller's role once per page load, and again after the token changes. When the
  role cannot start runs (`read`), the Runs page disables Start run and Start sweep and says so in one line, instead
  of waiting for a 403. If the server cannot answer, or takes longer than 5 seconds, the button stays available and
  the server still decides.
- The Workers page shows, for each worker, its state (Busy, Idle or Not seen recently), whether it is trusted, the
  capabilities it stated, the run it is holding and when it was last seen, with the number of jobs waiting and held
  above the table. The table sits in a scroll region so it fits a 320 pixel screen. A `read` caller sees no Id column
  and is told why (an id is a credential, shown from the `run` role). It only reads: trust is still set through
  `POST /api/workers/{id}/trust`. Against an older server that does not send the new state, capability, held-job and
  queue fields, State and Holding say "Not reported by this server" and there is no queue line; Trust and
  Capabilities still show from the `trusted` and `caps_json` fields it does send. A response with no list of workers
  shows an error instead of "Loading workers". Capability text is cut by character, never through the middle of one.

- A .NET guest SDK (`sdks/dotnet`, C#, base class library only, Linux and macOS) and a .NET language fixture. See
  `docs/dotnet-sdk.md`; `docs/support-matrix.md` gives its status.
- `docs/support-matrix.md` lists, per language, whether it passed the acceptance test under Hermit and on what
  configuration. The results apply only to that configuration.
- A Java service fixture (`svc.jar`) with an idempotency race. The Java lost-update fixture takes `--k=N`, the
  iterations per worker (1 to 5,000; the default stays 1,000). `K=<n>` and an `a-prime` JVM flag profile are available
  for the fixture's native checks, and a manual workflow, `java-native-k`, runs the fixture natively at a chosen K and
  profile.
- Web UI: one status badge and one status table render run states, property statuses and replay results; a word the
  table does not know shows as a neutral "Unknown", and run states such as "Queued" and "Failed" are now capitalised.
- Web UI: a Failures page listing stored failures, newest first, and a failure page with a read-only Confirmation ladder
  and a table of its checks. Neither starts a confirmation.
- Web UI: the Runs page can start a sweep as well as a search, with a Trials field for a sweep. The run page has a "What
  this run shows" and "What it does not show" panel, and a "Coverage over trials" chart (thinned to at most 2,000
  points, with "Show as a table").
- Web UI: an Overview page at `/` with the newest runs and failures that need attention and, when the server has no
  stored runs, a first-run guide. A Glossary page at `/glossary` with inline definitions on the failure page.
- Web UI: an app shell with side navigation and a System, Light or Dark theme switch. Polling pauses while the tab is
  hidden and refreshes when it is shown again, and a banner appears when the browser is offline or the server cannot be
  reached; the property, trial and strip loaders use the same loop. Failed requests back off up to 30 seconds.
- Web UI: the trial page has section navigation, taller thread lanes and an output viewer with line numbers and a find
  box. The failure and trial pages link to each other and have Copy link and Copy summary; a summary holds ids, names
  and figures, not program output.
- The service layer checks tree edge and command fields (digests, and a command that must be a non-empty JSON object of
  at most 64 KiB with no NUL and at most 32 levels) and refuses malformed worker input with a typed error naming the
  field. No server route calls these checks yet.
- The GitHub Action (`integrations/github-action`) can be used from another repository, pinned by commit SHA. It
  installs the release binary for the runner (Linux x64, macOS arm64) after checking it against the release's
  `SHA256SUMS`, makes one run and one report (`format`: `sarif`, `junit` or `text`), and takes `seeds` for a sweep
  range. Behaviour on GitHub's own runners has not been tested. `docker-compose.yml` now has the `.env.example` it
  refers to; its placeholders are shorter than the 16-character token minimum, so an unedited copy is refused at
  startup.
- `scripts/hermit-upstream-report.sh` prints a read-only report of what changed in upstream Hermit since the pinned
  commit (whether the replay patch still applies, new upstream commits, open upstream issues), with a `--self-test` that
  needs no network and runs in CI. A weekly workflow, `hermit-upstream.yml`, runs it and keeps the report in the job
  summary and as an artefact. Nothing is changed or opened by either.
- CI runs the PostgreSQL store, service and CLI tests against a PostgreSQL 16 service container, and a missing database
  fails the job instead of skipping the tests.
- Run inputs are recorded: for each run, a SHA-256 digest of each input it executed with (never the values, which can
  include the working directory and environment), whether the reporting worker was trusted, and the attempt of the job
  that ran. A job leased again records its own inputs, which replace the earlier attempt's. The process records them for
  a run of a built-in simulated target (the digest of the executable it runs, the target name and the backend), and a
  remote worker reports them to the new `POST /api/worker/jobs/{job}/inputs`, with its secret, for the job it holds; a
  report must name every input its scheme has and be for the run's own target and backend. Nothing serves a digest, and
  no existing response changes; a run stored before this version, or a Hermit or WASM run, has none and reads as "not
  recorded". Nothing compares runs by these inputs yet. See "Run inputs" in docs/architecture.md.

### Changed

- `hairspring --version` names the build: `hairspring 0.1.0 (f819c1a 2026-10-24)` is the crate version, the short
  commit and that commit's date, so two builds of the same crate version can be told apart (`v0.1-RC1` and later
  builds all printed `hairspring 0.1.0`). The commit comes from git at build time, or from `HAIRSPRING_BUILD_COMMIT`
  and `HAIRSPRING_BUILD_DATE`, which the release workflow sets and checks; without either it prints
  `hairspring 0.1.0 (unknown)`, and the build never fails for want of git. No wall-clock time is used. The line still
  starts `hairspring <version>`, which is what `scripts/install.sh` checks. The Dockerfile accepts the two values as
  build arguments, and the draft release notes give a checksum command that works with only one binary downloaded.
- Schema version 7 adds two indexes, on both stores, and nothing else: `failures_created` (the order of the failures
  list) and `run_properties_violation` (a partial index of the stored violations). Opening a version 6 database
  creates them in the transaction that sets the version; no row is rewritten. On PostgreSQL this blocks writes to
  `failures` and `run_properties` while the indexes build (0.05 to 0.18 s each on a store of 300000 failures; SQLite
  0.09 to 0.25 s), and it must be done by the role that owns the tables; a role that only reads and writes rows can
  still open a version 7 schema. An index of either name built beforehand is kept only if it has the same definition
  (and, on PostgreSQL, is valid): otherwise the open is refused and asks for it to be dropped, which is also what to do
  with the invalid index a failed `CREATE INDEX CONCURRENTLY` leaves. An older release refuses a version 7
  database. There is no offline downgrade from 7 to 6 (reset the stored version by hand); the downgrade to version 2
  drops the indexes. See "Failure list indexes" in
  docs/architecture.md.
- The `property` filter of `GET /api/failures` now looks at the newest 1000 runs only (or at the run named by `run`,
  however old), so its cost no longer grows with the stored history, only with the violations those runs hold (up to
  16384 per run in theory; see docs/architecture.md). A failure of an older run is not listed by it.
  With a `property` filter the answer carries `"scope": {"recent_runs": 1000, "cut_short": ...}`, where `cut_short` says
  that older runs were left out; without one the answer is unchanged. The web UI's hint for the filter says so, and
  the Failures page says when results were limited.
  Measured on a generated store of 100000 runs and 300000 failures (release builds, median of warm requests): the
  failures list without a filter took 100 to 109 ms on SQLite and 15 to 17 ms on PostgreSQL and now takes under 1 ms;
  `property=` took 0.8 to 1.9 s on SQLite for any prefix and 44 ms to 5.4 s on PostgreSQL and now takes 2 to 49 ms and
  10 to 225 ms; `status=confirmed` took 0.36 s and 55 ms and now takes 2 ms and 13 to 14 ms. Every other list,
  filter and cursor answers byte for byte as before on that store.
- The server keeps in memory the figures of a finished run that cost a pass over its stored rows: who reported its
  trials, its property statistics, its sweep counts, its trial count and its coverage series. An entry is served only
  while the run row read for the request is unchanged since the entry was worked out; trial rows cannot be added to a
  finished run, so they cannot change behind it, and a run removed by `hairspring gc` answers 404 as before. Checks of a
  run's failures, worker trust and the claim built from them are still read on every request. At most 32 runs (about 64
  MiB by estimate; a run of 16384 property ids takes about 7 MB with short ids and messages and about 23 MB when they
  are as long as allowed) and 64 coverage series are kept, least recently used first; restarting the server clears the
  cache. Concurrent first requests for one run work its figures out once, and if that fails they all get the same error
  rather than each trying again in turn. The coverage series of a run that is still open is kept once a scan saw no
  trial arrive while it ran; after that, polls with no new trial scan nothing, and a new trial row or a new attempt is
  scanned again. A series that is not kept is handed to the requests that waited for its scan only if the run's attempt
  was the same before and after the scan and the scan saw at least the trial rows counted before it; otherwise each of
  them scans for itself. Responses are unchanged byte for byte. Measured after the first request on a generated run at
  the service's limit of 10000 trials, with 16384 property ids: `GET /api/runs/{id}` took 55 ms on SQLite and 51 ms on
  PostgreSQL and now takes under 3 ms; the property table took 54 to 59 ms and 40 to 45 ms and now takes under 6 ms for
  any page or filter; a property's seed list still scans trials and dropped from 97 ms to 50 ms on SQLite and from 80 ms
  to 49 ms on PostgreSQL; repeated coverage polls of an open run of 10000 trials with no new trial took 55 ms and 53 ms
  and now take under 2 ms. On a generated store whose runs are larger than the service accepts (200000 trials) the run
  detail, the property table and the coverage polls went from between 79 and 276 ms to under 7 ms; with runs at the
  10000-trial cap the gains are smaller, as above. The first request for a finished run works all of its figures out at
  once and costs about what it did (59 ms against 58 ms on SQLite for the 10000-trial run). No schema change.
- `GET /api/failures` with a `status` filter reads the stored checks of the failures it scans in batches (one query per
  batch of up to 500 failures, with the ids as bound parameters) instead of one query per failure, and scans in
  batches of up to 500 failures instead of 100. Results, ordering, cursors and the scan cap of 1000 failures per
  request are unchanged. On a generated store of 300000 failures, `status=confirmed` took 1.75 s on SQLite and 0.39 s
  on PostgreSQL, and now takes 0.38 s and about 0.06 s. A page that a common status fills from the first failures
  reads more than before: `status=candidate` took about 30 ms more on SQLite. No schema change; the `Store` trait
  gains `list_checks_of_failures`.
- `GET /api/runs/{id}/events` reads only the run's own row, on connecting and at each poll, to check that the run
  exists and whether it is over, instead of building the full run detail. Events, their order, the end of the stream,
  role checks and the per-caller cap are unchanged, and so is the 404 for an unknown run. One case differs: when a
  run's full detail cannot be built (for example a stored check that cannot be decoded), connecting used to answer 500 and a poll ended the stream early; it now answers 200 and follows the run. On a
  generated run of 200000 trials the first byte took 0.4 s on SQLite (0.26 s to 0.76 s on PostgreSQL) and now takes under 1 ms (about 57 ms on PostgreSQL, where the
  first read of stored events is the rest), and eight simultaneous connects no longer take memory in proportion to the
  run's size.
- A SQLite store on a database file now reads through four read-only connections besides its one writer, so reads no
  longer wait for one another or for a write. Each read call sees one committed snapshot that includes every write that
  had returned before it began. A read of `/api/runs` while three clients looped the failures `status=confirmed` filter
  took 0.6 to 0.7 ms at the median instead of 264 to 371 ms (two runs of each, on 100,000 runs and 300,000
  failures; docs/architecture.md has the figures). In-memory stores keep a single connection; writes, retention and
  the schema are unchanged. The `hairspring` binary also turns off SQLite's process-wide memory statistics at start-up,
  whose mutex made heavy reads on several connections slower side by side than one after another (it prints one line
  to stderr if that setting could not be made). PostgreSQL is unaffected.

  Reads that overlap without a gap stop SQLite starting its WAL file again, so the store now limits it: when the WAL
  reaches 16 MiB the writer pauses the read connections, waits up to 250 ms for the reads in progress to finish,
  checkpoints with `TRUNCATE` (the file goes to zero bytes) and lends the connections again. A read that arrives
  during a pause waits at most 250 ms plus the time the checkpoint takes to copy the backlog, which was up to a few
  hundred milliseconds in the measurements (longest recorded pause 17.5 to 734 ms across runs, on a busy machine) and
  grows with a larger backlog; writes from the same process can also wait for the `PASSIVE` pass that comes first.
  If the reads in progress do not finish in time the checkpoint is skipped and tried again after 2 s. Any read still
  running 250 ms into each attempt causes a skip, so clients looping the heavy status filter (about 1.7 s) can keep
  the WAL growing, and each skip stalls reads and in-process writes for about 260 ms; during a long `gc --apply` the
  limit does not act until the writer is released, and the checkpoint after it copies the whole backlog while reads
  are paused. `journal_size_limit` is 4 MiB, and closing the store
  checkpoints. With 8 readers looping and an unthrottled writer of 2 KB events for 15 s, the WAL reached 3280 MiB
  without the limit and 16 MiB with it; the writer managed 8553 to 10292 writes/s instead of 10623.
- Server hardening. The server now closes a connection that has not sent a complete request head within 10 seconds
  (this is also the idle time allowed between requests on a kept-alive connection), answers `408` and closes the
  connection when a request body has not arrived within 30 seconds, and allows at most 512 open connections
  (`hairspring serve --max-connections N`); a connection beyond that is answered `503` with `Retry-After: 1` and
  closed (while 128 connections are being refused at once, a further one is closed without a reply). These
  deadlines do not apply while a response is being produced or sent, so event streams and long replays are
  unaffected. A request body is still read only after its token has been checked, so a request with a missing or
  wrong token is answered `401` without its body being read. The server speaks HTTP/1.1 only.
- At most 2 replays run on the server at once, REST `/api/replay` and MCP `replay_bundle` together
  (`hairspring serve --max-replays N`, 1 to 64). A replay over the limit is refused at once: REST answers `429` with
  `Retry-After: 5`, and the MCP tool returns a tool error with the code `replay_busy`.
- One caller (a token, or a client address when the server has no tokens) may hold at most 16 of the 64 event-stream
  slots; past that the stream request is answered `429`.
- The run event stream no longer shows worker ids to `read` tokens: the `worker` key is left out of event payloads
  for that role, as `GET /api/workers` already did.
- API and MCP responses carry `Content-Security-Policy: default-src 'none'; frame-ancestors 'none'` (program output
  downloads keep `sandbox`), and the web UI's policy adds `base-uri 'none'` and `form-action 'self'`.
- A query string that does not parse (for example `?after=abc` on the event stream) is answered with the JSON error
  `{"error": "invalid query string"}` instead of a plain-text message.
- The per-client rate limit now also applies to valid tokens from an address that has used up its budget. Once
  requests without a valid token (no token, or a wrong one) from a client address (an IPv4 address or an IPv6 /64)
  go past `--rate-limit` in a minute, a request with a valid token from that address is answered `429` too. The
  window is fixed and restarts on the next request, so valid tokens from that address are refused while such traffic
  continues, and for up to a minute after it stops. This is the trade-off of limiting guessing per address, and it
  applies to every caller behind a shared address, such as a proxy; operators who need otherwise should put a
  limiter in front of the server. A valid
  token from any other address works as before, and its requests, including its `/api/health` requests, do not count
  against the address's allowance. `/api/health` without a token is still never limited; with a valid token from such
  an address it still answers 200, without the organisation name.

- Web UI wording and layout fixes. Pages no longer grow wider than the window when a table or a line of preformatted text
  is wide: the targets and workers tables and the bundle text scroll inside their own box, and a box that scrolls can be
  reached from the keyboard. While the connection banner is showing, a section whose request got no answer says
  "Could not load X until the connection returns" instead of repeating the browser's text; an error the server sent (a
  500, for example) is still shown as it came. The copy buttons on a page share one status message, and Copy bundle on
  the failure page now says when the copy did not work. A run whose coverage counts all stayed at zero shows one
  sentence ("Every count stayed at zero over N trials ... This records that none were counted, not that none exist")
  instead of three flat charts.
- The `not rated trials:` line in the text report of a search run or a sweep now says how many inconclusive trials
  showed a failure, counted once per trial. Those failures stay out of the hits and the rate. The count is stored
  with the run's property summary. A run with no stored property summary has an unknown count, and the line says
  nothing about it; summaries written before the count existed read it as 0. The count is a lower bound: it covers
  only timed-out trials whose events were read, and leaves out failures the run did not attribute to a stored per-id
  field, including ids dropped by the id cap. In a sweep the "N inconclusive" figure also includes unusable trials.

- A foreground command (`hairspring test`) now leases only the job of the run it started. It no longer runs, or marks
  as running, an older queued job of another run, such as one left behind by an earlier command that was killed with
  `kill -9`. Such jobs are left to workers (`hairspring worker`).
  The same applies to the MCP `start_run` tool when the server runs runs inline (`hairspring mcp`, which runs runs in
  its own process): it leases only the job of the run it starts, so it no longer runs other runs' queued jobs.
- `hairspring confirm <run-id> --json` now prints a JSON array with one entry per failure of the run. It used to print
  a single object. `hairspring confirm <failure-id> --json` and `hairspring confirm <bundle> --json` still print one
  object. Scripts that read the output for a run id need to read the first entry of the array, or loop over it.
- Web UI accessibility fixes found by an axe-core audit of every page in light and dark at 1280 and 390 pixels wide. The
  "What this run shows" and "What it does not show" headings on the run page are now level 2 (they skipped from level 1
  to level 3). A page, run, trial or failure that does not exist now has a level 1 heading ("No such page", "No such
  run", "No stored trial" for a seed with no stored trial, and so on) above the same message. On the seed explorer the
  table's scrolling box is named "Table of judged trials", so it no longer shares a name with the "Judged trials"
  section that holds the strip. The scrolling boxes for a raw event, the failure bundle and the output tail have the
  `group` role, so their names are announced. No result wording changed. A test over the main pages in the web UI's test
  suite runs axe-core (a new dev dependency of `web/`) on the markup rules; colour contrast and target size are not
  checked there.

- Schema version 6: a new run stores its mode, so sweeps are listed as sweeps by `GET /api/runs` and `GET
  /api/runs/{id}`. Opening a version 5 database sets the stored mode of past runs whose configuration says sweep to
  `sweep` (data only, no table or column changes). Older releases refuse a version 6 database, so back it up first; the
  previous release recorded sweeps as `search`. See "Stored run mode" in `docs/architecture.md`.
- Web UI: plainer result wording ("No failure seen", "Stopped early", "Failed again on replay"; a run that ran no trials
  never reads as a pass), colour tokens with an indigo accent and a contrast test, a wider figures column and a Runs
  table that fits a phone, and page titles, a skip link and absolute times with the relative time beneath.
- Java is marked supported on a Java-specific configuration in `docs/support-matrix.md`, with the configuration it
  passed on and the caveat that a replay matched only from the same paths as the recording.
- A sweep keeps a failure row for each property's first failing seed, not only for the lowest failing seed, and handles
  Ctrl-C.
- Every SQLite write transaction in the store starts with `BEGIN IMMEDIATE`, so a wait for another writer happens at the
  start of the transaction, under the 5 second busy timeout, instead of failing at once with `SQLITE_BUSY`.
- wasmtime is updated to 49.0.5, which fixes RUSTSEC-2026-0422, RUSTSEC-2026-0423 and RUSTSEC-2026-0424. The `wasm`
  backend uses only the core-module API, so the advisories were not reachable from it.
- The .NET SDK used for the fixture build record is pinned: `scripts/record-global.json` holds the exact version, and
  `global.json` at the repository root sets a floor of 10.0.100, so a newer SDK on a runner image is no longer used by
  the record.
- Schema version 8 upgrade (it adds the `run_inputs` table and the `runs_target_created` index, on both stores).
  Opening a version 7 database creates both in the transaction that sets the version; no row is rewritten. On SQLite
  every write to the database waits during the upgrade, up to the busy timeout, and then fails. On PostgreSQL
  `CREATE INDEX` takes a `SHARE` lock on `runs` until the migration commits, so every insert or update of a run waits
  (building the index beforehand with `CREATE INDEX CONCURRENTLY runs_target_created ON runs(target, created_at, seq)`
  avoids the long wait, but the `REFERENCES runs` in `CREATE TABLE run_inputs` still takes a brief lock on `runs`), and
  the migration must be run by the role that owns the tables. A role that only reads and writes rows needs
  `SELECT, INSERT, DELETE` on `run_inputs`, granted by the owner, before it can open a schema 8 database; without
  them the open is refused, before anything is changed, with the `GRANT` to run. A table or index of either name built
  beforehand is kept only if it has the same definition: otherwise the open is refused, everything is rolled back and the
  database stays at version 7. An older release refuses a version 8 database. There is no offline downgrade from 8 to
  7 (reset the stored version by hand); the downgrade to version 2 drops the table and the index. See "Run inputs" in
  docs/architecture.md.

### Fixed

- A process target whose program (`command[0]`) cannot be started is now a configuration error with a message naming
  the target and the program, `target NAME: program PATH not found or not executable` (exit 2), found before any trial
  runs. With the pinned Hermit a missing program was already an error, worded as a Hermit failure. Before any trial
  runs, the program is looked up on the host the way Hermit starts it by default: a name with
  a `/` relative to the target's `cwd`, a bare name on the guest's `PATH` (the target's own `PATH` if it sets one).
  When `hermit_args` contain `--mount`, `--bind`, `--tmp`, `--image`, `--env` (`-e`), `--base-env`, `--workdir`,
  `--config` or `--from`, the guest may see other files or another `PATH`, so a program missing on the host is only a
  warning and Hermit decides. After a trial, Hermit's own refusal to start the program (exit 127 with its "does not
  exist or is not accessible" or "Could not resolve program" message about the target's own program) is reported as the
  same configuration error, with Hermit's line added; a program that exits 127 itself is still judged by its exit
  status. The checks run where the backend runs, so a remote
  worker checks its own machine.
- `hairspring doctor --process-backend` no longer blames `perf_event_paranoid` when the kernel refuses a hardware
  counter on a machine with no hardware PMU registered (no `cpu` or `cpu_core` under
  `/sys/bus/event_source/devices`). It now says that the machine cannot provide the counters Hermit needs and that
  lowering the setting will not help. When that directory cannot be read at all (a chroot or sandbox without `/sys`),
  it says the cause cannot be determined. The advice about the setting stays for machines that have a PMU. Exit codes
  are unchanged.
- `hairspring worker --token-file` refuses a file holding more than one token or a `token:role` line, saying that the
  worker token file must contain one bare token; before, every request failed with an HTTP header error. The worker
  prints `serving` only after the server has accepted its registration.
- `hairspring doctor` no longer prints `x 0 steps` for wasm and process targets, which have no step count:
  `deterministic over 8 seeds`.
- `scripts/install.sh`: the help and the tag error now give `v0.1-RC1` as the example tag (a release that exists).
  `--dry-run --version TAG` checks that the release's `SHA256SUMS` exists (a HEAD request; status code only) and exits
  1 with `release TAG not found` when it does not; when there is no answer it warns that it could not check and still
  exits 0. A source build (and its dry run) checks for cargo and a C compiler and linker (`cc`) before building, and
  says what to install (`sudo apt-get install -y build-essential` on Debian and Ubuntu, `xcode-select --install` on
  macOS); `--with-ui` also checks for `node` and `npm`. A failing `cargo build` now exits 1 with `the build failed`
  rather than cargo's own status, so the installer keeps to its documented exit codes 0, 1 and 2.
- The `hairspring init` template's process example now shows `wall_secs = 600` in its budget, with a note that the
  default of 60 seconds allows few Hermit trials.
- Text a worker sends is now cleaned or refused when it arrives. A failure reason (`/api/worker/jobs/{job}/fail`) and
  a progress message are cut to one line with no control or bidirectional characters, as a result's error already was,
  so the run's `error` and the progress events carry clean text. A worker name with a control or invisible formatting
  character is a 400 that does not repeat the name. The line and paragraph separators (U+2028, U+2029) are now treated
  like other line breaks everywhere those characters are removed or refused, including the organisation name (the
  server and the web UI use the same list).
- Error messages from the REST API and the MCP tools that repeat part of a request (an unknown target, a bundle's
  seed or path, a run mode, a field of a request body that could not be read) are now one line with no control or
  bidirectional characters and at most 500 characters. A message that was cut ends in `...`. Messages for ordinary
  input read as before. The environment-mismatch message (409, `environment_mismatch`) follows the same rule and now
  also ends in `...` when it was cut, as does a property id longer than 500 characters in a `GET /api/search` answer.

- The Java SDK reopens a regular-file stderr only when `/proc/self/fdinfo/2` says it was opened for writing; with no
  fdinfo (macOS) or a read-only descriptor the file is never written.
- A trial that runs past its time limit no longer leaves temporary files in the host temp directory when `--base-env` is
  `minimal` or `empty`: each Hermit trial gets a private directory that the engine removes itself. With the default base
  environment, Hermit's private guest `/tmp` and `/etc/group` copy can still be left behind.
- A strict verify accepts a guest that exits 0 (it passed `--verify-allow=failure`, which refused one) and reports why a
  verify did not run; it also requires that the verify run failed the way the recording did. Its Fail wording in the
  checks table and the line for several failed properties were corrected, and the staging file
  `.hermit-verify-summary-*` is removed from the working directory after a verify is killed, except one Hermit put in
  `ignored/` of an enclosing git work tree.
- The service fixture's build record is shown in the CI step summary even when the record script fails.
- C SDK: the events file (`HAIRSPRING_EVENTS_FILE`) is opened non-blocking and must be a regular file; a FIFO or a
  device is refused, the event is counted in `end.dropped` and the report falls back to stderr. Before, a FIFO with no
  reader hung.
- C SDK: with g++ in C++ on ELF x86-64 and aarch64, call sites inside C++ templates are catalogued; with g++ 13.3 they
  were missing from the `catalog` and `assert` lines, and a file with both an inline-function site and an
  ordinary-function site was rejected.
- Trial-directory clean-up uses `O_DIRECTORY` and `O_NOFOLLOW` values chosen for each listed Linux architecture (x86,
  x86-64, riscv, loongarch, arm, aarch64, powerpc), stops the build on any other Linux architecture instead of using
  numbers that mean other flags, and walks directories through `/proc/self/fd`.
- The web UI rounds rates as the CLI report does (upper bounds up, lower bounds down, `<0.01%` below 0.01%), so 0 hits
  in 300 rated trials reads 1.00% in both. Rate text prints counts without thousands separators, as the server's does.
- The service-layer check refuses a `command_json` in which any object repeats a key, with an error distinct from
  malformed JSON. No server route calls it yet.

### Documentation

- `CONTRIBUTING.md` and `docs/quickstart.md` now give the same Rust minimum for building from source (1.96 or newer,
  what the wasmtime 49 crates declare), and the quickstart no longer cites a Wasmtime patch version the lockfile can
  outdate.
- `docs/supply-chain.md` and SECURITY.md note a known advisory (RUSTSEC-2026-0344, `ruzstd`) in the pinned Hermit
  build, when it can be reached, and that the fix will ship with the next pinned Hermit update.
- The Developer Certificate of Origin (`DCO`) and a sign-off statement in `CONTRIBUTING.md`: contributions are accepted
  under Apache-2.0 with a `Signed-off-by` line on every commit. There is no automated check yet.
- README and `docs/quickstart.md`: a web UI tour with screenshots (`docs/images/ui/`) and
  `scripts/capture-ui-screenshots.mjs`, which regenerates them in a scratch directory.
- `docs/quickstart.md` runs the install scripts with `bash` (they are not executable files), uses the `wrk_` and `run_`
  id prefixes the server issues, and the README names all 13 MCP tools.
- `docs/architecture.md` documents the per-token worker registration limit (`--register-limit`, 100 an hour by default,
  `0` disables). SECURITY.md says why anonymous IPv6 limiting stays at a /64.
- New guides: `docs/ci.md` (Hairspring in CI: a workflow with the GitHub Action, the same job without it, a regression
  sweep and its exit codes, process targets on a self-hosted Linux x86-64 runner, other CI systems, replaying a CI
  failure) and `docs/api.md` (an HTTP API reference with every route, the role it needs, paging and filters, the event
  stream and the error and limit codes). The REST sections that were in `docs/quickstart.md` moved to `docs/api.md`,
  and the quickstart now shows how to check a single downloaded binary against `SHA256SUMS`.
- `docs/deploy.md` (operating a server: tokens, remote workers, PostgreSQL, systemd units, logs, backups, retention,
  reverse proxy, security checklist) and `docs/upgrading.md` (telling builds apart, the schema-version error, upgrading
  safely, uninstalling). The bug report template asks for the `hairspring --version` line and the output of `hairspring
  doctor --process-backend`, and the issue chooser links to the wiki.
- Four guides under `docs/guides/` (is my machine suitable for the `process` backend, building a Linux executable to
  test, testing a service with a driver command, testing logic with the `wasm` backend), and corrected install snippets
  for the Go, Rust, .NET and Python SDKs.
- The README links to the CI guide, the HTTP API reference, the operating and upgrading pages and a getting-help
  section.
