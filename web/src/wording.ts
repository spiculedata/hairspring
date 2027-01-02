/**
 * Every fixed phrase the explorer UI generates itself, in one place (plan 5.7 rule 5).
 *
 * Most wording is the server's: the headline, claim sentence, chips, notes and the UNMET text arrive ready-made and are
 * shown as sent. What lives here is only what the browser has to say on its own: labels, the rate cell built from the
 * server's numbers, and the empty states. The words "found", "discovered", "unassisted" and "flaky" are never
 * generated, and a test fails if one is written into this file or a component.
 */
import { lowerPct, nearestPct, upperPct } from './percent';
import { STRIP_CODES, type CodeCounts, type StripCode } from './seeds/strip';
import type { TrialClass, TrialRow } from './trial/types';
import type { PropertyStatus, RateBasis, RateCellData, RunCompletion } from './types';

const THOUSANDS = /\B(?=(\d{3})+(?!\d))/g;

/** `4790` as `4,790`; locale-independent so a page reads the same everywhere. */
export function formatCount(n: number): string {
  return Math.round(n).toString().replace(THOUSANDS, ',');
}

/** A point estimate in 0..1 as a percentage, rounded to nearest. Bounds use `lowerPct` and `upperPct` (percent.ts). */
export const formatPct = nearestPct;

export function plural(n: number, one: string, many: string): string {
  return `${formatCount(n)} ${n === 1 ? one : many}`;
}

/** A count with no thousands separators, matching the server's rate text. */
function plainCount(n: number): string {
  return Math.round(n).toString();
}

function plainPlural(n: number, one: string, many: string): string {
  return `${plainCount(n)} ${n === 1 ? one : many}`;
}

function eventsPhrase(basis: RateBasis, k: number): string {
  switch (basis.replace(/_/g, '').toLowerCase()) {
    case 'trialsfalse':
      return plainPlural(k, 'failure', 'failures');
    case 'trialstrue':
      return plainPlural(k, 'trial where it held', 'trials where it held');
    case 'trialshit':
      return plainPlural(k, 'trial that reached it', 'trials that reached it');
    default:
      return plainPlural(k, 'event', 'events');
  }
}

/** In place of the property table and its filters, when the run has no property at all. */
export const NO_FIGURES_YET = 'No property figures are stored yet. They are written when the run finishes.';
export const NO_FIGURES = 'No property figures are stored for this run.';
export const NOTHING_REPORTED = 'No trial of this run reported a property. A program reports them through one of the guest SDKs.';
export const UNRATED_TEXT = 'unrated (0 rated trials)';
export const NOT_A_RATE_TEXT = 'not a rate (stopped at first failure)';
const SEP = ' · ';
/** The smallest n at which "about 3/n" is shown as a note beside the exact bound. */
const THREE_OVER_N_NOTE_FROM = 30;

/**
 * A rate as text. A rate is always `k/n` with its interval, never a bare percentage; nothing rated is "unrated", never
 * 0%; a run that stopped at its first failure has counts and no rate at all.
 */
export function rateText(cell: RateCellData): string {
  switch (cell.kind) {
    case 'unrated':
      return UNRATED_TEXT;
    case 'not_a_rate':
      return `${NOT_A_RATE_TEXT}${SEP}${eventsPhrase(cell.basis, cell.k)} in ${plainPlural(cell.n, 'rated trial', 'rated trials')}`;
    case 'zero_events': {
      // The server's wording (hairspring-props honesty.rs): the bound is exact, and 3/n is only a note from 30 trials.
      const n = plainCount(cell.n);
      const note = cell.n >= THREE_OVER_N_NOTE_FROM ? `; about 3/${n}` : '';
      return `0/${n}, exact one-sided 95% upper bound ${upperPct(cell.upper_bound)} (binomial, 0 of ${n})${note}`;
    }
    case 'rate':
      if (cell.n === 0) return UNRATED_TEXT;
      return `${plainCount(cell.k)}/${plainCount(cell.n)}${SEP}${nearestPct(cell.point)}${SEP}[${lowerPct(cell.lower)}–${upperPct(cell.upper)}]`;
  }
}

