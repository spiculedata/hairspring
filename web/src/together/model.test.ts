import { describe, expect, it } from 'vitest';
import { branch } from '../savedPoint/branchFixtures';
import { events } from '../timeline/fixtures';
import { around, filterRows, LOST_NOTE, MAX_ROWS, momentsIn, rowsOf, stretchesOf, type Row } from './model';

const CHECK = { number: 0, name: 'check' };
const DB = { number: 1, name: 'db' };
const NONE = events([]);
const EVENTS = events([
  [0, 'start', 'check'],
  [1200, 'stop', 'db', { fault: 1, detail: 'on:1' }],
  [1300, 'start', 'db', { fault: 1, detail: 'off:1' }],
]);
// idle | start | paid, row, slow | stop, start | up, done
const ORDER = [2, 1, -1, 1, 0, 1, 2, 1, 1, 1, -1, 2, 2, 1, 0, 1];
const TEXTS = new Map([[0, 'paid\ndone\n'], [1, 'slow\n'], [2, 'idle\nrow\nup\n'], [3, '']]);
const rows = (order: readonly number[] = ORDER, texts = TEXTS) => rowsOf(order, texts, [CHECK, DB], EVENTS);

const said = (r: Row): string => {
  if (r.type === 'line') return `${r.service.name}/${r.stream}/${r.number} ${r.text}`;
  return r.type === 'event' ? `${r.event.kind} ${r.event.service ?? ''}` : r.type;
};

describe('the rows of a trial in one order', () => {
  it('puts each line and each event where the record has it, with the number the line has in its own stream', () => {
    expect(rows()?.map(said)).toEqual([
      'db/stdout/1 idle', 'start check', 'check/stdout/1 paid', 'db/stdout/2 row', 'check/stderr/1 slow',
      'stop db', 'start db', 'db/stdout/3 up', 'check/stdout/2 done',
    ]);
  });

  it('has none when the order is not of these lines and events', () => {
    expect(rows([...ORDER, 0, 1])).toBeUndefined();
    expect(rows(ORDER.slice(0, -2))).toBeUndefined();
    expect(rows([...ORDER, -1, 1])).toBeUndefined();
    expect(rows([...ORDER, 8, 1])).toBeUndefined();
  });

  it('marks the notes of the recorder, and leaves out the one that only says that output was lost', () => {
    const texts = new Map([[0, `a\n[... 7 bytes omitted ...]\nb\n${LOST_NOTE}\n`]]);
    const of = (incomplete: boolean) => rowsOf([0, 4], texts, [{ ...CHECK, omitted: { stdout: 7, stderr: 0 }, incomplete }], NONE);
    expect(of(true)?.map((r) => r.type === 'line' && r.isNote)).toEqual([false, true, false]);
    expect(of(false)).toHaveLength(4);
  });
});

describe('events that were not kept', () => {
  it('are told of right after the last one that was', () => {
    const all = rowsOf(ORDER, TEXTS, [CHECK, DB], { ...EVENTS, lost: 4 }) ?? [];
    expect(all.map(said).slice(6, 8)).toEqual(['start db', 'lost']);
    expect(filterRows(all, { service: DB }).map(said)).toContain('lost');
  });
});

describe('stretches between events', () => {
  it('say by when their lines had been written, and whether the record shows their order', () => {
    const groups = stretchesOf(rows() ?? []);
    expect(groups.map((g) => [g.lines.length, g.before, g.unordered])).toEqual([
      [1, 0, undefined],
      [3, 1_200_000_000, 'services'],
      [0, 1_300_000_000, undefined],
      [2, undefined, 'services'],
    ]);
  });

  it('claim no order between the two streams of one service either', () => {
    const own = filterRows(rows() ?? [], { service: CHECK });
    expect(stretchesOf(own).map((g) => g.unordered)).toEqual([undefined, 'streams']);
  });
});

describe('filters', () => {
  it('keep the events of the chosen service and those of none', () => {
    const quiet: Row = { type: 'event', event: { seq: 9, at_ns: 9, kind: 'quiet' } };
    expect(filterRows([...(rows() ?? []), quiet], { service: DB }).map(said)).toEqual([
      'db/stdout/1 idle', 'db/stdout/2 row', 'stop db', 'start db', 'db/stdout/3 up', 'quiet ',
    ]);
  });

  it('keep the events of a service that wrote nothing', () => {
    const web = { number: 2, name: 'web' };
    const end: Row = { type: 'event', event: { seq: 9, at_ns: 9, kind: 'end', service: 'web' } };
    expect(filterRows([...(rows() ?? []), end], { service: web }).map(said)).toEqual(['end web']);
  });

  it('show one stream, and only lines with a text, without regard to case, while the events stay', () => {
    expect(filterRows(rows() ?? [], { stream: 'stderr' }).map(said)).toEqual(['start check', 'check/stderr/1 slow', 'stop db', 'start db']);
    expect(filterRows(rows() ?? [], { only: 'PAI' }).map(said)).toEqual(['start check', 'check/stdout/1 paid', 'stop db', 'start db']);
  });
});

