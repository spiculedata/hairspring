import type { SseEvent } from './sse';
import { formatCount } from './wording';

export type Fact = readonly [label: string, value: string];

export interface EventDescription {
  readonly title: string;
  readonly facts: readonly Fact[];
}

/** Plain labels for the keys the server sends today. A key not listed here is shown as it is, with spaces for underscores. */
const LABELS: Readonly<Record<string, string>> = {
  worker: 'Worker',
  message: 'Message',
  input_id: 'Input id',
  steps: 'Steps',
  trials: 'Trials',
  state: 'State',
  distinct_schedules: 'Distinct schedules',
  inconclusive: 'Inconclusive trials',
};

const capitalise = (s: string): string => (s === '' ? s : s[0].toUpperCase() + s.slice(1));

function valueText(v: unknown): string {
  if (typeof v === 'number') return Number.isInteger(v) ? formatCount(v) : String(v);
  if (typeof v === 'boolean') return v ? 'yes' : 'no';
  return typeof v === 'string' ? v : JSON.stringify(v);
}

function parseObject(data: string): Record<string, unknown> | undefined {
  try {
    const v: unknown = JSON.parse(data);
    return typeof v === 'object' && v !== null && !Array.isArray(v) ? (v as Record<string, unknown>) : undefined;
  } catch {
    return undefined;
  }
}

/** One activity event as a title and labelled facts. Nothing is dropped: an unknown key or non-JSON data is still shown. */
export function describeEvent(e: SseEvent): EventDescription {
  const title = capitalise(e.event);
  const fields = parseObject(e.data);
  if (fields === undefined) return { title, facts: e.data === '' ? [] : [['Data', valueText(e.data)]] };
  const facts = Object.entries(fields).map(([key, v]): Fact => [LABELS[key] ?? key.replace(/_/g, ' '), valueText(v)]);
  return { title, facts };
}

export interface RunActivity {
  /** The latest few hundred events. */
  readonly lines: readonly SseEvent[];
  /** What the run last said it was doing, until a trial is counted. Text from a worker. */
  readonly setUp?: string;
  /** The id of the input the run executes, for a backend that gives one. */
  readonly inputId?: string;
  /** How many times the run was started: more than once when its worker was lost or its server stopped. */
  readonly starts?: number;
}

const MAX_LOG_LINES = 200;
/** The same rule the server keeps ids by. */
const INPUT_ID = /^[A-Za-z0-9_.:-]{1,64}$/;

/** The activity with one more event. What it says about the run is kept apart from the lines, which are only the latest. */
export function withEvent(a: RunActivity, e: SseEvent): RunActivity {
  const lines = [...a.lines, e].slice(-MAX_LOG_LINES);
  // A run can be started again, by another worker and on another input: what the last attempt said no longer holds.
  if (e.event === 'started') return { lines, starts: (a.starts ?? 0) + 1 };
  const fields = e.event === 'progress' ? parseObject(e.data) : undefined;
  if (fields === undefined) return { ...a, lines };
  const { message, trials, input_id: id } = fields;
  return {
    ...a,
    lines,
    setUp: trials === 0 && typeof message === 'string' && message !== '' ? message : undefined,
    inputId: typeof id === 'string' && INPUT_ID.test(id) ? id : a.inputId,
  };
}
