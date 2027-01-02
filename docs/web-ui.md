# The web UI

For anyone who uses the browser interface. This page describes the web UI that `hairspring serve` shows: a tour, then
reference sections for each page, and how to start a run from the browser. Installing Hairspring, running a first target,
reading the output, confirming, replaying and removing old runs are in the [quick start](quickstart.md). The HTTP API the
UI calls is in [api.md](api.md), and CI use is in [ci.md](ci.md).

## Tour of the web UI

A walk through the web UI, from finding a failure to deciding what to trust. Every picture comes from a scratch server
that held a few runs of the built-in simulation targets (`pubsub-buggy`, `pubsub-atomic` and `lock-lease`). Simulation
targets declare no named properties and cannot be confirmed, so the pages show those states as they are. A populated
property table, the coverage charts and a failure with recorded checks need the `process` backend with Hermit on Linux
x86-64; those were not captured here, and the text below says what they would add.

Start the server and open it:

```bash
hairspring test pubsub-buggy --seed 5     # something to look at
hairspring serve                          # then open http://127.0.0.1:7878
```

With no tokens the server listens on loopback only and the UI opens at once. With tokens (`--tokens-file` or
`HAIRSPRING_TOKENS`) the UI asks for one before it shows anything else, says so when the server does not accept it, and uses the token's role: a `read` token
can look at everything, and starting a run needs the `run` role.

### Signing in and out