export interface RateParts {
  /** The counts, short enough for one line: `k/n`, or the raw counts when there is no rate. Never clipped. */
  readonly figure: string;
  /** Everything that qualifies the figure (interval, bound, why there is no rate). May be long, so it may be clamped. */
  readonly qualifier: string | undefined;
}

/** `rateText` split so the layout can keep the figure readable and clamp only the qualifier. */
export function rateParts(cell: RateCellData): RateParts {
  switch (cell.kind) {
    case 'unrated':
      return { figure: UNRATED_TEXT, qualifier: undefined };
    case 'not_a_rate':
      return {
        figure: `${eventsPhrase(cell.basis, cell.k)} in ${plainPlural(cell.n, 'rated trial', 'rated trials')}`,
        qualifier: NOT_A_RATE_TEXT,
      };
    case 'zero_events': {
      const n = plainCount(cell.n);
      const note = cell.n >= THREE_OVER_N_NOTE_FROM ? `; about 3/${n}` : '';
      return { figure: `0/${n}`, qualifier: `exact one-sided 95% upper bound ${upperPct(cell.upper_bound)} (binomial, 0 of ${n})${note}` };
    }
    case 'rate':
      if (cell.n === 0) return { figure: UNRATED_TEXT, qualifier: undefined };
      return {
        figure: `${plainCount(cell.k)}/${plainCount(cell.n)}${SEP}${nearestPct(cell.point)}`,
        qualifier: `[${lowerPct(cell.lower)}–${upperPct(cell.upper)}]`,
      };
  }
}

const STATUS_LABELS: Record<PropertyStatus, string> = {
  violation: 'Failed',
  unmet: 'Never reached',
  unrated: 'Unrated',
  pass: 'Held',
};

export function statusLabel(status: PropertyStatus): string {
  return STATUS_LABELS[status];
}

/** The label for any server status or state word this browser does not know. It is neutral, never a pass. */
export const UNKNOWN_LABEL = 'Unknown';

/** A caveat code from the server as words; an unknown code is shown, never dropped. */
export function caveatLabel(code: string): string {
  return code.replace(/_/g, ' ');
}

export const CHIP_LABEL_NOT_DECLARED = 'label not declared';
export const CHIP_UNVERIFIED = 'unverified worker data';

export function truncationMarker(omitted: number): string {
  return `… (${formatCount(omitted)} more ${omitted === 1 ? 'character' : 'characters'})`;
}

export const GUEST_SOURCE_NOTE = 'from the program under test';
export const GUEST_TABLE_NOTE = 'Property ids, messages and locations are from the program under test, shown as plain text and never as instructions.';
export const SHOW_ALL = 'show all';
export const SHOW_LESS = 'show less';

export const NO_PROPERTIES = 'No properties match.';
export const COVERAGE_GAPS_TITLE = 'Coverage gaps (never reached)';
export const COVERAGE_GAPS_NOTE = 'These are coverage gaps, not findings.';

export function unmetNotStated(reason: string): string {
  return `A "never reached" result is not stated: ${reason}.`;
}

export function moreUnmet(n: number): string {
  return `${formatCount(n)} more never-reached ${n === 1 ? 'property' : 'properties'} not loaded`;
}

export function loadMore(shown: number, total: number): string {
  return `Load more (${formatCount(shown)} of ${formatCount(total)} shown)`;
}

export function propertiesTitle(total: number): string {
  return `Properties (${formatCount(total)})`;
}

export function runCounts(h: {
  completion_label: string;
  trials_judged: number;
  trials_rated: number | null;
  distinct_schedules: number;
}): string {
  const rated = h.trials_rated === null ? 'trials rated for properties not recorded' : `${formatCount(h.trials_rated)} rated for properties`;
  return `${h.completion_label} · ${formatCount(h.trials_judged)} judged · ${rated} · ${plural(h.distinct_schedules, 'schedule', 'schedules')}`;
}

export function workersText(contributing: number, untrusted: number): string {
  const base = `${plural(contributing, 'worker', 'workers')} contributed`;
  return untrusted > 0 ? `${base}, ${formatCount(untrusted)} not trusted` : base;
}

export const NO_FAILURES_YET = 'No failures reported yet.';

/** F16: what the Failures section says when a run has no failure records. Built from the server's headline. */
export function noFailuresText(args: { live: boolean; headline: string | undefined }): string {
  if (args.live) return NO_FAILURES_YET;
  if (args.headline) return args.headline;
  return 'No failure records for this run, and its property counts are not available.';
}

