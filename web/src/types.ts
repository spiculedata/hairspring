export type RunState = 'queued' | 'running' | 'passed' | 'inconclusive' | 'failed' | 'error' | 'cancelled';

export interface Budget {
  max_steps: number;
  max_trials: number;
  wall_secs: number;
}

/** What a backend can do. It describes the backend, not the machine the server runs on. */
export interface Capabilities {
  replay: boolean;
  confirm: boolean;
  shrink: boolean;
  strict_verify: boolean;
  snapshot_branch: boolean;
  fault_injection: boolean;
  multi_process: boolean;
  /** Absent from a server too old to send it. */
  shared_start?: boolean;
}

/** The guest machine's settings, with the defaults filled in. */
export interface DhyveSettings {
  memory_mib: number;
  branch_limit: number;
  checkpoint_at: 'start' | 'ready';
  /** Only with `checkpoint_at` = `ready`. */
  ready_timeout_secs?: number;
  /** The faults between the services of a compose target (experimental), when it has any. */
  faults?: { level?: string; kinds?: readonly string[] };
  /** Experimental: other seeds can be run from a moment of a trial. Absent when not. */
  branch_points?: boolean;
}

/** The kind of target whose runs start several services in one machine: a Compose project. */
export const SEVERAL_SERVICES = 'compose';

export interface TargetService {
  /** Untrusted text. */
  readonly name: string;
  readonly networks: readonly string[];
  /** The services it starts after, and what each has to be by then. */
  readonly after: readonly { readonly service: string; readonly until: string }[];
  /** The one that is the test. */
  readonly test?: boolean;
}

export interface Target {
  /** The kinds of fault its runs put between its services (experimental); absent when it has none. */
  faults?: readonly string[];
  name: string;
  kind: string;
  description: string;
  /** Absent from a server too old to send it. */
  budget?: Budget;
  /** The backend that runs the target. Absent from a server too old to send it. */
  backend?: string;
  /** `null` when the server does not have the backend, which means "not known", not "no". Absent from an old server. */
  capabilities?: Capabilities | null;
  /** How long one confirmation started here may take, when the backend states its own; else `/api/me` says it. */
  confirm_wall_secs?: number;
  /** Whether other seeds can be run from a moment of its trials (experimental). Read with `hasBranchPoints`. */
  branch_points?: boolean;
  /** Whether a command can be run at such a moment (experimental); the server must allow it too. */
  commands?: boolean;
  /** Only for a `dhyve` target. */
  dhyve?: DhyveSettings;
  /** The services of a `compose` target (experimental), in the project's order. Absent when the server cannot tell. Read with `servicesOf`. */
  services?: readonly TargetService[];
}

export interface Run {
  id: string;
  target: string;
  backend: string;
  state: RunState;
  seed: number;
  created_at: number;
  started_at: number | null;
  finished_at: number | null;
  steps: number;
  trials: number;
  error: string | null;
  /** The stored column. Servers older than schema version 6 read `search` for sweeps too (issue #132), so do not decide anything from it. */
  mode?: string;
  /** What the run was asked for (target, seed, budget, mode), as JSON text. Absent from a server too old to send it. */
  config_json?: string;
}

/** Where a failure stands, derived by the server from its stored confirmation checks. */
export type FindingStatus = 'candidate' | 'rerun_repeated' | 'confirmed' | 'verified' | 'not_reproducible' | 'control_failed';

/** Every finding status this browser knows; one the server adds later is not in this list. */
export const FINDING_STATUSES: readonly FindingStatus[] = ['candidate', 'rerun_repeated', 'confirmed', 'verified', 'not_reproducible', 'control_failed'];

/** A failure's standing in one line. Present on the failures of `GET /api/runs/{id}`, absent from other lists. */
export interface FindingSummary {
  status: FindingStatus;
  checks: number;
  environment_pinned: boolean;
}

export interface FailureSummary {
  id: string;
  run_id: string;
  target: string;
  message: string;
  original_len: number;
  shrunk_len: number;
  bundle_hash: string;
  created_at: number;
  /** The seed its bundle runs, as a string. Present on the failures of `GET /api/runs/{id}` where the bundle can be read. */
  seed?: string;
  finding?: FindingSummary;
  /** The trial its run started from, for a run from a point of a trial. Only in `GET /api/failures`. */
  branch?: { run_id: string; trial: number };
}

export type CheckKind = 'same_seed_rerun' | 'bundle_replay' | 'fixed_control' | 'strict_verify' | 'needed_faults';
export type CheckStatus = 'pass' | 'fail' | 'inconclusive' | 'skipped';

/** One stored check. The free text a runner reported is under `guest` and is untrusted. */
export interface CheckView {
  id: string;
  confirmation_id: string;
  ordinal: number;
  kind: CheckKind;
  status: CheckStatus;
  counts: { passed: number; failed: number; inconclusive: number };
  artefacts: string[];
  environment: Record<string, string>;
  started_at: number;
  finished_at: number;
  runner_trusted: boolean;
  created_at: number;
  guest: { command: string; detail: Record<string, string> };
}