You paste the token once. The browser then stays signed in, in new tabs too, until you sign out or the time is over: 12 hours after signing in, or 4
hours without use, unless whoever runs the server set [other times](deploy.md#sign-ins-to-the-web-ui). A page that is open and visible and keeps itself up to date counts as use.

- The left column says who is signed in (the token's label, if it has one), with which role, and until when. On a narrow window it is under **Menu**.
- **Sign out** ends the sign-in of this browser, in all its tabs. **Other browsers**, then **Sign out everywhere**, ends every browser that signed in with the same
  token to the same server. Neither cancels the token: whoever has it can sign in again. To cancel it, whoever runs the server removes it there.
- **Only this tab (for a shared computer)** on the sign-in page keeps the token in the page and nowhere else. Closing or reloading the tab forgets it. On a
  shared computer without that choice, sign out before you leave: closing the window is not enough, since a browser may restore it.
- Where the server keeps sign-ins (see below), the token itself is not stored in the browser. What is kept is a cookie that scripts cannot read, and in the browser's local storage a second value without which the cookie is worth nothing.
- Starting the server again signs everybody out.

Some servers keep no sign-ins: they are switched off, several servers answer at one address, or a proxy or the browser is in the way. The token is then kept for that browser tab,
across a reload, and the left column says "In this tab only". A tab that was open before the server was updated works like this too, until it is closed.
The same happens for the next 12 hours when a sign-in was lost within ten minutes of being made, or two were lost within 12 hours before their time. Several servers at one address
show themselves in this way, but so can a restart of the server, or **Sign out everywhere** chosen in another browser.

With no tokens configured there is nobody to sign in, and nothing of this is shown.

### 1. Start from Overview

![The Overview page in the light theme: failed runs and the newest failures under "Needs attention", then recent runs with status badges and a count of workers, beside the left column with Start a run.](images/ui/overview-light.png)

*Overview (light theme). The organisation name beside "Hairspring" was set with `--organisation`. Simulation data.*

**Needs attention** lists runs that failed or errored among the newest 20, each with its trace (see "The trace" below) or, for a run whose trials were not stored, a line that says so, and
the newest stored failures. Its first sentence says how many of these runs are from the last 24 hours. It never says that anything is fine: when both lists are empty it says which runs it looked at.
**Other recent runs** lists the newest runs that are not already above.

![The same Overview page in the dark theme.](images/ui/overview-dark.png)

*The same page in the dark theme.*

**Finding your way.** The column at the left is the same on every page: **Start a run**; then what runs have left (Overview, Runs,
Failures, Compare), what can be run and where (Targets, Workers), the Glossary and **Help**, which opens the public wiki in a new tab. On a narrow window it is behind the
**Menu** button. A page below one of these starts with a trail, such as Runs / pubsub-buggy / Trial 0, and each part of it is a
link. Each page has one filled button at most besides Start a run: the usual next step. Command and K, or Control and K, moves
to the search box.

![The left column in the dark theme: Start a run, the links in three groups, and the System, Light and Dark buttons at its foot with Dark pressed.](images/ui/theme-switch-dark.png)

*The Colour theme switch (System, Light, Dark) is at the foot of the column. The choice is saved in your browser only.*

### 2. Start a run, or a sweep

![The Start a run page: a form with a Target menu set to pubsub-atomic, Run type set to "Measure how often (sweep)", a Trials box holding 5, and the budget the server will enforce.](images/ui/start-run-light.png)

*The Start a run page, filled in for a sweep. Simulation data.*

**Start a run** opens this page from anywhere. A target on the Targets page and a run's own page link to it with the target
chosen. "Find a failure" is a search that ends at its first failure, so it has no rate. "Measure how often" is a sweep that
runs the whole budget and stores every trial. Under the menu stands what sort of thing the target is, and its description. The form shows the budget the server will enforce before you press the button,
and the run's page opens once the server accepts it.

![The Start a run page with a read token: the Start run button is greyed out and a line beside it says the read role cannot start runs or sweeps.](images/ui/start-run-read-only-light.png)

*With a `read` token, Start run is disabled and says why.*

![The Runs page with the state filter set to Failed, listing three failed runs.](images/ui/runs-filtered-light.png)

*Filters are kept in the address (here `/runs?state=failed`), so a filtered list can be bookmarked. Runs: state, run
type and target. Failures: run id, property id prefix and state.*

The list refreshes by itself every few seconds, and **Load more** adds older rows (Load more and the 100,000-row limit were checked in the web tests, not captured here).

![The Runs page: the newest run is a lock-lease sweep of 30 trials that failed, above a finished pubsub-atomic sweep of 10 trials and, below it, two failed searches and a failed sweep of pubsub-buggy.](images/ui/runs-list-light.png)

*The list after a sweep was started from the browser. Each row leads with the target, with the run's id under it. Simulation data.*

### 3. Read a run

![A run page for pubsub-buggy: Failed, the sentence "A failure: seed 1 failed. All 20 trials failed.", under it what this does not show, the button Open the failure, a trace of 20 marks that all failed, five tabs, and under Properties a line that says that no trial reported a property.](images/ui/run-properties-light.png)

*A run page, Properties tab. Simulation data: no trial reports a property, so there is no table, and the run opens on its Failures tab.*

**The trace** under the title has one mark for each judged trial, in the order they were judged. A trial that did not fail is a
short grey mark on the line. A failure is a tall red one, with a round head where there is room. A trial with no clear result
stands in between. Press a mark to open its trial; the arrow keys, N and P move along the marks. The counts are in words under it. A run
with no stored trials has no trace. When there is no room for a mark for each trial, a mark stands for a group: a thin upright says that
at least one trial of the group failed, and the wide part is as high as the share that failed.
When the page does not have every trial, a line beside the counts says so: the others are still loading, could not be loaded, or are past the
first 250,000.

**What was asked for**, under the facts, opens the request as the server stored it: the kind of run, its seeds, the most trials it could run, its time limit and,
for a simulation, its step budget (for a WebAssembly target, the instructions one trial may run). **Run again with these settings** opens the
[start form](#start-a-run-or-a-sweep-from-the-web-ui) filled in from it. A run stored without its settings says so, and then the link only chooses its target.

One button leads to what failed: **Open the failure** when the run has one stored failure, **Open the failure of seed N** or **Open a failure** when it has
more, and **Open the first failing trial** when it has none stored. It is shown only when a trial failed. While the run is going, **Progress** says how many trials are done and how many it has at most.

The panel states only what the server reports for the run. In the open it has the answer, a failure with its seed first when there is one, then the counts, and the trials
without a clear result when there were any; and after "What this does not show" the most important limit. The line under them opens the rest, for example the rate of a finished sweep and the other limits. The **Properties** tab holds the property table and **Coverage over trials**,
three small charts of what was reached and seen. For a simulation target there is nothing to count, and the page says so
in one sentence. The tab is kept in the address (`?tab=failures`), so a tab can be linked.

![The same run page on the Failures tab: "1 way of failing in 20 failed trials", one entry with its seeds, an example and a button to its first trial, and below it the heading Stored failures with one failure.](images/ui/run-failures-tab-light.png)

*The Failures tab: the ways in which trials failed (experimental, see [below](#ways-of-failing-points-faults-and-services)), then the run's stored failures. Open a stored failure to see its steps. Simulation data.*

![The run page in the dark theme at 390 pixels wide: the facts, the answer with what it does not show, the button Open the failure, the trace and the tab row, under a top bar with the search box and the Menu button.](images/ui/run-phone-dark.png)

*A phone-width window (390 pixels, dark theme): the left column is behind Menu and the tab row scrolls sideways. The light theme is [run-phone-light.png](images/ui/run-phone-light.png).*

### 4. Look at the failure

![The Failures page filtered to the Candidate state, listing three failures with their target, state, message, run, original and shortest step counts.](images/ui/failures-list-light.png)

*The stored failures, newest first, filtered to Candidate. Simulation data. The page now has two lists; this is **Stored failures**.*

The Failures page opens with **Problems** (experimental): each thing that failed, once for each target, over all its runs. Press **Its runs** in a row for examples.
Open a failure from there, from **Stored failures**, from a run's Failures tab, or from the search box. A failure and the trial that
ran it have one page with two addresses, `/failures/<failure id>` and `/runs/<run id>/trials/<number>`; they differ only in the way back. The page reads in this order:

- **The answer**: the target, the seed and "failed"; what the program said; and one sentence with the most important limit, which the server's stored checks decide. Further limits, when there are any,
  are behind **More about what this page shows and does not show**. What makes the trial itself less sure, such as an unverified worker, is always in the open.
- **One button**, for what to do first: **Run again without the faults** (experimental) when the trial had faults, otherwise **Replay**.
- **What was recorded**: the property that failed, what happened in the trial, its output, the stored checks, and behind a line the threads, processes and schedule. The output opens at its end, or at the line that
  the message quotes. A simulation or a WebAssembly module has its steps in place of the time line: press a step to see the state
  recorded with it, or **Show every state**.
- **Beside it**, or below it in a narrow window: **Run it again**, **Confirmation**, and **Keep and share** with the bundle.

When the trial of a failure is not stored, or an older server does not say which it was, the page says so and shows what it has. A trial that did not fail has the same page, without a confirmation. A trial that counts in no rate says so beside its seed.

**Replay** runs the stored bundle once more on the server and says whether this bundle
fails again. The page says while a replay is going on, and starts no second one. For a `process` target run with Hermit, the server refuses a replay when the files of the system's
dynamic loader have changed since the failure was recorded, for example after a package upgrade; other changes only give a warning. The experimental `dhyve` backend also refuses when the build of
Hairspring or the host's own VM software has changed. The page then says that nothing was run, gives the server's reason, and offers **Replay all the same**. The result then says so too: if the
failure does not come back, that shows nothing about a fix. **Copy link**, **Copy summary** and **Copy bundle** put text on your clipboard (the page says "Copied", or
asks you to copy by hand if the browser refuses), and **Download bundle** saves the file for `hairspring replay` on
another machine.

![The failure page after pressing Replay: a badge reads "Failed again on replay" with a line saying one replay is not a confirmation.](images/ui/failure-replay-light.png)

*After Replay. "Failed again on replay" is one replay on this server. It is not a confirmation and does not say how
often the failure happens or that it is fixed.*

### 5. What the confirmation ladder means

![The failure page for pubsub-buggy: "seed 5 failed", the message, its most important limit and Replay, then the 8 steps, and beside them a Confirmation section that says the sim backend has no confirmation checks.](images/ui/failure-confirmation-light.png)

*A simulation failure. The backend has no confirmation checks, so the page says that and draws no ladder. Simulation data.*

Where the target's backend can confirm a failure, or checks are stored for it, the section shows a ladder. The server works it out from those checks: **Candidate** (no check has repeated it),
**Rerun repeated** (same-seed reruns repeat it, no replay yet), **Confirmed** (the reruns and the replay of its bundle
repeat it) and **Verified** (confirmed, and Hermit's strict verify agrees). No step says the failure is fixed. Two states are ends of the
ladder, not rungs: "Control failed" (the reruns repeat the failure, but the fixed build still fails at this seed) and
"Not reproducible" (a rerun or the replay did not repeat it on the environment it was recorded in). By default the page cannot start a confirmation: run `hairspring confirm <failure id>` for that. (A server started with
`--max-confirmations N` adds a Run confirmation control for callers with the `run` role; it runs on the server, for up to
120 seconds, and its checks are trusted; when checks of the latest confirmation were inconclusive and the others show nothing new, the state stays as it was and a line under the ladder says so. See [api.md](api.md#post-apifailuresidconfirm) and [SECURITY.md](../SECURITY.md#known-limitations-read-these).)
A confirmation needs the `process` backend with Hermit, which runs on Linux x86-64, or the experimental
[dhyve backend](experimental-dhyve-backend.md), which is off by default and not covered by the support matrix. A simulation failure
cannot be confirmed and its page says so. The checks table appears once a failure has checks, and says of each what happened: "Failed again" or "Did not fail in the same way" for a rerun and a replay. The second can also be a run that failed with other output or another property. It was
not captured here because that needs Hermit.

![The failure page with the word Confirmation pressed: a box defines it as recorded checks that a failure repeats, with a Glossary link.](images/ui/failure-term-popover-light.png)

*A word with a dotted underline opens its definition when pressed or activated from the keyboard.*

### 6. The seed explorer and the trial page

![The seed explorer for a sweep of pubsub-buggy: a strip of 20 judged trials all marked failed, a count by class and a table filter.](images/ui/seeds-explorer-light.png)

*The seed explorer, the run's "Seeds and trials" tab: one mark per judged trial, with filters for verdict,
property and schedule fingerprint. In this simulation sweep all 20 trials failed.*

![A trial page: "pubsub-buggy: seed 1 failed", the message with its most important limit, Replay, the trace of the run with this trial marked, and the steps of its stored failure beside Confirmation and Keep and share.](images/ui/trial-light.png)

*A trial page. The trace marks the place of this trial, and links lead to the previous and the next failing one. A simulation
trial has no properties, threads or processes on record.*

### 7. Targets, workers, search and the glossary

![The Targets page listing lock-lease, pubsub-atomic and pubsub-buggy with their kind, backend, what the backend can do, the limits of one run and description.](images/ui/targets-light.png)

*Targets, as the server lists them: name, kind, backend, what the backend can do, the limits of one run and description. A simulation also has a limit of steps, and a WebAssembly module one of instructions in each trial. A name leads to the target's own page, and the link under it starts a run.*

![The Workers page with a read token: a queue line, then a table with embedded-0 (Idle, Trusted) and remote-1 (Idle, Untrusted), their capabilities, what they hold and when they were last seen.](images/ui/workers-light.png)

*Workers. State is Busy (a job lease that has not ended), Idle or Not seen recently. Trust is set by an administrator.
Capabilities are the worker's own statement and are not checked. A `read` token sees no Id column, because a worker id
is a credential for the worker endpoints.*

![The search box with "run_" typed in and a list of matching runs under it.](images/ui/search-results-light.png)

*The search box finds ids and names from the start of the text (at least 2 characters). Down, Up and Enter move through
and open a match; Escape closes the list.*

![The Glossary page with the first entries, from Backend on.](images/ui/glossary-light.png)

*The Glossary page at `/glossary`.*

![The Compare page with one run chosen: a box for each run id and the other runs of pubsub-buggy to choose from.](images/ui/compare-choose-light.png)

*Compare lists the newest runs to choose the first one from, then the other runs of its target.*

### Regenerating the pictures

`scripts/capture-ui-screenshots.mjs` rebuilds every picture here in a scratch directory. It creates its own tokens, runs
a few simulation searches and sweeps, starts `hairspring serve` and a worker on a loopback port, drives Chromium through
Playwright, and stops the two processes it started. It writes nothing to tracked files. The usage is in the header of
the script; in short:

```bash
(cd web && npm ci && npm run build) && cargo build -p hairspring-cli
mkdir -p /tmp/hs-shots/pw && (cd /tmp/hs-shots/pw && npm init -y && npm i playwright)
node scripts/capture-ui-screenshots.mjs --port 7931 --scratch /tmp/hs-shots --out /tmp/hs-shots/shots
```

Look at each picture for paths, names and tokens before you commit it, and shrink the files (`pngquant` or `oxipng`)
if they are large.

## The Overview page

With `hairspring serve` running, the web UI opens on the Overview page (the address `/`). The list of runs is the Runs page at
`/runs`, and the form that starts one is at `/start` (`/start?target=<name>` opens it with that target chosen). Overview shows only what the server sends:

- **Needs attention**: runs whose state is `failed` or `error` among the newest 20 runs, and the newest stored failures.
  When neither list has an entry it says which runs it looked at; it does not say that anything is fine.
- **Other recent runs**: the newest five of the other runs, each with its status badge. When nothing failed they are called
  **Recent runs**.
- **Workers**: how many workers the server lists and when one was last heard from. It does not say what they are doing;
  the Workers page (see "The Workers page" below) does.
- **No runs yet**: when the server has no stored runs, the page says what a run is, with a button that
  starts one, and behind **Or work from the command line** the same steps as commands
  (`hairspring targets`, `hairspring init`, `hairspring test <target> --seed 1`, `hairspring replay`). A list or a count
  that could not be loaded is reported by name and is never shown as empty.

The page loads again by itself every few seconds. This holds for every page that follows a live run, including the
property table, the seed explorer's trial table and its strip: no request is made while the browser tab is hidden, the
page refreshes as soon as the tab is shown again, and when requests keep failing a banner says the server cannot be
reached.

## Filtering and paging the Runs and Failures pages

The Failures page has two lists, **Problems** (`/failures`) and **Stored failures** (`/failures?view=records`). A link with a filter for run, property or state opens the second. This section is about that one and the Runs page;
for the first see [Problems](#problems-on-the-failures-page).

The Runs page and the stored failures show the newest 50 rows and load the newest page again every few seconds (two for
runs, five for failures), so a run's state stays current. When older rows exist, **Load more** adds the next page below;
it makes one request at a time, and if it fails the rows already shown stay, with the reason, and pressing it again tries
again. When the last page arrives the button is replaced by a note saying all rows are shown, and a list can be read
down to position 100000, after which the note says to narrow the list with a filter. Both pages read `GET /api/runs` and `GET /api/failures`, which page with `cursor` (see "Paging and filters on
the runs and failures lists" in [architecture.md](architecture.md)).

Each page has a filter bar. The state and run type (Runs) and the state (Failures) apply when you choose them; the
target, the run id and the property id prefix apply when you press Enter or leave the box, and a value the server would
refuse is explained next to the box and not sent. **Clear filters** appears while any filter is set. The filters are in
the address (for example `/runs?state=failed&mode=sweep`), so a filtered list can be bookmarked or shared; anything in
the address that is not a valid filter is ignored.

A target name is at most 64 bytes, as the server counts them, so a name with characters outside ASCII may be shorter
in characters. While a state is chosen, a row that stops matching (for example a run that finishes under the Running
state) is dropped at the next refresh, and rows read with **Load more** are shown as they were when they were read.

- **Runs**: state (a run the server stores as `passed` is listed as Finished, as in the table), run type (search or
  sweep, as stored) and an exact target name.
- **Failures**: a run id, a property id prefix (failures of the 1000 newest runs in which a property whose id starts
  with it is stored as failed; to look at an older run, give its run id as well) and a state (Candidate, Rerun repeated, Confirmed, Verified, Not reproducible or Control failed). The state
  is worked out from each failure's stored checks, so the server reads a bounded number of failures per request: a
  page can hold fewer failures than usual, or none, with **Load more** still offered to read further back. When a state
  is chosen the table has a State column.
- There is no "mine" filter: a run does not record who started it.
While that banner is showing, a section whose request got no answer says "Could not load X until the connection
returns" and leaves the announcing to the banner. A section whose request was answered with an error by the server (a
500, say) still shows that error, because the connection is not what failed for it.

The copy buttons on a page (Copy link, Copy summary and, on the failure page, Copy bundle) share one status message: it
says **Copied**, or says the copy did not work and to select the text and copy it yourself. Text too wide for the
window scrolls inside its own box; click or tab into the box to scroll it from the keyboard. A summary holds what failed, the seed, the target,
the ids, where the failure stands and the link, and for a trial the id of the first property that failed. What failed is the failure's message. It comes from the program under test and can quote a line that the program printed, so read it before
you paste it. The message and the property id are cut, kept on one line, and written as Markdown code, so that they can notify nobody and load nothing where Markdown is read. A summary holds nothing else of the output, no steps and no bundle.

A Glossary page at `/glossary` defines the words the pages use (seed, trial, sweep, bundle and so on). A word with
a dotted underline, such as Confirmation on the failure page or Seed on a run's page, opens its definition when pressed or activated from the
keyboard, with a link to the glossary entry. Most definitions are shortened from the wiki Glossary, which the page links to.

## Problems on the Failures page

Experimental, not covered by the support matrix, no results published. The Failures page opens with one row for each thing that failed in the runs of a target: a property, a message without its numbers, or only an exit status. A row says in how many
trials and runs it was seen, how many of those runs are branches (started from a point of another run's trial), the first and the last run with it, and the best state that a stored failure of it reached.
**Its runs** opens the runs under the row, each with its first trial and its stored failures. The one filter is an exact target name, which is in the address (`/failures?target=NAME`).

A row is not proof of one bug, and a trial in which several things failed counts in the row of each, and so does its stored failure. The page says when runs have not been looked at yet, when something of a run is missing, and when the database cannot keep what the list is
made from. What each number means is in [experimental-bugs.md](experimental-bugs.md#problems-each-thing-that-failed-over-all-runs).

In **Stored failures**, a failure whose run started from a point of a trial says so under its run, with a link to that trial.

## Tabs on the run page

A run page shows the run's title and state, its facts, its trace, what to do next (with Cancel while it is running) and the
"what this run shows" panel at the top, and below them five tabs: **Properties** (the property table and the coverage chart),
**Seeds and trials** (the seed explorer, and what the seeds start from),
**Output** (a [search of what the trials wrote](#searching-a-runs-output)),
**Failures** (this run's failure records, with the count on the tab) and **Activity** (the run's events as they
arrive). The chosen tab is kept in the address as `?tab=output`, `?tab=failures` or `?tab=activity`; the Properties tab
is the plain address `/runs/<run id>`, which also opens on it. A failed run of which no trial reported a property opens on **Failures** instead, which
is then the first tab, and Properties is `?tab=properties`. An address with an unknown tab name opens the first tab. Filters are shown only when there is
something to filter. The seed explorer also has two boxes, which a run without such trials answers with an empty table: **Degraded** lists only trials whose property report is
missing, in part or whole, or does not fit, and **Perturbing** only those whose eval lines change the schedule. A box that is off leaves nothing out.
Following a tab adds a history entry, so Back returns to the tab before. With the keyboard, Left and Right (wrapping),
Home and End move between the tabs and select the one reached; Tab then moves into the tab's content. The seed explorer
has an address of its own, `/runs/<run id>/seeds`, which also holds its filters; `?tab=seeds` leads there too. The selected tab is marked by a bold label and a thicker
underline as well as by colour, and on a phone the tab row scrolls sideways instead of wrapping.

While a run goes on, its page also says how long ago it was first started and what its time limit is. A run whose worker was
lost, or whose server stopped, may be started again: the page then says how many times it was started, and that it began again
at its first seed.

**Where the seeds start**, on the Seeds and trials tab, draws the saved point of a run on the dhyve backend
(experimental, not covered by the support matrix, no results published) and a line from it to each seed, with the seed's
result in words, by a mark and by colour. Each seed links to its trial. A run of more than 40 trials has one line for
each result, with the number of seeds, and its first 12 failures keep lines of their own, named by trial number where
the page has not read the seed. "No failure seen" is not a pass: these trials are in no rate. A seed with an
infrastructure error may never have started. The results are stored as the trials are judged, so a run still going, and one
that was cancelled or ended in an error, shows those it had judged by then. There is one saved point in a run; points inside its trials are described [below](#ways-of-failing-points-faults-and-services). The section is shown only
when the server says that the backend starts its seeds this way (`shared_start` in [api.md](api.md#get-apitargets)).

Two facts are shown only for a backend that reports them. **Now** is what the run last said it was doing, from its start until a trial
is counted, so that a long set-up is not silent; it goes away when a trial is counted or the run ends. **Input id** is a short name for the input the run
executes, and stays after the run. Both come from the run's events.

The run page also shows the coverage chart (below), so opening a run page makes a request to
`GET /api/runs/{id}/coverage`; it is repeated while the run is live and only while the Properties tab is showing. The
page's event stream (`/api/runs/{id}/events`) stays open for as long as the page is, whichever tab is selected, so the
lines that arrive while another tab is showing are there when Activity is opened. It does not pause while the browser
tab is hidden. When the server ends the stream while the run is still going (it does after ten minutes) the page opens it again
after the last event it read, less often while nothing new comes, and stops when an event says that the run is over.

## Ways of failing, points, faults and services

Experimental, not covered by the support matrix, no results published. Each part is shown only when the server says that the target or its backend can do it,
or when the run holds the data; otherwise it is not there.

**Ways of failing** is at the top of a failed run's **Failures** tab. Trials that failed in the same way are listed once: what failed, how many trials, their
seeds, a link to the first one, the lines that no passing trial printed (with a link to the place in the output) and the command that runs the first seed again as it ran, with the run's own options about faults. When no command does that, the page says why. A group is not
proof of one bug, and the page says so. When no output of a passing trial was kept, no line can be called new, and the page says that once. Trials with no clear result
are counted in words and are not in the list. It is the answer of [`GET /api/runs/{id}/bugs`](experimental-bugs.md).

Each way has a mark: **New**, **Seen before** with a link to the first stored run that shows it, **Not seen before** with the number of complete earlier runs that rests on, **Seen before in part**, or **Not known** with the reason. An exit code alone is never new or seen before. Under the list, and on the Failures tab of a finished run without a failure too, **Beside an earlier run**
compares with the target's newest earlier run that came to a result, or with another that you choose under **Compare with** (the 50 finished runs before this one). It gives the number of seeds of both, says what was not the same in
them or is not known to be, and lists the ways of failing of that run that were not seen in this one. Not seen does not mean fixed, and the page says so. See [how it is decided](experimental-bugs.md#beside-the-earlier-runs-of-the-target).

**A replay without an answer.** A replay can end with **No answer**: it ran and shows nothing about the failure, for the reason that is given. It can
also have **Failed in another way** than recorded. Neither is "Did not fail on replay", and neither says that the failure is fixed. A failure that was found from a moment inside
a trial (experimental) is replayed from that moment, which is reached and checked again first. When its bundle is from an older version that did not record the way there, the page offers no replay and says to run the branch again.

**Points inside a trial**, under "Where the seeds start" on the Seeds and trials tab, lists the moments from which other seeds were run, by trial, each named by the
output line before it. "Processor branches after the save" is the exact place. **Run other seeds from another moment** starts more; it needs the `run` role. **Run other seeds from a moment of it**, on a trial's page, leads to the same form, with the trial filled in. Two of its fields can stay empty. **First seed** is the first of the new seeds, and the others follow it in order; without one the server picks it. The
range must not hold the trial's own seed, which would only repeat the trial: the server refuses that. **Time limit** is for the new seeds and not for the repeat of the trial; without one the target's own limit counts. A branch
whose trial was not repeated and checked has no result from its point: the page says so and gives no count of failures. A run that is itself a branch says where it starts, and
says that its seeds start there only once that check is stored. Its page and the pages of its trials say under the title that it is a branch, with a link to the trial it began in.

**What happened, in guest time**, on a trial's page, draws one line for each service. A gap is a service that was stopped, paused or cut off, a dashed line is one whose network was
slowed or lost packets, that could not reach another group of services, or whose clock was wrong, and in the shaded time no fault begins. A fault of the whole machine, such as a wrong clock, has a line of its own. A split into two groups is on the line of each service in them, with the number of its group. The sentence above the drawing says how many of the planned faults were
carried out, and whether one was still going on at the last event. **Planned faults** under it lists what the seed planned: when, for how long, how strong, and what became of it. A planned fault that no event tells of
is taken to have come after the end of the trial; when events were lost, or none were kept, the page says that it is not known. The last table has every event in order. A kill has no end: its service stays away. All of it is what the guest reported, and no verdict rests on it. Output lines have no time of their own, so they are not in the drawing; they are in the list under **Output**.
When the log of a service was longer than what is kept (experimental, Compose projects), the **Output** part says whose log was cut and at which time of the test; of what came after, only violations and
properties of that service were kept, as far as they fitted.
**Output**, for a trial of a Compose project, is one list of what all services wrote, with the events, the faults and the ends of services between the lines, and the moments
from which other seeds were run. Choose one service or one stream, find a text, or show only the matching lines; the events stay. A link to a line opens the list there. The list rests on the order in which everything reached
the machine's one console, and that order shows two things: the lines of one stream are in the order they were written, and each line was written before the machine noted any event below it. Nothing more is certain. The end of a service is noted a moment after it happened, so a line just above an end can be a result of it. The machine collects the
output of its services when it can, so a line can be older than events above it, much older when its line end came late, and of lines from different services between the same two events (or from the two streams of one service) nobody can say
which was written first. Each such part says so and has a dashed edge. A moment has its place only when the line before it is in the kept output exactly once, nothing of that service's output is missing, and no event comes right after the line (unless the moment was asked for by that line); the page counts the others. A record
from an earlier version has no such order, nor has one that had no room left for it: then the services are shown one at a time, as before, and the page says why.

**Run again without the faults**, the main button of a failed trial that had faults, starts the same seed with nothing done to the services. If it fails, the failure does not need a fault; if it does not, that is one seed. A trial that went on from a point of another trial does not have the button: its seed alone, from the start, is a different trial.
That run's page says that the faults were left out, and so does **Compare** when one of its two runs is such a run.

**Experiments**, on a trial's page, runs one command, or reads one file, in a copy of the trial's machine at a moment you choose. It is there only for a caller
with the `admin` role, and only when the server says that it has experiments switched on; they are off by default. Where they are off, an admin sees those made with the trial before, to read only, and what switches them on; when there are none, there is no section. The stored trial and its verdict do not change. An experiment
is a record of its own: who asked, when, for what and how it ended. It is not a run, a trial or a failure, and is in no count and no rate, so it has a colour and a label of its own
and an exit code is told without a judgement.

- Give the program and its arguments, one on each line; no shell reads them. The command runs as root in the copy, and in a Compose project as the user of the service. Do not type a password: what you type is stored as it is, every admin can read it, and it stays when the run is removed.
- The trial is run again up to the moment and checked first, so it takes about as long as three trials, and first the set-up of the machine, often some minutes, when the server
  keeps no save. It cannot be cancelled. When the answer to the start is lost, the page says that it is not known whether it was started, and asks for the list again. One runs at a time, and none while the server's own machine has
  a run of this backend to do. Another is refused, not queued.
- What a command prints and what a file holds are never stored. The server keeps the last few for some minutes, and every admin can read them; after that the page says that only the record is left.
- A file can be saved. The page does not open it.
- When a trial cannot be used, the page gives the server's reason.
- For a Compose project the form asks first for the **Service**, for a command and for a file. None is chosen for you, unless the project has only one. The list says what the stored trial tells of each: a job that had ended before
  the test started is marked "had ended", and a service that ended later in the trial "ended in this trial", or "killed by a fault". The trial does not set such an end beside an output line or a count of processor branches, so the page cannot say whether it came before your moment. You can choose
  these services all the same. The server decides, and it finds out that a service is not running only after the trial was run again. When the server does not list the project's services, or does not have the trial's target any more, the page says so and has no form. See
  [experimental-compose.md](experimental-compose.md#a-command-or-a-file-at-a-moment-of-a-trial).

This part has been tried on a server with stand-in VM programs and a made-up Compose project, not with a real machine.

**A target's page** (`/targets/<name>`, from the Targets list) shows what the target is, what its runs can do and its newest runs. **Start from a moment** and **Faults** have a row each, which goes by the
target and not only by its backend: yes, not switched on for this target (with the setting that does it), no because of its backend or because it runs one program, or not known because this server does not have the backend. For a Compose project it
also lists the services that one stored trial of the newest run names: the faults each had, and the exit code of one that ended by itself. When not all events were kept it says that
the end is not known. How the test itself ended is on the trial's page.

## Searching a run's output

The **Output** tab of a run looks for a text in what the run's trials wrote to standard output and standard error. Type the
text, choose which trials and which stream if you want fewer, and press **Search**. The text is looked for within a line and
is not a pattern. The search is part of the address, so a link to it can be shared.

**Seed** searches only the trial that ran that seed. The answer is then about that one trial, and says when the run has no such trial or kept no output of it.

- One sentence gives the answer. It says that no trial has the text only when all output of every trial was read. With a filter it
  names what was searched, for example "No failed trial has the text in stderr", because it knows nothing about the rest.
- Under it is a list of what was not read: trials that kept no output, output that was cut, trials that are not stored, or a run that has not
  finished, was cancelled or ended in an error. Such a run may have run trials that were never reported.
- **Seeds** splits the trials into those that have the text, those that do not and those for which it cannot be told, by
  failed, passed and other, and lists the seeds of each. "Other" holds trials without an answer and those left out of the rates.
- **Lines** shows each matching line with one line before and after it, or as many as **Lines around** says (0 to 5). Its link opens the trial's page at that line.

Only kept output can be searched: most passing trials keep none, a passing trial of a `sim` target never has any, and a long stream
loses part of it ([what was not read](api.md#searching-a-runs-output)). Lines that start with `hermit:` are dropped from what a `process` target prints before anything is kept, and leave no
trace. What a program of the experimental dhyve backend printed before it said `ready` is in no trial's output. A long search is read in steps; when it stops before the end, the page says so
and **Search the rest** goes on.

Lines are listed by trial, then standard output before standard error, then by line number. That is the order each stream
was recorded in. No time order between the two streams, or between threads or processes that share one, is recorded.

Control characters are shown spelled out, for example a tab as `\u{9}`. You can search for text copied from the page: `\u{9}` in the text
stands for the tab as well as for those five characters.

A trial whose guest ran several services says for each line which one printed it, and the trial's page has a **Service** list to
choose whose output is shown. Where the record has the order of all of them (experimental), the page
[shows them together](#ways-of-failing-points-faults-and-services).

On a trial's page the line numbers count the kept lines of the stream from 1. An address with
`?stream=stderr&line=120` opens that stream, marks the line and scrolls to it, and shows the lines around it when it is not
in the end part that the page shows otherwise. The page says so when the kept output has no such line.

## Comparing two runs

**Compare** in the left column opens the page at `/compare` with the newest runs to choose the first one from. **Compare with
another run** on a run's page opens it with that run chosen. It then lists the newest runs of the same target to choose from and has a box for each run id. The address `/compare?a=<run id>&b=<run id>` opens a comparison directly,
so it can be bookmarked or shared. The page needs the `read` role and starts nothing.

- **Were the inputs the same?** comes first. When the targets or the backends differ, the page says the inputs differ.
  Otherwise it says that it is not known: the server sends the target's name and the backend, which do not show whether
  the program, its settings and the machine were the same. In both cases the page says that it cannot tell what a
  difference between the runs means. It never says that two runs had equal inputs. It also says when the budgets differ.
- **Facts and counts**: target, backend, state, how the run ended, time, first seed, budget, trials, steps (of a simulation) and failure
  records of each run, and its stored trials counted as failed, did not fail or no clear result. A trial that was
  inconclusive, cut short, unusable or hit by an infrastructure error has no clear result, and neither has a pass that
  lost events or sent no report. A simulation trial that did not fail counts as one that did not fail, although the seed
  explorer adds that it is not counted in a rate. Warnings the run finished with are listed under the table.
- **Seeds**: every seed either run has a stored trial for, with both results (each a link to its trial) and how they
  compare. The **Show** list narrows the table and has the count of each group; it opens on the seeds that differ when
  there are any.
- **Properties**: matched by id, with each run's status and the server's own rate. Only the status is compared; the page
  does not test whether two rates differ.

| Compared | A seed | A property |
|---|---|---|
| Same | neither trial failed, or both failed the same properties (where neither names a property, with the same text) | the same status |
| Different | one failed and the other did not, or they failed different properties | another status |
| Cannot tell | a trial has no clear result; both failed but the failed properties are not all known, or none is named and the text differs; a run holds the seed twice; or one run was not read to its end | unrated in either run, declared in two ways, or one run was not read to its end |
| Only in run A or B | only that run has a stored trial of it | only that run lists it |

"Same" is about the result only. It does not say that two trials did the same things.

Some pairs are not compared in full, and the page says why: runs of two targets show their facts only, because a seed
means something only to its own program; while a run is still going its facts are kept up to date, and seeds and
properties are read once both runs have ended; a run with no stored trials (a search may leave none) has no seeds to
compare; a run that does not exist is named, with the boxes to choose another. The page reads up to 10,000 trials (the
most a run may have) and 5,000 properties of each run, 500 to a request, from
[`GET /api/runs/{id}/trials` and `/properties`](api.md#endpoints-and-the-role-each-needs), so two of the largest runs
take 40 requests for their trials.

## Coverage chart on the run page

A run page has a **Coverage over trials** section, on the Properties tab, drawn from `GET /api/runs/{id}/coverage`. It has three small charts
that share one axis, the trial number: property ids reached, property ids seen true, and distinct schedules. Each is a
cumulative count of distinct things seen so far, so a line never falls, and each has its own scale starting at zero
because the units differ; the label at the top of each y-axis is the round value the top edge stands for, and the line is
drawn to that scale. A flat stretch means nothing new was seen there; it does not mean nothing is left to find.
Under the charts, **Show as a table** lists the same points as figures.

- The chart draws at most 2,000 points. A longer series is thinned evenly, keeping the first and the last point, and the
  page says **Downsampled** with how many points it shows of how many it received. The figure under each heading (final value and the trial it last rose at) comes from every
  point, so that trial may not be one of the points drawn. The server may already have thinned a
  very long series; the page says that too.
- A run that is still going is refreshed every few seconds, and loaded once more when it ends.
- A run with no judged trial says so instead of drawing an empty chart.
- A run whose three counts all stayed at zero shows one sentence instead of three flat charts: "Every count stayed at
  zero over N trials: no property ids reached, no property ids seen true and no distinct schedules. This records that
  none were counted, not that none exist."

## The Workers page

For an admin, the Workers page ends with the messages the server sends when a run ends
([deploy.md](deploy.md#a-message-when-a-run-ends)): whether they are on, to which host, how many arrived and the last that did not.

The Workers page (the address `/workers`) reads [`GET /api/workers`](api.md#get-apiworkers) and shows what
the server sends, and nothing else. It needs the `read` role. Above the table it says how many jobs are waiting for a
worker and how many are held by workers. Each row of the table is one worker:

- **State**: Busy when the worker holds a job lease that has not ended, Idle when it holds none and the server heard
  from it within one lease length (two minutes by default), Not seen recently when it was last heard from longer ago.
  The state is worked out each time the page loads. A worker that is lost shows as Busy until its lease ends: after two minutes
  for one of the server's own, and after up to 30 for one on another machine ([how long exactly](deploy.md#how-long-a-lost-worker-goes-unnoticed)).
- **Trust**: Trusted or Untrusted, as set by an administrator. Claims need trusted workers; data from an untrusted
  worker is shown, labelled as unverified. With the `admin` role each row has a button, **Trust** or **Stop trusting** with the worker's name, which says what changes and
  asks before it does anything. A change counts for what the worker reports afterwards: trials that are stored keep the label they have. A remote worker that
  registers again is a new one, and starts untrusted. The server's own workers are trusted again each time the server starts. Without the role the page says that an administrator can do it. The same by HTTP is
  [`POST /api/workers/{id}/trust`](api.md#post-apiworkersidtrust).
- **Capabilities**: what the worker said about itself when it registered, one line per key. The server does not check
  it. Text that was not JSON is reported as unreadable, and long values are cut to 120 characters and at most 8 lines are shown.
- **Holding**: the runs the worker holds a job for, as links to the run page, and how many more it holds if there are
  more than three.
- **Last seen**: when the server last heard from the worker.
- **Id**: the worker's id, shown only when the server sent it, which is from the `run` role. The id is a credential for
  the worker endpoints, so a `read` caller sees no Id column, and the page says so.

The page loads again every three seconds, stops while the browser tab is hidden, and says when a load fails while
keeping the rows it already has. With no workers it says so and says how one starts: `hairspring serve` runs one inside
the server unless given `--workers 0`, and `hairspring worker` registers a remote one. Against an older server that does
not send the new fields (`state`, `capabilities`, `current_jobs`, `leased_jobs` and the queue), State and Holding read
"Not reported by this server" and there is no queue line; a worker that is busy is not shown as idle. Trust and
Capabilities still show from the fields such a server does send: Trust from `trusted`, and Capabilities as the
`caps_json` text, cut to 8 lines of 120 characters, or "Not reported by this server" when there is none. If the
response has no list of workers, the page says it could not load them. The
table is inside a scroll region, so on a narrow screen it scrolls sideways and the page does not.

## The trial page's own links

The page of a failed trial has the failure that is stored for that very trial on it. A run stores only some of its failures; for a failed trial without one the page says
that the server names none. The links under **On this page** put the section into the address, so that a copied address opens the page there. An address that also
names a line (`?line=`) opens at the line.

## How the pages are sent

A file whose name has a hash of its contents is kept by the browser for a year. The page itself is asked for each time, and is not sent again when it has not changed.
Text is sent compressed to a browser that takes gzip.

## Side navigation and colour theme

The web UI has a side navigation column with **Start a run** and links to Overview, Runs, Failures, Compare, Targets, Workers, the Glossary and the wiki (**Help**); the link for the
section you are in is marked. On a narrow window (860 pixels wide or less) it is behind the **Menu** button; Escape closes it.
At the foot of the column is a **Colour theme** switch with three buttons: System (follow the browser or operating system setting,
the default), Light and Dark. The choice is saved in your browser's local storage, so it is remembered per browser and
is not shared between browsers or machines. If the browser blocks storage (some private windows do), the choice still
works but lasts only until you close or reload the page.

To show your organisation's name in the top bar, start the server with `hairspring serve --organisation "Acme Ltd"` or
set `HAIRSPRING_ORGANISATION`. It is plain text of at most 80 characters (no logo, no markup); an empty value, or no
setting, shows nothing, and a name with a line break, another control character or an invisible formatting character
is refused when the server starts. The browser reads it from `GET /api/health`, which adds an `organisation` field
only for a caller with a valid token (or any caller when the server has no tokens), so a probe without a token still
gets just `status` and `version`. A health request that carries a token is counted against the per-client rate limit
as the other endpoints count it: with a valid token it counts against that token's own allowance, and with a wrong
token against your address's allowance. The `organisation` field is left out (the answer is still 200) once the
token's own allowance is used up, or while your address's allowance is, so health cannot be used to guess tokens. A
request without a token is never limited.

## The search box

The top bar of the web UI has a search box (shown only when the server has `GET /api/search`; an older server hides it).
Type at least 2 characters of a run id, failure id, target name, property id, seed or schedule fingerprint. It waits for
a short pause in typing, then lists matches in groups. Down and Up move through them, Enter opens the highlighted one (or
the first), and Escape closes the list; a second Escape clears the text. Only ASCII letters, digits and `_ - . : /` are
accepted, up to 64 characters; the box says so rather than sending anything else, and says where to search what programs printed: in the **Output** tab of a run. Property ids come from the program
under test and are shown as escaped text. "No matches." means none among the recent runs the search looks in, and the
box says how many; see [`GET /api/search?q=...`](api.md#get-apisearchq) for what is looked at. A hit whose id the page cannot
link to (for example a run id containing `.` or `:`, which the server accepts) is left out, and the box says "Some
results could not be shown." instead of "No matches." when that leaves nothing. When the page loads, the box asks the
server once whether search exists, using a text the server refuses before looking anything up; that costs no database
query but does count as one request towards your address's rate limit. After the server answers 429 the box stops
searching until the time it gave has passed, then clears the message and searches the text still typed. If the server
cannot be reached it says "Search is unavailable until the connection returns."

## Accessibility

The web UI is meant to work with a keyboard and a screen reader. A "Skip to content" link is the first stop on every
page. Each page has one level 1 heading and the levels below it follow on from it; a page, run, trial or failure that
does not exist has its own heading ("No such page", "No such run", "No stored trial") above the explanation. The
navigation, the main content and each named section are landmarks, and a name is used by one landmark per page. A table
too wide for the window scrolls inside a box with a name that you can reach with Tab; the raw event text, the failure
bundle and the output tail are such boxes too. A change of page is announced by title in a polite live region, an error
that stops a page loading is announced as an alert, and the colour theme switch marks the chosen button as pressed. The
colour pairs the pages use are checked against WCAG contrast ratios, in both themes, by `web/src/contrast.test.ts`.

The test suite in `web/` runs axe-core over the main pages (`npm test` in `web/`, file `src/a11y.dom.test.tsx`). It
checks what can be read from the markup: names, roles, heading levels, landmarks, tables and ids. happy-dom has no
layout, so colour contrast and target size are not checked there. To check those in a real browser, build the UI,
serve it from a scratch `hairspring serve` on a loopback address and run axe-core in Chromium (for example through
Playwright) against each page in both themes and at 1280 and 390 pixels wide. That check is not part of the
automated tests, because it needs a browser download and seeded data and would make the build slower and less steady.

## HTTP API

Everything the web UI shows comes from the server's REST API, which you can call from a script or CI. The reference is
in [api.md](api.md): who may call each endpoint (`read`, `run` or `admin`), the error shapes, the rate limits, and the
endpoints listed here:

- [`GET /api/me`](api.md#get-apime);
- [`GET /api/workers`](api.md#get-apiworkers), and trusting a worker, [`POST /api/workers/{id}/trust`](api.md#post-apiworkersidtrust);
- [`GET /api/search?q=...`](api.md#get-apisearchq);
- paging and filters on `/api/runs` and `/api/failures`, in [api.md](api.md#paging-and-filters), with the detail in
  [architecture.md](architecture.md#paging-and-filters-on-the-runs-and-failures-lists); lists can also be read as
  [NDJSON](ndjson.md).

To run Hairspring in CI, see [ci.md](ci.md).

## Start a run or a sweep from the web UI

With `hairspring serve` running, the Start a run page of the web UI (`/start`) has a form that starts a run through [`POST /api/runs`](api.md#post-apiruns). Pick
a target and a run type. A search (`Find a failure`) ends at its first confirmed failure, so it has no rate. A sweep
(`Measure how often`) runs every trial of its budget, continues after a failure and stores every trial, so a rate can
be stated for the trials it ran; a sweep with no failure says only that those trials did not fail.

- The form shows the budget the server will enforce before you start: the target's trial and wall-clock budgets, and,
  for a simulation (`sim`) target, its step budget, or for a WebAssembly (`wasm`) target the instructions that one trial may run. A sweep can take a long time. It is bounded by those budgets,
  and a cancel, or three host failures in a row, ends it early.
- A sweep takes an optional number of trials, from 1 to 10,000 (the server clamps larger values to 10,000). The form
  sends it inside the target's whole budget, so the target's steps and seconds are unchanged. It does not change the
  step budget.
- A time limit is optional too, from 1 second to the longest this server gives a run: 600, unless whoever started it set
  another with `--max-run-secs`. The form says the number.
- A sweep for which you give a number of trials or a time limit, and which ends before its last trial with no failure, is
  `inconclusive`, not passed. A time limit alone counts too, because the form then sends the target's number of trials with it.
  With both boxes empty, such a sweep is passed for the trials it ran.
- The seed is optional, as on the command line.
- For a target whose runs have faults (experimental, Compose projects), the form says which kinds and at what level. They cannot be changed here.
- `/start?from=<run id>`, which **Run again with these settings** on a run's page opens, fills the form in from that run: target, run type, seed and limits.
  The same seeds run again, on the target as it is configured now; clear the seed for new ones. The limits stay empty when the run had the target's own and nobody chose them, so that the new run is judged
  the same way. The page says what it could not take over: limits above what the form takes, a seed above 2^53 (use the command line), or faults or a backend that
  are not the ones the target has now. When nobody chose the limits but the target's have changed since, the run's are filled in and the page says that they now count as chosen. When the server no longer has the target, there is no form. A run without its faults has a button of its own, and a run that began at a
  moment of a trial leads back to that trial's run (both experimental).
- Starting a run needs a token with the `run` role. The page asks the server for your role ([`GET /api/me`](api.md#get-apime)) when it
  loads, and again after you sign in. With the `read` role, Start run is disabled and a line beside it
  says your role cannot start runs and to ask an administrator for the run role. If the server cannot say what your
  role is (an older server, an error, or no answer within 5 seconds), the button stays available and the server
  decides: it answers 403 ("this endpoint requires the run role") and the form says the token cannot start runs.
- Once the server accepts the run, the browser opens its page. Confirming a failure is not started from the browser unless the server was started with `--max-confirmations`.

## Typefaces and licence

The pages use Atkinson Hyperlegible Next and Atkinson Hyperlegible Mono, in which 0 and O, and 1, l and I, are easy to tell apart.
Both are served by `hairspring serve` itself; the pages load nothing from another host. They are under the SIL Open Font
License 1.1, whose text the server has at `/fonts-licence.txt`.
