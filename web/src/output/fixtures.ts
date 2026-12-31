import type { OutputHit, OutputHitsPage, OutputRead, OutputRun, OutputSeedsPage, OutputTrial } from './types';

/** Builders for tests: each returns a new value and none is mutated. */
export const runFacts = (over: Partial<OutputRun> = {}): OutputRun => ({ state: 'failed', finished: true, trials_run: 3, trials_stored: 3, incomplete: null, ...over });

export const read = (over: Partial<OutputRead> = {}): OutputRead => ({
  trials: 3,
  searched: 2,
  searched_in_part: 0,
  not_kept: 1,
  over_allowance: 0,
  unreadable: 0,
  ...over,
});

export const trial = (over: Partial<OutputTrial> = {}): OutputTrial => ({ seq: 0, seed: '10', group: 'passed', text: 'absent', why: null, lines: 0, first: null, ...over });

export const hit = (over: Partial<OutputHit> = {}, guest: Partial<OutputHit['guest']> = {}): OutputHit => ({
  seq: 1,
  seed: '11',
  class: 'violation',
  group: 'failed',
  stream: 'stdout',
  line: 2,
  matches: 1,
  guest: {
    before: 'a ',
    matched: 'lost',
    after: ' update',
    before_cut: false,
    after_cut: false,
    context_before: [{ line: 1, text: 'start', cut: false }],
    context_after: [],
    ...guest,
  },
  ...over,
});

export const seedsPage = (over: Partial<OutputSeedsPage> = {}): OutputSeedsPage => ({
  run: runFacts(),
  read: read(),
  trials: [
    trial(),
    trial({ seq: 1, seed: '11', group: 'failed', text: 'present', lines: 1, first: { stream: 'stdout', line: 2 } }),
    trial({ seq: 2, seed: '12', text: 'unknown', why: 'not_kept' }),
  ],
  next_cursor: null,
  stopped: null,
  unread: 'output_not_read',
  ...over,
});

export const hitsPage = (over: Partial<OutputHitsPage> = {}): OutputHitsPage => ({
  run: runFacts(),
  read: read(),
  hits: [hit()],
  next_cursor: null,
  stopped: null,
  ...over,
});