/** `GET /api/failures/{id}/checks`. */
export interface FailureChecks {
  failure_id: string;
  finding: FindingStatus;
  /** The confirmation `finding` is derived from: see `docs/api.md` for which one that is. */
  confirmation_id: string | null;
  /** The newest confirmation, when it left `finding` as it was because checks of it were inconclusive. Absent from an old server. */
  latest_without_answer?: string | null;
  environment_pinned: boolean;
  checks: CheckView[];
}

/** `GET /api/failures/{id}/confirm`: whether a confirmation started from the API is running, as this server knows it. */
export interface ConfirmStatus {
  enabled: boolean;
  state: 'idle' | 'running' | 'failed';
  /** The server's own words for why an attempt failed; present only when `state` is `failed`. */
  reason?: string;
}

export interface Step {
  index: number;
  action_id: string;
  label: string;
  state: string;
}

/** The few property figures `GET /api/runs/{id}` carries for a run whose trials were stored. */
export interface RunPropertySummary {
  /** The lowest failing seed among judged trials, as a decimal string. */
  first_failing_seed: string | null;
  stopped_at_first_failure: boolean;
}

/** The server's own count of how every trial of a finished sweep ended (`sweep` of `GET /api/runs/{id}`). */
export interface SweepSummary {
  trials: number;
  passes: number;
  violations: number;
  /** Timed out, or cut short by the wall-clock budget. */
  inconclusive: number;
  /** Finished, but their events could not be used. */
  unusable: number;
  /** The host failed ("failed in the host"). */
  infra: number;
  /** Decimal strings, lowest first, at most ten. */
  first_failing_seeds: string[];
}

export interface RunDetail {
  run: Run;
  failures: FailureSummary[];
  properties?: RunPropertySummary;
  /** Absent for a search, a run still going, and a sweep that ended short of its budget without reaching a limit. */
  sweep?: SweepSummary;
  /** The sweep ended in an error or was cancelled, so its counts are not offered as a rate. */
  sweep_partial?: boolean;
  /** Notes the run finished with that stand beside its result; a result is read with them. Absent when there are none. */
  warnings?: string[];
}

export interface FailureDetail {
  record: FailureSummary;
  /** The seed the bundle runs, as a decimal string. Absent when it cannot be read, and from an older server. */
  seed?: string;
  steps: Step[];
  bundle: string;
}

export interface ReplayResult {
  reproduced: boolean;
  steps: Step[];
  /** False when nothing was run (the bundle was recorded on another backend). Absent when the replay ran. */
  ran?: boolean;
  environment_changed?: boolean;
  warnings?: string[];
  /** Why a replay that ran and did not reproduce the failure shows nothing. */
  inconclusive?: string;
  /** How the target failed when it failed, but not as recorded: neither the finding nor a fix. */
  other_failure?: string;
}

// ---- Results explorer (GET /api/runs/{id}/properties and /properties/{idx}) ----
// Mirrors crates/hairspring-service/src/view.rs and crates/hairspring-props/src/honesty.rs. Every string that comes
// from the program under test sits under a `guest` object; every other string is the server's own wording.

export type PropertyStatus = 'violation' | 'unmet' | 'unrated' | 'pass';
export type AssertKind = 'always' | 'always_or_unreachable' | 'sometimes' | 'reachable' | 'unreachable';
/**
 * Which count a rate is of. The server's `RateBasis` enum has no serde rename, so `/properties` sends it as
 * `TrialsFalse`; the snake_case spelling is accepted too, so renaming it on the server cannot break the page.
 */
export type RateBasis = 'TrialsFalse' | 'TrialsTrue' | 'TrialsHit' | 'trials_false' | 'trials_true' | 'trials_hit';

/** The server's rate cell, tagged by `kind`. Fractions are in 0..1. */
export type RateCellData =
  | { kind: 'rate'; basis: RateBasis; k: number; n: number; point: number; lower: number; upper: number }
  | { kind: 'zero_events'; basis: RateBasis; n: number; upper_bound: number }
  | { kind: 'unrated' }
  | { kind: 'not_a_rate'; basis: RateBasis; k: number; n: number };

export interface GuestLoc {
  file: string;
  line: number;
  func: string | null;
}

export interface GuestProperty {
  id: string;
  msg: string;
  loc: GuestLoc | null;
}

