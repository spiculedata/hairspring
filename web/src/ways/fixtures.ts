import type { RunWays, Way, WayLine } from './api';

/** Builders for tests: each returns a new value and none is mutated. */
export const wayLine = (over: Partial<WayLine> = {}): WayLine => ({
  text: 'queue: connection lost, trying again', trials: 23, first_seq: 3, service: null, service_number: null, stream: 'stderr', line: 32, ...over,
});

export const way = (over: Partial<Omit<Way, 'guest'>> & { guest?: Partial<Way['guest']> } = {}): Way => {
  const { guest, ...rest } = over;
  return {
    trials: 23, first_seq: 3, seeds: ['1003', '1041', '1077'], outputs_read: 23, failed_in_all: 1,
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
