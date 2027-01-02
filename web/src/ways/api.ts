/** What `GET /api/runs/{id}/bugs` answers. Text from the program under test is only ever under `guest`. */
import { request, unreadableAnswer } from '../api';
import type { StreamName } from '../trial/types';

export interface OutputsRead {
  readonly trials: number;
  readonly outputs_read: number;
  readonly outputs_incomplete: number;
}

export interface WayLine {
  /** With `NAME: ` before it for a line of another service than the test. */
  readonly text: string;
  /** Trials of the group that printed it, whatever its numbers. */
  readonly trials: number;
  readonly first_seq: number;
  readonly service: string | null;
  readonly service_number: number | null;
  readonly stream: StreamName;
  readonly line: number;
}

/** Trials that failed in the same way. It is no proof of one bug. */
export interface Way {
  /** Names the way in the answer about the earlier runs. */
  readonly way: string;
  readonly trials: number;
  readonly first_seq: number;
  /** The first seeds, as decimal strings; `trials` is the whole count. */
  readonly seeds: readonly string[];
  readonly outputs_read: number;
  readonly failed_in_all: number;
  /** The command that runs the first seed again as it ran; `no_command` of the run says why there is none. */
  readonly run_again: string | null;
  readonly guest: { readonly failed: readonly string[]; readonly example: string; readonly new_lines: readonly WayLine[] };
}

export interface RunWays {
  readonly target: string;
  readonly finished: boolean;
  readonly no_answer: number;
  readonly passing: OutputsRead;
  readonly failing: OutputsRead;
  /** Whether a line can be said to be in no passing output that was read. */
  readonly can_compare: boolean;
  /** What was not looked at. */
  readonly limits: readonly string[];
  /** All ways of failing; `groups` has the largest of them. */
  readonly ways: number;
  readonly groups: readonly Way[];
  /** Why no way has a command, when that holds for the whole run. */
  readonly no_command: string | null;
}

const isObject = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const isCount = (v: unknown): v is number => typeof v === 'number' && Number.isSafeInteger(v) && v >= 0;
const isTextOrNull = (v: unknown): v is string | null => v === null || typeof v === 'string';
const areTexts = (v: unknown): v is string[] => Array.isArray(v) && v.every((t) => typeof t === 'string');
const isOutputs = (v: unknown): boolean => isObject(v) && isCount(v.trials) && isCount(v.outputs_read) && isCount(v.outputs_incomplete);

function isLine(v: unknown): boolean {
  if (!isObject(v) || typeof v.text !== 'string' || !isCount(v.trials) || !isCount(v.first_seq) || !isCount(v.line)) return false;
  const isService = (v.service === null || typeof v.service === 'string') && (v.service_number === null || isCount(v.service_number));
  return isService && (v.stream === 'stdout' || v.stream === 'stderr');
}

function isWay(v: unknown): boolean {
  if (!isObject(v) || !isObject(v.guest)) return false;
  const { failed, example, new_lines } = v.guest;
  if (!areTexts(failed) || failed.length === 0 || typeof example !== 'string' || !isTextOrNull(v.run_again) || typeof v.way !== 'string') return false;
  return [v.trials, v.first_seq, v.outputs_read, v.failed_in_all].every(isCount) && areTexts(v.seeds) && Array.isArray(new_lines) && new_lines.every(isLine);
}

export function isRunWays(v: unknown): v is RunWays {
  if (!isObject(v) || typeof v.target !== 'string' || typeof v.finished !== 'boolean' || typeof v.can_compare !== 'boolean' || !isTextOrNull(v.no_command)) return false;
  return isCount(v.no_answer) && isCount(v.ways) && isOutputs(v.passing) && isOutputs(v.failing) && areTexts(v.limits) && Array.isArray(v.groups) && v.groups.every(isWay);
}

export const waysApi = {
  ways: async (runId: string): Promise<RunWays> => {
    const body = await request<unknown>(`/api/runs/${encodeURIComponent(runId)}/bugs`);
    if (!isRunWays(body)) throw unreadableAnswer('the ways of failing');
    return body;
  },
};
