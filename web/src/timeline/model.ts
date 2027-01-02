/** From the events of a trial to what is drawn: lanes, gaps and quiet times. No words and no React. */
import type { FaultPlan, PlannedFault, TrialEvent, TrialEvents } from './types';

/** The one kind of fault that has no end: the service is not started again. */
const KILL = 'kill';

export type FaultStep = 'begins' | 'ends' | 'skipped';

/** What the event says about the planned fault it names. */
export function stepOf(e: TrialEvent): FaultStep | undefined {
  if (e.fault === undefined) return undefined;
  if (e.detail?.startsWith('off:')) return 'ends';
  return e.detail?.startsWith('skip:') ? 'skipped' : 'begins';
}

/** A fault as it was carried out. */
export interface FaultSpan {
  readonly number: number;
  /** From the plan, or the word of its first event. */
  readonly kind: string;
  /** Absent for a fault of the whole machine and for a partition. */
  readonly service?: string;
  readonly network?: string;
  /** Of a partition, when its plan was kept. */
  readonly groups?: PlannedFault['groups'];
  /** On a service's lane: which of the two groups it is in. */
  readonly group?: 1 | 2;
  readonly from: number;
  /** Undefined while no event says that it ended. */
  readonly to?: number;
}

/** From when on a service had ended by itself, and until it was started again. */
export interface Away {
  readonly from: number;
  readonly to?: number;
}

export interface Lane {
  readonly service: string;
  readonly faults: readonly FaultSpan[];
  readonly away: readonly Away[];
}

export interface Timeline {
  readonly lanes: readonly Lane[];
  /** The faults of the whole machine, and a partition whose groups are not known. */
  readonly machine: readonly FaultSpan[];
  /** The time of the last event, up to which anything is known. */
  readonly last: number;
  /** Where the drawing ends. */
  readonly end: number;
  readonly quiet: readonly Away[];
  readonly carriedOut: number;
  /** The plan's size; undefined when no plan was kept. */
  readonly planned?: number;
}

function spansOf(events: readonly TrialEvent[], plan: FaultPlan | undefined): FaultSpan[] {
  const plans = new Map(plan?.planned.map((f) => [f.number, f]));
  const spans = new Map<number, FaultSpan>();
  for (const e of events) {
    const step = stepOf(e);
    if (e.fault === undefined) continue;
    const held = spans.get(e.fault);
    if (step === 'begins' && held === undefined) {
      const planned = plans.get(e.fault);
      spans.set(e.fault, { number: e.fault, kind: planned?.kind ?? e.kind, service: e.service, network: e.network, groups: planned?.groups, from: e.at_ns });
    }
    if (step === 'ends' && held !== undefined && held.to === undefined) spans.set(e.fault, { ...held, to: e.at_ns });
  }
  return [...spans.values()];
}

/** The fault as it is on the lane of `service`, if it is. */
function onLane(s: FaultSpan, service: string): FaultSpan[] {
  if (s.service === service) return [s];
  const at = s.groups?.findIndex((g) => g.includes(service)) ?? -1;
  return at < 0 ? [] : [{ ...s, group: at === 0 ? 1 : 2 }];
}

/** The times between an event that `opens` and the next that `closes`. */
function between(events: readonly TrialEvent[], opens: (e: TrialEvent) => boolean, closes: (e: TrialEvent) => boolean): Away[] {
  const times: Away[] = [];
  let from: number | undefined;
  for (const e of events) {
    if (from === undefined && opens(e)) from = e.at_ns;
    else if (from !== undefined && closes(e)) {
      times.push({ from, to: e.at_ns });
      from = undefined;
    }
  }
  return from === undefined ? times : [...times, { from }];
}

/** The test service is the one whose start is the first event, so it comes first; then the services with output of their own, then any other. */
function servicesOf(events: readonly TrialEvent[], plan: FaultPlan | undefined, known: readonly string[]): string[] {
  const [first] = events;
  const test = first?.kind === 'start' && first.service !== undefined ? [first.service] : [];
  const named = events.flatMap((e) => (e.service === undefined ? [] : [e.service]));
  return [...new Set([...test, ...known, ...named, ...(plan?.planned.flatMap((f) => (f.service === undefined ? (f.groups?.flat() ?? []) : [f.service])) ?? [])])];
}

export function timelineOf(events: TrialEvents, plan: FaultPlan | undefined, known: readonly string[]): Timeline {
  const { list } = events;
  const last = list.reduce((most, e) => Math.max(most, e.at_ns), 0);
  const spans = spansOf(list, plan);
  const lanes = servicesOf(list, plan, known).map((service) => {
    const own = list.filter((e) => e.service === service);
    return {
      service,
      faults: spans.flatMap((s) => onLane(s, service)),
      away: between(own, (e) => e.kind === 'end', (e) => e.kind === 'start'),
    };
  });
  return {
    lanes,
    machine: spans.filter((s) => s.service === undefined && s.groups === undefined),
    last,
    end: Math.max(last, 1),
    quiet: between(list, (e) => e.kind === 'quiet' || e.kind === 'over', (e) => e.kind === 'go'),
    carriedOut: new Set(list.filter((e) => stepOf(e) === 'begins').map((e) => e.fault)).size,
    planned: plan?.planned.length,
  };
}

