import { api } from './api';
import type { Capabilities, DhyveSettings, Target } from './types';
import { SIMULATION_KIND, WASM_KIND } from './startRunWording';
import { usePolling } from './usePolling';
import { plural } from './wording';

/** Words for what a target's backend can do, and what the server says of its machine. Names and meanings: docs/api.md, `GET /api/targets`. */
const ABILITY_LABELS: Readonly<Record<keyof Capabilities, string>> = Object.freeze({
  replay: 'replay',
  confirm: 'confirm',
  shrink: 'shrink a failure',
  strict_verify: 'strict verify',
  snapshot_branch: 'branch from a saved state',
  fault_injection: 'inject faults',
  multi_process: 'several processes',
  shared_start: 'one saved start for all seeds',
});

const KIND_LABELS: Readonly<Record<string, string>> = Object.freeze({
  sim: 'Simulation',
  wasm: 'WebAssembly module',
  process: 'One program',
  compose: 'Several services (Compose)',
});

/** What kind of thing a target is, in words. A kind this page does not know is shown as sent. */
export const kindText = (kind: string): string => (Object.hasOwn(KIND_LABELS, kind) ? KIND_LABELS[kind] : kind);

/** The limits of one run of a target. The step budget is one for a simulation and, as instructions in each trial, for a WebAssembly module. */
export function limitsText({ kind, budget }: Pick<Target, 'kind' | 'budget'>): string {
  if (budget === undefined) return '';
  const steps =
    kind === SIMULATION_KIND ? [plural(budget.max_steps, 'step', 'steps')] : kind === WASM_KIND ? [`${plural(budget.max_steps, 'instruction', 'instructions')} in a trial`] : [];
  return [plural(budget.max_trials, 'trial', 'trials'), ...steps, plural(budget.wall_secs, 'second', 'seconds')].join(', ');
}

export const NO_ABILITIES = 'none of the optional features';
export const ABILITIES_NOT_KNOWN = 'not known: this server does not have the backend';

/** Empty for a server too old to send them. `leaveOut` names those the page says elsewhere. */
export function abilitiesText(c: Capabilities | null | undefined, leaveOut: readonly (keyof Capabilities)[] = []): string {
  if (c === undefined) return '';
  if (c === null) return ABILITIES_NOT_KNOWN;
  const has = (Object.keys(ABILITY_LABELS) as (keyof Capabilities)[]).filter((k) => c[k] === true && !leaveOut.includes(k));
  return has.length === 0 ? NO_ABILITIES : has.map((k) => ABILITY_LABELS[k]).join(', ');
}

function faultsLine(f: NonNullable<DhyveSettings['faults']>): string {
  const kinds = f.kinds === undefined || f.kinds.length === 0 ? '' : ` (${f.kinds.join(', ')})`;
  return `faults between the services: ${f.level === undefined || f.level === 'off' ? 'only for services that are named' : f.level}${kinds}, experimental`;
}

/** One line for each setting of a `dhyve` target's machine. */
export function machineLines(d: DhyveSettings): string[] {
  const within = d.ready_timeout_secs === undefined ? '' : ` (within ${d.ready_timeout_secs.toLocaleString('en-GB')} seconds)`;
  return [
    `${d.memory_mib.toLocaleString('en-GB')} MiB of memory`,
    `${d.branch_limit.toLocaleString('en-GB')} processor branches in a trial at most`,
    d.checkpoint_at === 'ready' ? `saved when the program says it is ready${within}` : 'saved before the program starts',
    ...(d.faults === undefined ? [] : [faultsLine(d.faults)]),
    ...(d.branch_points === true ? ['other seeds can be run from a moment of a trial'] : []),
  ];
}

export const noReplayText = (backend: string): string =>
  `The ${backend} backend cannot replay a recorded failure. To see it again, run the target with the same seed.`;
export const noConfirmText = (backend: string): string =>
  `The ${backend} backend has no confirmation checks, so this failure cannot be confirmed here.`;

/** The seed of a branch went on from a moment of an earlier trial. A bundle of an older version does not hold how to get there. */
const WITHOUT_ITS_WAY =
  'This seed ran from a chosen moment of an earlier trial, and its bundle is from an older version that did not record how to get there. Run the branch again and use the new finding: this one cannot be';
const lacksItsWay = (bundle: string | undefined): boolean =>
  bundle !== undefined && /^param\.branch_of=/m.test(bundle) && !/^param\.branch_way=/m.test(bundle);

export interface Refusals {
  /** The server has not yet said what the target can do. */
  readonly isPending?: boolean;
  /** Why there is no replay; undefined when there is one, or when that is not known. */
  readonly replay?: string;
  readonly confirm?: string;
  /** How long one confirmation may take on this backend, when it states its own limit. */
  readonly confirmWallSecs?: number;
}

/** What the backend of `target` is known not to do. Anything not known is not refused. */
export function refusalsOf(target: Target | undefined): Refusals {
  const c = target?.capabilities;
  const own = target?.confirm_wall_secs;
  if (target?.backend === undefined || c === undefined || c === null) return {};
  return {
    ...(c.replay === false ? { replay: noReplayText(target.backend) } : {}),
    ...(c.confirm === false ? { confirm: noConfirmText(target.backend) } : {}),
    ...(own === undefined ? {} : { confirmWallSecs: own }),
  };
}

/**
 * Whether the server says that every seed of a run on `backend` starts from one saved state. It is read from any target of that
 * backend, because the run's own target may be gone. Not known counts as no: the page then draws nothing.
 */
export function sharesStart(targets: readonly Target[] | undefined, backend: string): boolean {
  return targets?.some((t) => t.backend === backend && t.capabilities?.shared_start === true) ?? false;
}

export function useSharesStart(backend: string): boolean {
  return sharesStart(usePolling(api.targets, 3_600_000, () => true).data, backend);
}

/** Whether other seeds can be run from a moment of the target's trials: what it says itself, or its machine's settings on a server too old for that. Not known counts as no. */
export const hasBranchPoints = (target: Target | undefined): boolean => target?.branch_points === true || target?.dhyve?.branch_points === true;

export function useBranchPoints(targetName: string | undefined): boolean {
  const targets = usePolling(api.targets, 3_600_000, () => true).data;
  return hasBranchPoints(targets?.find((t) => t.name === targetName));
}

export function useRefusals(targetName: string | undefined, bundle?: string): Refusals {
  const targets = usePolling(api.targets, 3_600_000, () => true);
  if (lacksItsWay(bundle)) return { replay: `${WITHOUT_ITS_WAY} replayed.`, confirm: `${WITHOUT_ITS_WAY} confirmed.` };
  if (targets.data === undefined && targets.error === undefined) return { isPending: true };
  return refusalsOf(targets.data?.find((t) => t.name === targetName));
}