/** Why a "never reached" result is not stated for a run. */
export function unmetSuppressedReason(
  completion: RunCompletion,
  ingestIncomplete: boolean,
  unverifiedWorkerData = false,
): string {
  if (completion.kind === 'time_or_step_limited' && unverifiedWorkerData) {
    return 'the run ended on a limit reported by unverified worker data';
  }
  if (completion.kind === 'stopped_at_first_failure') return 'the run stopped at its first failure, which fixed how many trials ran';
  if (completion.kind === 'running') return 'the run has not finished';
  if (completion.kind === 'aborted') return 'the run ended in an error or was cancelled';
  if (completion.kind === 'rows_refused') return 'some trials were not stored as sent, so the trial data is incomplete';
  if (completion.kind === 'ended_early' || completion.kind === 'digest_allowance_used_up' || ingestIncomplete) return "the run's trial data is incomplete";
  return 'no trial could claim it';
}

export function excludedText(e: { degraded: number; perturbing: number; inconclusive: number; report_missing: number }): string | undefined {
  const parts = [
    e.degraded > 0 ? `${formatCount(e.degraded)} degraded` : undefined,
    e.perturbing > 0 ? `${formatCount(e.perturbing)} perturbing (eval lines perturb the schedule; excluded from tier claims)` : undefined,
    e.inconclusive > 0 ? `${formatCount(e.inconclusive)} inconclusive` : undefined,
    e.report_missing > 0 ? `${formatCount(e.report_missing)} unreported` : undefined,
  ].filter((p): p is string => p !== undefined);
  return parts.length === 0 ? undefined : `Excluded from every rate: ${parts.join(', ')}.`;
}


// ---- Replay of a bundle ----

/** What one replay of a stored bundle says. It is one more run of the same steps, so it never says "confirmed". */
export const REPLAY_FAILED_AGAIN = 'Failed again on replay';
export const REPLAY_DID_NOT_FAIL = 'Did not fail on replay';
export const REPLAY_FAILED_OTHERWISE = 'Failed in another way';
export const REPLAY_NO_ANSWER = 'No answer';
export const REPLAY_NO_ANSWER_CAVEAT = 'This replay says nothing about the failure: not that it is still there, and not that it is fixed.';
export const REPLAY_OTHERWISE_CAVEAT = 'The steps failed again, but not as recorded. This is not the recorded failure, and it does not show that the recorded one is fixed.';

export const REPLAY_CAVEAT =
  'A replay runs the stored steps once more on this server. It shows whether this bundle fails here, now. One replay is not a confirmation, and it does not show how often the failure occurs or that it is fixed.';

// ---- Failure page (one trial) ----

const VERDICT_LABELS: Record<string, string> = {
  pass: 'did not fail',
  violation: 'failed',
  inconclusive: 'was inconclusive',
  cut: 'was cut short by the run\'s limit and did not run',
  unusable: 'was unusable',
  infra: 'hit an infrastructure error',
};

/** "Failed in seed S" is an observation about one seed; it is not a rate and it does not say "reproduced". */
export function trialTitle(verdict: string, seed: string): string {
  const label = VERDICT_LABELS[verdict];
  return label === undefined ? `Seed ${seed}: ${verdict}` : `Seed ${seed} ${label}`;
}

export function failedInSeed(seed: string): string {
  return `failed in seed ${seed}`;
}

export const PER_THREAD_NOTE =
  "Ordinals are per thread: each is a count of that thread's own evaluations. No order across threads is recorded, and lanes are not aligned in time.";
export const LANE_SCALE_NOTE = "Each lane is drawn to its own thread's evaluation count; a longer lane does not mean more time.";
export const PERTURBING_NOTE = 'eval lines perturb the schedule; this trial is excluded from tier claims';

export function witnessText(ord: number, ordinal: string, evals: number | undefined): string {
  const of = evals === undefined ? '' : ` of the ${formatCount(evals)} that thread made`;
  return `evaluation number ${formatCount(ord)} (its ${ordinal})${of}`;
}

export const WITNESS_VALUES_NOTE = 'as the program recorded them with that evaluation';