/** The faults that no event ends, the kills, which have no end, and the time from the end of the last fault to the last event. */
export function atTheEnd(t: Timeline): { readonly active: readonly FaultSpan[]; readonly killed: readonly FaultSpan[]; readonly since?: number } {
  // A partition is on several lanes and is still one fault.
  const all = [...new Map([...t.lanes.flatMap((l) => l.faults), ...t.machine].map((f) => [f.number, f])).values()];
  const ended = all.flatMap((f) => (f.to === undefined ? [] : [f.to]));
  const open = all.filter((f) => f.to === undefined);
  return { active: open.filter((f) => f.kind !== KILL), killed: open.filter((f) => f.kind === KILL), since: ended.length === 0 ? undefined : t.last - Math.max(...ended) };
}

/** Whether the trial can be run again without its faults: its seed alone is not the trial when it went on from a point of another. */
export const canLeaveOut = (plan: FaultPlan | undefined): boolean => plan !== undefined && plan.planned.length > 0 && plan.seeds === undefined;

const isAsk = (e: TrialEvent): boolean => e.kind === 'go' || e.kind === 'quiet';

/** Whether faults waited for the test and it never asked for them. Not known, so false, when events are missing. */
export function neverAsked(plan: FaultPlan | undefined, events: TrialEvents | undefined): boolean {
  return plan?.start === 'asked' && events !== undefined && events.lost === 0 && !events.list.some((e) => e.kind === 'go');
}

/** The times in which the test wanted no faults, after they had begun. */
export function quietTimes(events: TrialEvents | undefined): readonly Away[] {
  const asks = (events?.list ?? []).filter(isAsk);
  return asks.flatMap((e, i) => (e.kind === 'quiet' && i > 0 ? [{ from: e.at_ns, to: asks[i + 1]?.at_ns }] : []));
}

/**
 * `unkept` and `lost`: not known, as no events or not all were kept. `unmet`: all were kept and none is of this fault. `unasked`: the
 * test never asked for faults. `early`: over, because the test asked for quiet.
 */
export type Became =
  | { readonly kind: 'over' | 'early'; readonly at: number }
  | { readonly kind: 'unkept' | 'skipped' | 'lost' | 'unmet' | 'unasked' | 'killed' | 'on' };

export function becameOf(fault: PlannedFault, events: TrialEvents | undefined, plan?: FaultPlan): Became {
  if (events === undefined) return { kind: 'unkept' };
  if (neverAsked(plan, events)) return { kind: 'unasked' };
  const own = events.list.filter((e) => e.fault === fault.number);
  if (own.some((e) => stepOf(e) === 'skipped')) return { kind: 'skipped' };
  const end = own.find((e) => stepOf(e) === 'ends');
  if (end !== undefined) {
    const inQuiet = events.list.filter((e) => isAsk(e) && e.seq < end.seq).at(-1)?.kind === 'quiet';
    return { kind: inQuiet ? 'early' : 'over', at: end.at_ns };
  }
  if (events.lost > 0) return { kind: 'lost' };
  if (own.length === 0) return { kind: 'unmet' };
  return { kind: fault.kind === KILL ? 'killed' : 'on' };
}

/** The services whose last word is that they ended by themselves, each with its exit code when the event has one. */
export function ownEnds(events: TrialEvents): ReadonlyMap<string, string | undefined> {
  const ends = new Map<string, string | undefined>();
  for (const e of events.list) {
    if (e.service === undefined) continue;
    if (e.kind === 'end') ends.set(e.service, /^-?\d{1,10}$/.test(e.detail ?? '') ? e.detail : undefined);
    else if (e.kind === 'start') ends.delete(e.service);
  }
  return ends;
}

const NS_PER_S = 1e9;
const MAX_TICKS = 8;

/** Round steps along the axis, in nanoseconds: at most eight after the zero. */
export function ticksOf(end: number): number[] {
  const rough = end / MAX_TICKS;
  const power = 10 ** Math.floor(Math.log10(rough));
  const step = [1, 2, 5, 10].map((n) => n * power).find((s) => s >= rough) ?? 10 * power;
  return Array.from({ length: Math.floor(end / step) + 1 }, (_, i) => i * step);
}

export const percent = (ns: number, end: number): number => (Math.min(Math.max(ns, 0), end) / end) * 100;

/** Seconds with this many digits, cut and not rounded, as the command line prints them. */
export function seconds(ns: number, digits = 3): string {
  const unit = NS_PER_S / 10 ** digits;
  return `${(Math.floor(ns / unit) / 10 ** digits).toFixed(digits)} s`;
}

export const tickDigits = (step: number): number => Math.min(6, Math.max(0, -Math.floor(Math.log10(step / NS_PER_S) + 1e-9)));
