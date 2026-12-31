import type { Branch, RunPoints } from './branches';

export const branch = (change: Partial<Branch> = {}): Branch => ({
  run_id: 'run_b',
  state: 'passed',
  from_run: 'run_1',
  trial: 7,
  trial_seed: '18446744073709551615',
  level: 1,
  at: { branches: 5000 },
  branches: 5000,
  line: 'half way',
  point: null,
  checked: true,
  first_seed: '500',
  seeds: 10,
  trials: 10,
  violations: 0,
  error: null,
  ...change,
});

export const points = (branches: readonly Branch[], change: Partial<RunPoints> = {}): RunPoints => ({
  available: true,
  branch_of: null,
  branches,
  branch_count: branches.length,
  ...change,
});
