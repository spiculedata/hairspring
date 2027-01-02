/**
 * What a trial of several services keeps of its events and of the faults that were planned for it: `guest.events` and `guest.faults`
 * of a trial. Times are guest time in nanoseconds since the test started. All names and details are untrusted text.
 */
export interface TrialEvent {
  readonly seq: number;
  readonly at_ns: number;
  /** The guest's own word; one this page does not know is shown as it is. */
  readonly kind: string;
  readonly service?: string;
  readonly network?: string;
  /** The planned fault it belongs to; `detail` then starts with `on:`, `off:` or `skip:`. */
  readonly fault?: number;
  readonly detail?: string;
}

export interface TrialEvents {
  readonly list: readonly TrialEvent[];
  /** How many more there were. */
  readonly lost: number;
}

export interface PlannedFault {
  readonly number: number;
  readonly kind: string;
  /** Absent for a fault of the whole machine and for a partition. */
  readonly service?: string;
  readonly network?: string;
  /** The services on each side of a partition. */
  readonly groups?: readonly [readonly string[], readonly string[]];
  /** How strong it is, in a unit of its kind: microseconds for a delay, packets in a thousand for a loss, milliseconds for a clock (below 0 for back). */
  readonly amount?: number;
  readonly start_ns: number;
  readonly length_ns: number;
}

export interface PlannedSeeds {
  /** The seed that the first trial started with. */
  readonly first: string;
  /** Those taken after it, in order; `at` is a count of nanoseconds into the time for faults, `-` before it began, or `end` after the test. */
  readonly taken: readonly { readonly seed: string; readonly at: string }[];
}

export interface FaultPlan {
  /** Every planned fault begins and ends in this time. What the guest did can come a little later. */
  readonly window_ns: number;
  /** `asked` when the time for faults waited for the test's first `go`. Absent: it began with the test. */
  readonly start?: string;
  /** For a trial that went on from a point of another: the seeds that the plan was drawn from. */
  readonly seeds?: PlannedSeeds;
  readonly planned: readonly PlannedFault[];
}

const isObject = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const isCount = (v: unknown): v is number => typeof v === 'number' && Number.isInteger(v) && v >= 0;
const isTextOrNone = (v: unknown): boolean => v === undefined || typeof v === 'string';

function isEvent(v: unknown): boolean {
  if (!isObject(v) || !isCount(v.seq) || !isCount(v.at_ns) || typeof v.kind !== 'string') return false;
  return isTextOrNone(v.service) && isTextOrNone(v.network) && isTextOrNone(v.detail) && (v.fault === undefined || isCount(v.fault));
}

export function isTrialEvents(v: unknown): v is TrialEvents {
  return isObject(v) && isCount(v.lost) && Array.isArray(v.list) && v.list.every(isEvent);
}

export function isFaultPlan(v: unknown): v is FaultPlan {
  if (!isObject(v) || !isCount(v.window_ns) || !isTextOrNone(v.start) || !Array.isArray(v.planned)) return false;
  if (v.seeds !== undefined && !isPlannedSeeds(v.seeds)) return false;
  return v.planned.every(isPlannedFault);
}

const isSeed = (v: unknown): boolean => typeof v === 'string' && /^\d{1,20}$/.test(v);

function isPlannedSeeds(v: unknown): boolean {
  if (!isObject(v) || !isSeed(v.first) || !Array.isArray(v.taken)) return false;
  return v.taken.every((t) => isObject(t) && isSeed(t.seed) && typeof t.at === 'string' && /^(-|end|\d{1,20})$/.test(t.at));
}

const isGroup = (v: unknown): boolean => Array.isArray(v) && v.length > 0 && v.every((n) => typeof n === 'string');
const isGroupsOrNone = (v: unknown): boolean => v === undefined || (Array.isArray(v) && v.length === 2 && v.every(isGroup));

function isPlannedFault(f: unknown): boolean {
  if (!isObject(f) || !isCount(f.number) || typeof f.kind !== 'string' || !isCount(f.start_ns) || !isCount(f.length_ns)) return false;
  return isTextOrNone(f.service) && isTextOrNone(f.network) && isGroupsOrNone(f.groups) && (f.amount === undefined || Number.isInteger(f.amount));
}
