/** One list of what all services of a trial wrote and what happened to them, in the order the record has. No words and no React. */
import type { OutputLine } from '../router';
import { byPoint, type Branch, type BranchPoint } from '../savedPoint/branches';
import type { TrialEvent, TrialEvents } from '../timeline/types';
import type { StreamName } from '../trial/types';
import { quotesIn, serviceIn } from './named';

/** The server's words for a stream's last line when output was lost before it was recorded. */
export const LOST_NOTE = "[... some of this trial's output was lost, here or before ...]";

export interface Service {
  /** 0 is the test service. */
  readonly number: number;
  /** As the guest has it: untrusted. */
  readonly name: string;
  readonly omitted?: Readonly<Record<StreamName, number>>;
  readonly incomplete?: boolean;
}

export interface LineRow {
  readonly type: 'line';
  readonly service: Service;
  readonly stream: StreamName;
  /** Its number in its own stream, from 1, as the address of a line has it. */
  readonly number: number;
  readonly text: string;
  /** Written by the recorder where it left something out, not by the program. */
  readonly isNote: boolean;
}

export type Row = LineRow | { readonly type: 'event'; readonly event: TrialEvent } | { readonly type: 'moment'; readonly point: BranchPoint }
  /** Here the events stop that were kept. */
  | { readonly type: 'lost'; readonly count: number };

const STREAMS: readonly StreamName[] = ['stdout', 'stderr'];
const EVENTS = -1;

/** The number of a stream in an order. */
export const streamNumber = (service: number, stream: StreamName): number => service * STREAMS.length + STREAMS.indexOf(stream);

function splitLines(text: string): string[] {
  const pieces = text.split('\n');
  if (pieces.at(-1) === '') pieces.pop();
  return pieces;
}

function isNote(service: Service, stream: StreamName, text: string): boolean {
  const omitted = service.omitted?.[stream] ?? 0;
  return omitted > 0 && text === `[... ${omitted} bytes omitted ...]`;
}

/**
 * `order` is a list of pairs: a stream and how many of its lines come next, or -1 and how many events. Undefined when it does not have each
 * line and each event once: then nothing says where they belong.
 */
export function rowsOf(order: readonly number[], texts: ReadonlyMap<number, string>, services: readonly Service[], { list: events, lost }: TrialEvents): Row[] | undefined {
  const lines = new Map([...texts].map(([stream, text]) => [stream, splitLines(text)]));
  const next = new Map<number, number>();
  const rows: Row[] = [];
  for (let i = 0; i < order.length; i += 2) {
    const [what, count] = [order[i], order[i + 1]];
    const from = next.get(what) ?? 0;
    next.set(what, from + count);
    if (what === EVENTS) {
      if (from + count > events.length) return undefined;
      rows.push(...events.slice(from, from + count).map((event): Row => ({ type: 'event', event })));
      continue;
    }
    const [own, service, stream] = [lines.get(what), services.find((s) => s.number === Math.floor(what / STREAMS.length)), STREAMS[what % STREAMS.length]];
    if (own === undefined || service === undefined || from + count > own.length) return undefined;
    for (let at = from; at < from + count; at += 1) {
      const text = own[at];
      if (service.incomplete === true && at === own.length - 1 && text === LOST_NOTE) continue;
      rows.push({ type: 'line', service, stream, number: at + 1, text, isNote: isNote(service, stream, text) });
    }
  }
  const isWhole = [...lines].every(([stream, own]) => (next.get(stream) ?? 0) === own.length) && (next.get(EVENTS) ?? 0) === events.length;
  if (!isWhole) return undefined;
  if (lost === 0) return rows;
  const last = events.at(-1);
  const at = rows.findIndex((r) => r.type === 'event' && r.event === last) + 1;
  return [...rows.slice(0, at), { type: 'lost', count: lost }, ...rows.slice(at)];
}

export interface RowFilter {
  readonly service?: Service;
  readonly stream?: StreamName;
  /** Only lines that hold this text, without regard to case. */
  readonly only?: string;
}

export const holds = (row: Row, needle: string): boolean => needle !== '' && row.type === 'line' && row.text.toLowerCase().includes(needle.toLowerCase());

/** An event that is about no service, such as a wrong clock, belongs to all of them. */
export function filterRows(rows: readonly Row[], { service, stream, only = '' }: RowFilter): readonly Row[] {
  return rows.filter((r) => {
    if (r.type === 'moment' || r.type === 'lost') return true;
    if (r.type === 'event') return service === undefined || r.event.service === undefined || r.event.service === service.name;
    return (service === undefined || r.service.number === service.number) && (stream === undefined || r.stream === stream) && (only === '' || holds(r, only));
  });
}

/** The last line that the message of a failure quotes whole, in double quotes. When the message names a service, only a line of that service is meant. */
export function quotedLine(rows: readonly Row[], message: string): LineRow | undefined {
  const quoted = quotesIn(message);
  const named = rows.filter((r): r is LineRow => r.type === 'line' && !r.isNote && quoted.has(r.text.trim()));
  const service = serviceIn(message);
  const own = service === undefined ? named : named.filter((r) => r.service.name === service);
  return own.at(-1);
}