export const STOPPED_TRIAL_NOTE =
  'This run stopped at its first failure. One failing seed says that seed failed; it is not a rate and does not say how often this property fails.';
export const NOT_REPLAYED_NOTE =
  'This page does not re-run anything. It shows what the worker recorded for this one seed. Replay on the failure page re-runs a stored bundle and reports only whether that bundle still fails.';

/** What a trial page without a detail record cannot show, and why. */
export function missingDetailText(t: { report_missing: boolean; kept: string; verdict: string }): string {
  if (t.report_missing) return 'The program sent no property report in this trial, so there are no properties, threads or processes to show.';
  const lead = 'The properties, threads and processes of this trial were not kept';
  if (t.kept === 'dropped_cap') return `${lead}: the run had used up its space.`;
  // Said of a failed trial, the rule would contradict the page: a backend with no property reports keeps none for it either.
  if (t.verdict === 'violation') return 'There are no properties, threads or processes on record for this trial.';
  return `${lead}. They are kept for failing, degraded, early and sampled trials.`;
}
export const LABEL_LEAD = 'No label was declared for this run.';
export const DETAIL_TRUNCATED_NOTE = 'The property list was too large to keep and is left out; processes, threads and health are shown.';
export const RAW_EVENTS_NOTE = 'Raw event lines are not stored. The counts and witnesses on this page are what the worker folded from them.';
export const NO_SCHEDULE_NOTE = 'No scheduler summary was kept for this trial; the figures below come from its row.';
export const NO_FAILING_PROPERTY = 'No kept property failed in this trial.';

export function outputOmitted(bytes: number): string {
  return `${formatCount(bytes)} ${bytes === 1 ? 'byte' : 'bytes'} cut from the middle of the stream; its start and end were kept`;
}

export function matchText(count: number): string {
  if (count === 0) return 'No matching lines';
  return `${count} matching ${count === 1 ? 'line' : 'lines'}`;
}

export const TEST_SERVICE = 'Test service';
export const OUTPUT_LOST = 'Some of this output was or may have been lost before it was recorded. How much is not known.';
export const LOG_CUT_AFTER = 'It was longer than what is kept. Of what came after, only violations and properties were kept, as far as they fitted.';
export const OUTPUT_HOW = 'How this output is kept and numbered';
export const OUTPUT_ORDER_NOTE =
  'Line numbers count the kept lines of this stream from 1. Lines are in the order they were recorded; no time order between stdout and stderr, or between threads that write to one, is recorded.';

export function lineNotKept(line: number): string {
  return `The kept output of this stream has no line ${formatCount(line)}.`;
}

export function outputTrimmed(chars: number, lines: number, later = 0): string {
  const parts = [
    chars > 0 ? `${formatCount(chars)} earlier ${chars === 1 ? 'character' : 'characters'}` : undefined,
    lines > 0 ? `${formatCount(lines)} earlier ${lines === 1 ? 'line' : 'lines'}` : undefined,
    later > 0 ? `${formatCount(later)} later ${later === 1 ? 'line' : 'lines'}` : undefined,
  ].filter((p): p is string => p !== undefined);
  return `… ${parts.join(' and ')} not shown here; download the stream for the whole kept tail`;
}

export function seenInInconclusive(n: number): string {
  return `failure seen in ${plural(n, 'inconclusive trial', 'inconclusive trials')}`;
}

// ---- Seed explorer (plan 5.3) ----

const CLASS_LABELS: Record<TrialClass, string> = {
  pass: 'did not fail',
  violation: 'failed',
  inconclusive: 'inconclusive',
  unusable: 'unusable',
  infra: 'infrastructure error',
  excluded: 'did not fail (not counted in a rate)',
};

/** A non-colour cue for each class, repeated beside its words. */
const CLASS_MARKS: Record<TrialClass, string> = { pass: '–', violation: '✕', inconclusive: '?', unusable: '⊘', infra: '!', excluded: '◌' };

export const classLabel = (c: TrialClass): string => CLASS_LABELS[c];

/** A verdict filter option in the table's vocabulary. The option's value stays the server's word. */
export function verdictFilterLabel(verdict: string): string {
  if (verdict === 'violation') return CLASS_LABELS.violation;
  if (verdict === 'pass') return CLASS_LABELS.pass;
  if (verdict === 'cut') return 'cut short';
  return verdict === 'infra' ? CLASS_LABELS.infra : verdict;
}
export const classMark = (c: TrialClass): string => CLASS_MARKS[c];