export interface PropertyRow {
  idx: number;
  status: PropertyStatus;
  kind: AssertKind;
  must_hit: boolean;
  rate: RateCellData;
  /** The server's own wording of `rate`; the UI renders from `rate` and wording.ts instead. */
  rate_text: string;
  unmet: string | null;
  trials: number;
  trials_rated: number;
  trials_claimable: number;
  trials_unreported: number;
  trials_degraded: number;
  trials_perturbing: number;
  trials_conflicted: number;
  failures_seen_in_inconclusive_trials: number;
  trials_hit: number;
  trials_true: number;
  trials_false: number;
  evals: number;
  /** A decimal string: a seed can exceed 2^53. */
  first_failing_seed: string | null;
  guest: GuestProperty;
}

export interface Excluded {
  degraded: number;
  perturbing: number;
  inconclusive: number;
  report_missing: number;
}

export type RunCompletion =
  | { kind: 'running' | 'complete' | 'stopped_at_first_failure' | 'ended_early' | 'digest_allowance_used_up' | 'rows_refused' | 'aborted' }
  | { kind: 'time_or_step_limited'; trials_run: number; trials_budget: number };

export interface RunHeader {
  trials_judged: number;
  trials_rated: number | null;
  trials_claimable: number | null;
  distinct_schedules: number;
  excluded: Excluded;
  completion: RunCompletion;
  completion_label: string;
  stopped_at_first_failure: boolean;
  ingest_incomplete: boolean;
  workers_contributing: number;
  workers_untrusted: number;
  unverified_worker_data: boolean;
}

export interface ClaimView {
  allowed: boolean;
  text: string | null;
  chips: string[];
  caveats: string[];
  withheld: string[];
}

export interface PropertyPage {
  run_id: string;
  headline: string;
  header: RunHeader;
  claim: ClaimView;
  notes: string[];
  counts_by_status: Partial<Record<PropertyStatus, number>>;
  total: number;
  next_cursor: string | null;
  properties: PropertyRow[];
  guest_note: string;
}

export interface SeedRef {
  seed: string;
  seq: number;
}

export type SeedsKind = 'failing' | 'hit' | 'never';

export interface PropertyDetail {
  run_id: string;
  property: PropertyRow;
  seeds_kind: SeedsKind;
  seeds: SeedRef[];
  next_cursor: string | null;
  scanned_trials: number;
  completion_label: string;
  guest_note: string;
}

export type PropertySort = 'status' | 'id' | 'rate' | 'evals';

export interface PropertyQuery {
  status?: PropertyStatus;
  kind?: AssertKind;
  q?: string;
  sort?: PropertySort;
  cursor?: string;
  limit?: number;
}

/** What the server says a worker is doing, worked out when it is asked. A word this browser does not know is shown as Unknown. */
export type WorkerState = 'busy' | 'idle' | 'not_seen_recently';

/** A job a worker holds: the run it belongs to, what kind of job it is, when the lease ends (ms) and how often it has been leased. */
export interface WorkerJob {
  run_id: string;
  kind: string;
  lease_until: number;
  attempts: number;
}

export interface Worker {
  /** Hidden from read-only tokens (it doubles as a lease credential). */
  id?: string;
  name: string;
  last_seen: number;
  registered_at: number;
  /** The fields below are sent by servers that report worker state; an older server leaves them out. */
  state?: string;
  trusted?: boolean;
  /** What the worker said about itself at registration, when that was JSON; `null` when it was not. Never checked by the server. */
  capabilities?: unknown;
  caps_json?: string;
  /** At most three of the jobs held, oldest first; `leased_jobs` counts them all. */
  current_jobs?: WorkerJob[];
  leased_jobs?: number;
}

/** Jobs waiting for a worker and jobs held under a live lease. */
export interface QueueSummary {
  queued: number;
  running: number;
}

export interface WorkersOverview {
  workers: Worker[];
  /** Absent from an older server. */
  queue?: QueueSummary;
}

/** One step of a run's coverage series, taken at trial number `seq`. All counts are cumulative and never fall. */
export interface CoveragePoint {
  seq: number;
  /** Distinct catalogued property ids reached at least once. */
  ids_hit: number;
  /** Distinct catalogued property ids that held true at least once. */
  ids_true: number;
  /** Distinct schedule fingerprints seen. */
  schedules: number;
}

/** `GET /api/runs/{id}/coverage`: the series, thinned by the server (`downsampled`) when it was very long. */
export interface Coverage {
  run_id: string;
  trials: number;
  downsampled: boolean;
  points: CoveragePoint[];
}

/** The message that the server sends when a run ends, when the operator set one. */
export interface WebhookOn {
  readonly on: true;
  /** The scheme and the host only. */
  readonly to: string;
  /** `failed` or `all`. */
  readonly runs: string;
  readonly waiting: number;
  readonly sent: number;
  readonly failed: number;
  readonly dropped: number;
  readonly last_sent_at: number | null;
  readonly failures: readonly { readonly run_id: string; readonly at: number; readonly reason: string; readonly attempts: number }[];
}

export type WebhookStatus = { readonly on: false } | WebhookOn;