describe('what is drawn of very long output', () => {
  const many: Row[] = Array.from({ length: MAX_ROWS * 3 }, (_, i) => ({ type: 'line', service: CHECK, stream: 'stdout', number: i + 1, text: 'x', isNote: false }));
  const numbers = (rows: readonly Row[]) => rows.map((r) => (r.type === 'line' ? r.number : 0));

  it('is the end, or the part around the line the page was opened at', () => {
    const end = around(many, undefined);
    expect([end.rows.length, end.earlier, end.later]).toEqual([MAX_ROWS, MAX_ROWS * 2, 0]);
    const at = around(many, { stream: 'stdout', line: 2500 });
    expect(numbers(at.rows)).toContain(2500);
    expect(at.earlier + at.rows.length + at.later).toBe(many.length);
    expect(at.earlier).toBeGreaterThan(0);
    expect(at.later).toBeGreaterThan(0);
  });

  it('is bounded in characters too, and always has the line that was asked for', () => {
    const long = many.map((r) => ({ ...r, text: 'y'.repeat(50_000) }) as Row);
    expect(around(long, undefined).rows.length).toBeLessThan(10);
    expect(numbers(around(long, { stream: 'stdout', line: 2500 }).rows)).toContain(2500);
  });
});

describe('moments from which other seeds were run', () => {
  const at = (line: string | null, change = {}) => branch({ run_id: 'run_b', from_run: 'run_1', trial: 7, line, point: line, ...change });
  const place = (list: Parameters<typeof momentsIn>[1]) => momentsIn(rows() ?? [], list, { runId: 'run_1', seq: 7 });

  it('stand right after their line', () => {
    const { rows: all, unplaced } = place([at('db: row')]);
    expect(all.map(said).slice(3, 5)).toEqual(['db/stdout/2 row', 'moment']);
    expect(unplaced).toEqual({ line: 0, beside: 0 });
  });

  it('are counted and not placed when their line is not there, or there more than once', () => {
    expect(place([at('db: gone'), at(null)]).unplaced.line).toBe(2);
    const twice = rowsOf([0, 2], new Map([[0, 'tick\ntick\n']]), [CHECK], NONE) ?? [];
    expect(momentsIn(twice, [at('check: tick')], { runId: 'run_1', seq: 7 }).unplaced.line).toBe(1);
  });

  it('are left out when they belong to another trial or were not checked', () => {
    const none = place([at('db: row', { trial: 8 }), at('db: row', { from_run: 'run_2' }), at('db: row', { checked: false })]);
    expect(none.rows).toHaveLength(9);
    expect(none.unplaced).toEqual({ line: 0, beside: 0 });
  });

  it('have no place after a line of a service whose output is not all here, in either stream: the same line may have been there', () => {
    for (const missing of [{ omitted: { stdout: 5, stderr: 0 } }, { omitted: { stdout: 0, stderr: 5 } }, { incomplete: true }]) {
      const all = rowsOf([2, 1], new Map([[2, 'row\n']]), [CHECK, { ...DB, ...missing }], NONE) ?? [];
      expect(momentsIn(all, [at('db: row')], { runId: 'run_1', seq: 7 }).unplaced.line).toBe(1);
    }
  });

  it('have no place by a count when an event comes right after the line: they may be after it', () => {
    const byCount = at('check: slow', { at: { branches: 900 } });
    expect(place([byCount]).unplaced).toEqual({ line: 0, beside: 1 });
    expect(place([byCount]).rows).toHaveLength(9);
    const byLine = at('check: slow', { run_id: 'run_c', at: { after_line: { text: 'slow', occurrence: 1 } } });
    for (const list of [[byLine], [byCount, byLine]]) {
      expect(place(list).rows.map(said).slice(4, 7)).toEqual(['check/stderr/1 slow', 'moment', 'stop db']);
    }
  });

  it('have no place by a count below the last event that was kept: one that was not may come right after the line', () => {
    const all = rowsOf([0, 2], new Map([[0, 'one\ntwo\n']]), [CHECK], { list: [], lost: 2 }) ?? [];
    const trial = { runId: 'run_1', seq: 7 };
    expect(momentsIn(all, [at('check: one', { at: { branches: 900 } })], trial).unplaced).toEqual({ line: 0, beside: 1 });
    expect(momentsIn(all, [at('check: one', { at: { after_line: { text: 'one', occurrence: 1 } } })], trial).unplaced).toEqual({ line: 0, beside: 0 });
  });

  it('are at their line also when the server had to write a character of it otherwise', () => {
    const all = rowsOf([0, 1], new Map([[0, 'a\tb\u202ec?\n']]), [CHECK], NONE) ?? [];
    expect(momentsIn(all, [at('check: a?b?c?')], { runId: 'run_1', seq: 7 }).rows).toHaveLength(2);
  });
});
