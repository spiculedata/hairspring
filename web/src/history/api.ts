/** What `GET /api/targets/{name}/history` answers. A property's id is text from the program under test, under `guest`. */
import { request, unreadableAnswer } from '../api';
import type { PropertyStatus, RateCellData } from '../types';

export interface HistoryCell {
  readonly status: PropertyStatus;
  readonly rate: RateCellData;
}

export interface HistoryRun {
  readonly run_id: string;
  readonly state: string;
  readonly mode: string;
  /** It left the faults out, or started from a point of a trial. */
  readonly apart: boolean;
  readonly created_at: number;
  readonly trials: number;
  readonly inconclusive: number;
  readonly properties_recorded: boolean;
}

export interface HistoryProperty {
  /** One for each run, in the order of `runs`; null when the run does not list the property. */
  readonly cells: readonly (HistoryCell | null)[];
  readonly guest: { readonly id: string };
}

export interface TargetHistory {
  readonly target: string;
  /** Newest first. */
  readonly runs: readonly HistoryRun[];
  readonly more_runs: boolean;
  readonly total: number;
  readonly properties: readonly HistoryProperty[];
}

const isObject = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const isCount = (v: unknown): v is number => typeof v === 'number' && Number.isSafeInteger(v) && v >= 0;

const isRun = (v: unknown): boolean =>
  isObject(v) && [v.run_id, v.state, v.mode].every((t) => typeof t === 'string') && typeof v.properties_recorded === 'boolean' && typeof v.apart === 'boolean' && [v.created_at, v.trials, v.inconclusive].every(isCount);

const isCell = (v: unknown): boolean => v === null || (isObject(v) && typeof v.status === 'string' && isObject(v.rate) && typeof v.rate.kind === 'string');

const isProperty = (v: unknown, runs: number): boolean =>
  isObject(v) && isObject(v.guest) && typeof v.guest.id === 'string' && Array.isArray(v.cells) && v.cells.length === runs && v.cells.every(isCell);

export function isTargetHistory(v: unknown): v is TargetHistory {
  if (!isObject(v) || typeof v.target !== 'string' || typeof v.more_runs !== 'boolean' || !isCount(v.total)) return false;
  const { runs, properties } = v;
  return Array.isArray(runs) && runs.every(isRun) && Array.isArray(properties) && properties.every((p) => isProperty(p, runs.length));
}

export const historyApi = {
  history: async (target: string): Promise<TargetHistory> => {
    const body = await request<unknown>(`/api/targets/${encodeURIComponent(target)}/history`);
    if (!isTargetHistory(body)) throw unreadableAnswer('the history of this target');
    return body;
  },
};
