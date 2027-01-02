import type { RunWays, Way, WayLine } from './api';
import type { ComparedRun, EarlierWays, NotSeen, WayMark } from './earlierApi';

/** Builders for tests: each returns a new value and none is mutated. */
export const wayLine = (over: Partial<WayLine> = {}): WayLine => ({
  text: 'queue: connection lost, trying again', trials: 23, first_seq: 3, service: null, service_number: null, stream: 'stderr', line: 32, ...over,
});

export const way = (over: Partial<Omit<Way, 'guest'>> & { guest?: Partial<Way['guest']> } = {}): Way => {
  const { guest, ...rest } = over;
  return {
    way: 'w1', trials: 23, first_seq: 3, seeds: ['1003', '1041', '1077'], outputs_read: 23, failed_in_all: 1,
    run_again: 'hairspring test shop --sweep --seeds 1003..1004',
    ...rest,
    guest: { failed: ['order # was paid twice'], example: 'order 17 was paid twice', new_lines: [wayLine()], ...guest },
  };
};

export const runWays = (over: Partial<RunWays> = {}): RunWays => {
  const groups = over.groups ?? [way()];
  return {
    target: 'shop', finished: true, no_answer: 0, can_compare: true, limits: [], ways: groups.length, no_command: null,
    passing: { trials: 366, outputs_read: 35, outputs_incomplete: 0 },
    failing: { trials: groups.reduce((n, g) => n + g.trials, 0), outputs_read: 23, outputs_incomplete: 0 },
    ...over,
    groups,
  };
};

export const comparedRun = (over: Partial<ComparedRun> = {}): ComparedRun => ({
  run_id: 'run_0', state: 'failed', created_at: 1_790_000_000_000, trials: 400, trials_stored: 400, no_answer: 0, ways: 2, ways_compared: 2, whole: true, ...over,
});

export const wayMark = (over: Partial<WayMark> = {}): WayMark => ({ way: 'w1', seen: 'new', why: null, complete: 4, first_seen: null, in_compared: 'no', guest: { not_before: [] }, ...over });

export const notSeen = (over: Partial<NotSeen> = {}): NotSeen => ({
  way: 'w9', here: 'no', why: null, trials: 3, first_seq: 12, seeds: ['1012', '1013', '1014'], failed_in_all: 1, seeds_ran_here: 2, seeds_failed_here: 0,
  guest: { failed: ['stock went below zero'], not_here: [] }, ...over,
});

export const earlierWays = (over: Partial<EarlierWays> = {}): EarlierWays => ({
  target: 'shop', finished: true, run: comparedRun({ run_id: 'run_1', ways: 1, ways_compared: 1 }), compared: comparedRun(), chosen: false, passed_over: 0,
  alike: [{ what: 'program', standing: 'not_known', fields: [] }, { what: 'settings', standing: 'differs', fields: ['budget', 'faults'] }, { what: 'seeds', standing: 'same', fields: [] }],
  earlier: { runs: 4, not_looked_at: 0, in_part: 0, complete: 4, goes_on: false }, ways: [wayMark()], not_seen: [notSeen()], ...over,
});
