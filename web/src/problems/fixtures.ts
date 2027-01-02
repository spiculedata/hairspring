import type { LookedAt, Problem, ProblemRun } from './problemsApi';

export const problem = (over: Partial<Problem> = {}): Problem => ({
  target: 'shop',
  problem: 'a'.repeat(32),
  told_apart: true,
  runs: 3,
  trials: 12,
  runs_without_trials: 0,
  runs_from_branch: 0,
  failures: 1,
  best_state: 'confirmed',
  states_cut: false,
  first_seen: { run_id: 'run_first', created_at: 1_000 },
  last_seen: { run_id: 'run_last', created_at: 9_000 },
  guest: { failed: 'order # was paid twice' },
  ...over,
});

export const lookedAt = (over: Partial<LookedAt> = {}): LookedAt => ({ runs: 3, not_looked_at: 0, in_part: 0, with_more: 0, goes_on: false, ...over });

export const problemRun = (over: Partial<ProblemRun> = {}): ProblemRun => ({
  run_id: 'run_last',
  state: 'failed',
  created_at: 9_000,
  trials: 4,
  first_seq: 2,
  failures: [{ id: 'fail_1', state: 'confirmed' }],
  ...over,
});
