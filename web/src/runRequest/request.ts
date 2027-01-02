/** What a run was asked for, read from the request that the server stored with it. Nothing here is worded for a page but the seeds. */
import { budgetOf, exactSeed } from '../compare/compareModel';
import { isObject, runConfig } from '../runConfig';
import { isAt, type PointAt } from '../savedPoint/branches';
import type { Budget, Run } from '../types';

export type RequestKind = 'search' | 'sweep' | 'without-faults' | 'from-a-moment';

/** The moment of an earlier trial that a branch began from. */
export interface Moment {
  readonly runId: string;
  readonly trial: number;
  readonly at: PointAt;
}

/** The faults as the configuration file would have them. */
export interface StoredFaults {
  readonly level?: string;
  readonly kinds?: readonly string[];
  readonly services?: Readonly<Record<string, string>>;
}

export interface RunRequest {
  readonly kind: RequestKind;
  /** In plain digits: it can be too large for a number. */
  readonly seed: string;
  /** The limits as the server accepted them; undefined when they were not stored. */
  readonly budget: Budget | undefined;
  /** The caller chose the number of trials, which decides how a sweep that ends early is judged. */
  readonly isRangeNamed: boolean;
  /** The faults the target had then, or that were chosen for the run. */
  readonly faults: StoredFaults | undefined;
  /** All settings of the faults as one text, to tell whether others are the same. */
  readonly faultsKey: string;
  /** Set for a branch whose start can be read. */
  readonly from: Moment | undefined;
}

function momentOf(branch: unknown): Moment | undefined {
  if (!isObject(branch) || typeof branch.run_id !== 'string' || typeof branch.trial !== 'number' || !Array.isArray(branch.steps)) return undefined;
  const last: unknown = branch.steps.at(-1);
  return isObject(last) && isAt(last.at) ? { runId: branch.run_id, trial: branch.trial, at: last.at } : undefined;
}

function kindOf(config: Record<string, unknown>): RequestKind {
  if (config.branch !== undefined) return 'from-a-moment';
  if (config.without_faults === true) return 'without-faults';
  return config.mode === 'sweep' ? 'sweep' : 'search';
}

const isText = (v: unknown): v is string => typeof v === 'string';

function faultsOf(v: unknown): StoredFaults | undefined {
  if (!isObject(v)) return undefined;
  const services = isObject(v.services) ? Object.entries(v.services).filter((e): e is [string, string] => isText(e[1])) : [];
  return {
    ...(isText(v.level) ? { level: v.level } : {}),
    ...(Array.isArray(v.kinds) ? { kinds: v.kinds.filter(isText) } : {}),
    ...(services.length > 0 ? { services: Object.fromEntries(services) } : {}),
  };
}

/** One text for a stored value, the same whatever the order of its keys; empty for none. */
export function keyOf(value: unknown): string {
  if (value === undefined || value === null) return '';
  const inOrder = (_: string, v: unknown): unknown => (isObject(v) ? Object.fromEntries(Object.entries(v).sort(([a], [b]) => (a < b ? -1 : 1))) : v);
  return JSON.stringify(value, inOrder);
}

/** Undefined for a run that was stored without its request, or with one this page cannot read. */
export function readRequest(run: Run): RunRequest | undefined {
  const config = runConfig(run);
  const seed = exactSeed(run);
  if (typeof config.target !== 'string' || typeof config.seed !== 'number' || seed === undefined) return undefined;
  return {
    kind: kindOf(config),
    seed,
    budget: budgetOf(run),
    isRangeNamed: config.range_named === true,
    faults: faultsOf(config.faults),
    faultsKey: keyOf(config.faults),
    from: momentOf(config.branch),
  };
}

const SEED_BITS = 64;

/** The seeds that were asked for. Those after the first follow in order, and go on from 0 after the largest. */
export function seedsText({ kind, seed, budget }: RunRequest): string {
  if (kind === 'without-faults' || budget?.max_trials === 1) return `${seed} only`;
  if (kind === 'search' || budget === undefined) return `from ${seed} on`;
  return `${seed} to ${BigInt.asUintN(SEED_BITS, BigInt(seed) + BigInt(budget.max_trials - 1))}`;
}