/** The lines between two events, and the moments among them. */
export interface Stretch {
  readonly key: number;
  readonly lines: readonly Exclude<Row, { type: 'event' }>[];
  /** The event that follows. Each line had been written before the machine noted it, which for an end is a little after the end itself. Undefined after the last. */
  readonly next?: TrialEvent;
  readonly before?: number;
  /** Lines of different services, or of a service's two streams: the record does not show which was written first. */
  readonly unordered?: 'services' | 'streams';
}

function unorderedOf(lines: Stretch['lines']): Stretch['unordered'] {
  const own = lines.flatMap((r) => (r.type === 'line' ? [r] : []));
  if (new Set(own.map((r) => r.service.number)).size > 1) return 'services';
  return new Set(own.map((r) => r.stream)).size > 1 ? 'streams' : undefined;
}

export function stretchesOf(rows: readonly Row[]): Stretch[] {
  const stretches: Stretch[] = [];
  let lines: Exclude<Row, { type: 'event' }>[] = [];
  const close = (next?: TrialEvent) => {
    stretches.push({ key: stretches.length, lines, next, before: next?.at_ns, unordered: unorderedOf(lines) });
    lines = [];
  };
  for (const r of rows) {
    if (r.type === 'event') close(r.event);
    else lines.push(r);
  }
  if (lines.length > 0) close();
  return stretches;
}

/** Most rows that are drawn, and most characters in them. */
export const MAX_ROWS = 2000;
export const MAX_CHARS = 128 * 1024;

export const isAt = (row: Row, line: OutputLine | undefined): boolean =>
  line !== undefined && row.type === 'line' && row.service.number === (line.service ?? 0) && row.stream === line.stream && row.number === line.line;

const sizeOf = (r: Row): number => (r.type === 'line' ? r.text.length : 0);

/** The end of the rows within the limits, or the part around `line`. */
export function around(rows: readonly Row[], line: OutputLine | undefined): { readonly rows: readonly Row[]; readonly earlier: number; readonly later: number } {
  const place = line === undefined ? -1 : rows.findIndex((r) => isAt(r, line));
  let [from, to] = place < 0 ? [rows.length, rows.length] : [place, place + 1];
  let chars = place < 0 ? 0 : sizeOf(rows[place]);
  const fits = (r: Row | undefined): r is Row => r !== undefined && to - from < MAX_ROWS && chars + sizeOf(r) <= MAX_CHARS;
  for (let grew = true; grew; ) {
    grew = false;
    for (const isAbove of [true, false]) {
      const r = isAbove ? rows[from - 1] : rows[to];
      if (!fits(r)) continue;
      chars += sizeOf(r);
      if (isAbove) from -= 1;
      else to += 1;
      grew = true;
    }
  }
  return { rows: rows.slice(from, to), earlier: from, later: rows.length - to };
}

/** As the server writes a line of the program: what could change a display is `?`. The list is that of its `is_unsafe_display_char`. */
const UNSAFE = /[\p{Cc}\u061c\u200b-\u200f\u2028\u2029\u202a-\u202e\u2060-\u2069\ufeff]/gu;

export interface Unplaced {
  /** The line before it is not here, or not here once, or output is missing where the same line may have been. */
  readonly line: number;
  /** An event follows its line at once, or one that was not kept may, and the record does not show whether the moment came before it. */
  readonly beside: number;
}

/** The most characters of a line that the server keeps with a moment. */
const MOMENT_LINE_CHARS = 200;

const isShort = ({ omitted, incomplete }: Service): boolean => incomplete === true || (omitted?.stdout ?? 0) + (omitted?.stderr ?? 0) > 0;

/**
 * The rows with the moments of this trial from which other seeds were run, each right after the line that the server names for it. That line is the
 * last one before the moment; only a moment that was asked for by its line is known to be right after it. One that has no certain place is counted.
 */
export function momentsIn(rows: readonly Row[], branches: readonly Branch[], trial: { readonly runId: string; readonly seq: number }): { readonly rows: readonly Row[]; readonly unplaced: Unplaced } {
  const own = byPoint(branches.filter((b) => b.from_run === trial.runId && b.trial === trial.seq && b.checked === true));
  const placed = new Map<number, Row[]>();
  let [line, beside] = [0, 0];
  const lostAt = rows.findIndex((r) => r.type === 'lost');
  const nameOf = (r: LineRow): string => [...`${r.service.name}: ${r.text}`.replace(UNSAFE, '?')].slice(0, MOMENT_LINE_CHARS).join('');
  for (const point of own) {
    const wanted = point.branches[0].line;
    const at = wanted === null ? [] : rows.flatMap((r, i) => (r.type === 'line' && !r.isNote && nameOf(r) === wanted ? [i] : []));
    const r = rows[at[0]];
    const next = rows[at[0] + 1];
    const isExact = point.branches.some((b) => 'after_line' in b.at);
    if (at.length !== 1 || r.type !== 'line' || isShort(r.service)) line += 1;
    else if (!isExact && ((next !== undefined && next.type !== 'line') || (lostAt >= 0 && at[0] > lostAt))) beside += 1;
    else placed.set(at[0], [...(placed.get(at[0]) ?? []), { type: 'moment', point }]);
  }
  return { rows: placed.size === 0 ? rows : rows.flatMap((r, i) => [r, ...(placed.get(i) ?? [])]), unplaced: { line, beside } };
}
