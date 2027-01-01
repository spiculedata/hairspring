import type { ExecLimits, Me } from '../me';
import type { Experiment } from './experimentsApi';

export const LIMITS: ExecLimits = { max_time_ms: 10_000, max_output_kib: 256, max_file_bytes: 1_048_576, answer_kept_secs: 600 };

export const admin = (change: Partial<Me> = {}): Me => ({
  role: 'admin',
  open_mode: false,
  can: { read: true, run: true, admin: true, exec: true },
  roles: ['read', 'run', 'admin'],
  exec: LIMITS,
  ...change,
});

export const DONE = { branches: 5001, code: 7, signal: 0, bytes: 20, cut: false, late: false, file_sha256: null };

/** A record as the server writes it, with the mark that it is no result. */
export const record = (change: Partial<Experiment> = {}): Experiment & { experiment: true } => ({
  id: 'exp_1',
  run_id: 'run_0123',
  trial: 16,
  who: 'Ops (key 1a2b)',
  request: { at: { after_line: { text: 'half way', occurrence: 1 } }, command: ['/bin/ls', '-l'] },
  started_at: 1_790_000_000_000,
  finished_at: 1_790_000_060_000,
  end: DONE,
  state: 'ended',
  experiment: true,
  ...change,
});

/** The services of a made-up project, as `GET /api/targets` lists them: one job, two that stay, and the test. */
export const SHOP_SERVICES = [
  { name: 'migrate', networks: ['default'], after: [{ service: 'db', until: 'healthy' }] },
  { name: 'db', networks: ['default'], after: [] },
  { name: 'web', networks: ['default'], after: [{ service: 'migrate', until: 'completed' }] },
  { name: 'check', networks: ['default'], after: [{ service: 'web', until: 'healthy' }], test: true },
] as const;
