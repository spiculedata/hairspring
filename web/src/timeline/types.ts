/**
 * What a trial of several services keeps of its events and of the faults its seed planned: `guest.events`, `guest.faults` and
 * `guest.ends` of a trial. Times are guest time in nanoseconds since the test started. All names and details are untrusted text.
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
  readonly service: string;
  readonly network?: string;
  readonly start_ns: number;
  readonly length_ns: number;
}

export interface FaultPlan {
  readonly window_ns: number;
  readonly planned: readonly PlannedFault[];
}

/** How a service ended before the machine stopped. A service that is not listed is not known to have ended. */
export type ServiceEnd = { readonly name: string } & ({ readonly code: number } | { readonly signal: number });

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
  if (!isObject(v) || !isCount(v.window_ns) || !Array.isArray(v.planned)) return false;
  return v.planned.every(
    (f) => isObject(f) && isCount(f.number) && typeof f.kind === 'string' && typeof f.service === 'string' && isTextOrNone(f.network) && isCount(f.start_ns) && isCount(f.length_ns),
  );
}

export function isServiceEnds(v: unknown): v is readonly ServiceEnd[] {
  return Array.isArray(v) && v.every((e) => isObject(e) && typeof e.name === 'string' && (Number.isInteger(e.code) || Number.isInteger(e.signal)));
}