const CODE_CLASSES: Record<StripCode, TrialClass | undefined> = {
  p: 'pass',
  v: 'violation',
  i: 'inconclusive',
  u: 'unusable',
  x: 'infra',
  e: 'excluded',
  '-': undefined,
};
const NO_ROW_LABEL = 'no stored row';

export function codeLabel(code: StripCode): string {
  const c = CODE_CLASSES[code];
  return c === undefined ? NO_ROW_LABEL : classLabel(c);
}

export function codeMark(code: StripCode): string {
  const c = CODE_CLASSES[code];
  return c === undefined ? '·' : classMark(c);
}

/** Why a trial the engine judged a pass is left out of every rate. */
function excludedWhy(t: { degraded: boolean; report_missing: boolean }): string {
  // A program that sends no report has nothing that could be damaged, whatever else the trial is marked with.
  if (t.report_missing) return 'no report';
  if (t.degraded) return 'degraded';
  return 'not rated';
}

/** The verdict cell: the class in words with its mark, why a pass is in no rate, and whether the trial is perturbing. */
export function verdictCellText(t: TrialRow): string {
  // The table has a narrow column: the reason stands where the strip has "not counted in a rate", and the tooltip says both.
  const label = t.class === 'excluded' ? `did not fail (${excludedWhy(t)})` : classLabel(t.class);
  return `${classMark(t.class)} ${label}${t.perturbing ? ' · perturbing' : ''}`;
}

/** What the engine called the trial, for a tooltip: an excluded trial was judged a pass and is not counted as one. */
export function verdictTitle(t: TrialRow): string {
  return t.class === 'excluded' ? 'Judged a pass by the engine, but left out of every rate' : `Verdict: ${t.verdict}`;
}

export function keptText(kept: string): string {
  switch (kept) {
    case 'kept':
      return 'yes';
    case 'none':
      return 'no';
    case 'dropped_cap':
      return 'dropped (size cap)';
    default:
      return 'unknown';
  }
}

export const NO_VALUE = '–';

export function moreFailing(extra: number): string {
  return `+${formatCount(extra)} more`;
}

export function stripBinText(start: number, end: number, counts: CodeCounts): string {
  const parts = STRIP_CODES.filter((c) => counts[c] > 0).map((c) => `${formatCount(counts[c])} ${codeLabel(c)}`);
  const where = end - start === 1 ? `Trial ${formatCount(start)}` : `Trials ${formatCount(start)} to ${formatCount(end - 1)}`;
  return `${where}: ${parts.join(', ')}`;
}

export function stripSummary(counts: CodeCounts): string {
  const total = STRIP_CODES.reduce((sum, c) => sum + counts[c], 0);
  const parts = STRIP_CODES.filter((c) => counts[c] > 0).map((c) => `${formatCount(counts[c])} ${codeLabel(c)}`);
  return parts.length === 0 ? `${formatCount(total)} judged` : `${formatCount(total)} judged: ${parts.join(', ')}`;
}

/** The server's words for how a run ended, or that it has not, said as such: "complete" alone tells a reader nothing. */
export const howItEnded = (label: string): string => `How the run ended: ${label}.`;

export const STRIP_TITLE = 'Judged trials';
export const STRIP_NOTE =
  'One mark per judged trial, in judging order. When there is no room for that, a mark stands for a group of trials: a thin upright says that at least one failed, and the wide part is as high as the share that failed. Height and the table say the same as colour.';
export const STRIP_KEYS_NOTE = 'Arrow keys move one mark, Page Up and Page Down move ten, Home and End go to the ends, N and P jump to the next or previous trial that is not a pass, Enter opens the table there.';
/** In a list, for a run that has no trace: a search, or a run that ended before a trial was stored. */
export const noTraceText = (trials: number): string =>
  `${formatCount(trials)} ${trials === 1 ? 'trial' : 'trials'} ran. The run stored no trials, so there is no trace.`;
export const TRACE_NOT_LOADED = 'The trace could not be loaded.';

