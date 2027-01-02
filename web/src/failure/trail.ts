import type { Crumb } from '../components/Crumbs';
import { runPath } from '../router';

/** The list whose address the reader came in by. The page is the same; the way back is not. */
export type Under = 'runs' | 'failures';

export function trailOf({ under, runId, target, seed, seq }: { under: Under; runId: string; target?: string; seed?: string; seq?: number }): Crumb[] {
  const run = { label: target ?? 'Run', to: runPath(runId) };
  if (under === 'failures') return [{ label: 'Failures', to: '/failures' }, { ...run, label: target === undefined ? 'Run' : `Run of ${target}` }, { label: seed === undefined ? 'Failure' : `Seed ${seed}` }];
  return [{ label: 'Runs', to: '/runs' }, run, { label: seq === undefined ? 'Trial' : `Trial ${seq}` }];
}