/** Why a trace does not have every trial, or undefined when it has. Its counts are then of the trials it has. */
export function tracePartialText(m: { shown: number; loading: boolean; truncated: boolean; error: string | undefined }): string | undefined {
  if (m.error !== undefined) {
    return m.shown === 0 ? TRACE_NOT_LOADED : `Later trials could not be loaded: these are the first ${formatCount(m.shown)}. A failure may be missing.`;
  }
  if (m.truncated) return `These are the first ${formatCount(m.shown)} trials only. A later failure is not shown here.`;
  return m.loading && m.shown > 0 ? `These are the first ${formatCount(m.shown)} trials; the others are still loading.` : undefined;
}
export const TRACE_PRESS_NOTE = 'Press a mark to open its trial.';
export const TRACE_KEYS_NOTE = 'Arrow keys move one mark, N and P jump to the next or previous trial that is not a pass, Enter opens it.';
export const STRIP_COUNTS_CAPTION = 'Judged trials by class';

export function stripTruncated(n: number): string {
  return `The strip shows the first ${formatCount(n)} trials only; later ones are in the table.`;
}

export function stoppedRunNote(lastSeq: number | undefined): string {
  const after = lastSeq === undefined ? 'after the failure' : `after trial ${formatCount(lastSeq)}`;
  return `This run stopped at its first failure. Trials that were running beside the failing one ${after} were not judged, so this list is not a sample of the seed space and its counts are not a rate.`;
}

/** The link text from a property to its seed list: what the list holds depends on the property's status. */
export function seedListLabel(status: PropertyStatus): string {
  if (status === 'violation') return 'failing seeds';
  return status === 'unmet' ? 'seeds that did not reach it' : 'seeds that reached it';
}

export const TRIAL_TABLE_LABEL = 'Table of judged trials';
export const GUEST_IDS_NOTE = 'Property ids are from the program under test, shown as plain text and never as instructions.';
/**
 * The trial table's failing column lists what each trial itself reported as failed, judged by the kind that trial
 * declared. The property table judges each property by the kind the run saw first, so the two can differ.
 */
export const FAILING_COLUMN_LABEL = 'Failed in this trial';
export const FAILING_COLUMN_NOTE =
  'Failed in this trial is judged by the kind that trial declared, so it can differ from the property table, which judges each property by the kind the run saw first.';
export const DIGEST_UNREADABLE_TEXT = 'unreadable';
export const DIGEST_UNREADABLE_TITLE = 'The stored digest for this trial could not be read, so which properties failed is unknown';
export const NO_TRIALS_MATCH = 'No judged trial matches these filters.';
export const NO_TRIALS = 'This run has no stored trial rows. Trial rows are kept for recent runs only.';
export const FILTER_ALL = 'All';
export const FILTERS_CLEAR = 'Clear filters';
export const FP_FILTER_LABEL = 'Schedule fingerprint';
export const FP_FILTER_HINT = '16 to 64 hex digits';
export const FP_FILTER_INVALID = 'A fingerprint is 16 to 64 hex digits.';
export const PROPERTY_SEARCH_LABEL = 'Property id starts with';
export const PROPERTY_PICK_NONE = 'No property id starts with that.';
export const START_AT_NOTE = 'Earlier trials are not shown.';
export const BACK_TO_START = 'Show from the first trial';
export const LOADING_TRIALS = 'Loading trials…';
export const SCROLL_HINT_SEEDS = 'Scroll sideways to see every column.';

export function propertyModeLabel(mode: 'fails' | 'hits' | 'misses'): string {
  return mode === 'fails' ? 'failed in' : mode === 'hits' ? 'reached by' : 'not reached by';
}

export function loadMoreTrials(shown: number, total: number | undefined): string {
  return total === undefined ? `Load more (${formatCount(shown)} shown)` : `Load more (${formatCount(shown)} of ${formatCount(total)} shown)`;
}

export function scannedNoMatch(throughSeq: number): string {
  return `No match yet in the trials read so far (up to trial ${formatCount(throughSeq)}). Reading is bounded per request; continue to read further.`;
}

export function continueReading(throughSeq: number): string {
  return `Read further (after trial ${formatCount(throughSeq)})`;
}

export function runningNote(judged: number): string {
  return `The run is still going: ${formatCount(judged)} trials judged so far. The list grows as trials are judged.`;
}
