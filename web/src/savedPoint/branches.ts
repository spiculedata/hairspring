/** Branches of a run: other seeds run from a chosen moment of one of its trials. The data and its checks; nothing is drawn or worded. */
import { request, unreadableAnswer } from '../api';
import type { Run } from '../types';
import { readOptions, type OptionField, type OptionInput } from './branchOptions';

export type PointAt = { readonly branches: number } | { readonly after_line: { readonly text: string; readonly occurrence: number } };

/** One branch as `GET /api/runs/{id}/points` lists it. */
export interface Branch {
  readonly run_id: string;
  readonly state: string;
  readonly from_run: string;
  readonly trial: number;
  readonly trial_seed: string;
  readonly level: number;
  readonly at: PointAt;
  /** The point's count; not known yet for a point named by a line whose trial was not repeated. */
  readonly branches: number | null;
  /** The output line right before the point. Text of the program under test. */
  readonly line: string | null;
  /** Equal for the same point of any run; null while the point is not known. */
  readonly point: string | null;
  readonly checked: boolean | null;
  readonly first_seed: string;
  readonly seeds: number;
  readonly trials: number;
  readonly violations: number | null;
  readonly error: string | null;
}

export interface RunPoints {
  readonly available: boolean;
  readonly why_not?: string;
  readonly branch_of: Branch | null;
  readonly branches: readonly Branch[];
  readonly branch_count: number;
}

export interface StartBranchBody {
  readonly trial: number;
  readonly at: PointAt;
  readonly seeds: number;
  readonly first_seed?: string;
  readonly wall_secs?: number;
}

/** The server's own limits. The form refuses past them. */
export const MAX_BRANCH_SEEDS = 1000;
export const MAX_LINE_CHARS = 200;

const isObject = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);

export function isAt(v: unknown): v is PointAt {
  if (!isObject(v)) return false;
  return typeof v.branches === 'number' || (isObject(v.after_line) && typeof v.after_line.text === 'string' && typeof v.after_line.occurrence === 'number');
}

function isBranch(v: unknown): v is Branch {
  if (!isObject(v) || !isAt(v.at)) return false;
  const texts = [v.run_id, v.state, v.from_run, v.trial_seed, v.first_seed];
  const numbers = [v.trial, v.level, v.seeds, v.trials];
  return texts.every((t) => typeof t === 'string') && numbers.every((n) => typeof n === 'number');
}

export function isRunPoints(v: unknown): v is RunPoints {
  if (!isObject(v) || typeof v.available !== 'boolean' || typeof v.branch_count !== 'number') return false;
  return (v.branch_of === null || isBranch(v.branch_of)) && Array.isArray(v.branches) && v.branches.every(isBranch);
}

const url = (runId: string): string => `/api/runs/${encodeURIComponent(runId)}/points`;

export const branchesApi = {
  points: async (runId: string): Promise<RunPoints> => {
    const body = await request<unknown>(url(runId));
    if (!isRunPoints(body)) throw unreadableAnswer('the points');
    return body;
  },
  start: (runId: string, body: StartBranchBody): Promise<{ run: Pick<Run, 'id'> }> =>
    request(url(runId), { method: 'POST', body: JSON.stringify(body) }),
};

/** Whether a branch can still change. */
export const isGoingOn = (b: Branch): boolean => b.state === 'queued' || b.state === 'running';

/** One point and the branches that start there, newest first. */
export interface BranchPoint {
  readonly key: string;
  readonly branches: readonly [Branch, ...Branch[]];
}

/** The branches by the point they start from, in the order of each point's newest branch. */
export function byPoint(branches: readonly Branch[]): BranchPoint[] {
  const points = new Map<string, [Branch, ...Branch[]]>();
  for (const b of branches) {
    // One whose trial was not found the same has no point of its own to share.
    const key = b.point !== null && b.checked === true ? b.point : b.run_id;
    const held = points.get(key);
    if (held === undefined) points.set(key, [b]);
    else held.push(b);
  }
  return [...points].map(([key, held]) => ({ key, branches: held }));
}

/** The points inside one trial. */
export interface TrialPoints {
  readonly key: string;
  readonly points: readonly [BranchPoint, ...BranchPoint[]];
}

/** The points by the trial they are in, in the order of each trial's newest branch. */
export function byTrial(points: readonly BranchPoint[]): TrialPoints[] {
  const trials = new Map<string, [BranchPoint, ...BranchPoint[]]>();
  for (const p of points) {
    const [first] = p.branches;
    const key = `${first.from_run}:${first.trial}`;
    const held = trials.get(key);
    if (held === undefined) trials.set(key, [p]);
    else held.push(p);
  }
  return [...trials].map(([key, held]) => ({ key, points: held }));
}

export interface BranchFormInput extends OptionInput {
  readonly trial: string;
  readonly by: 'line' | 'count';
  readonly text: string;
  readonly occurrence: string;
  readonly count: string;
  readonly seeds: string;
}

export type BranchField = 'trial' | 'text' | 'occurrence' | 'count' | 'seeds' | OptionField;
export type BranchErrors = Partial<Record<BranchField, string>>;
export type BranchFormResult = { readonly ok: true; readonly body: StartBranchBody } | { readonly ok: false; readonly errors: BranchErrors };

/** A whole number from `min` to `max` that JSON carries exactly, or undefined. */
export function whole(text: string, min: number, max = Number.MAX_SAFE_INTEGER): number | undefined {
  const t = text.trim().replaceAll(',', '');
  const n = Number(t);
  return /^\d+$/.test(t) && Number.isSafeInteger(n) && n >= min && n <= max ? n : undefined;
}

export type MomentInput = Pick<BranchFormInput, 'by' | 'text' | 'occurrence' | 'count'>;
export type MomentErrors = Partial<Record<'text' | 'occurrence' | 'count', string>>;

/** The moment of a trial that a form names, or what is wrong with it. */
export function buildMoment(input: MomentInput): { readonly at?: PointAt; readonly errors: MomentErrors } {
  if (input.by === 'count') {
    const branches = whole(input.count, 1);
    return branches === undefined ? { errors: { count: 'The count must be a whole number, 1 or more' } } : { at: { branches }, errors: {} };
  }
  const errors: MomentErrors = {};
  const occurrence = whole(input.occurrence, 1, 0xffff_ffff);
  if (input.text.trim() === '' || [...input.text].length > MAX_LINE_CHARS) errors.text = `Give 1 to ${MAX_LINE_CHARS} characters of an output line`;
  if (occurrence === undefined) errors.occurrence = 'This must be a whole number, 1 or more';
  if (errors.text !== undefined || occurrence === undefined) return { errors };
  return { at: { after_line: { text: input.text, occurrence } }, errors };
}

export function buildStartBranch(input: BranchFormInput, maxSeconds?: number): BranchFormResult {
  const trial = whole(input.trial, 0);
  const seeds = whole(input.seeds, 1, MAX_BRANCH_SEEDS);
  const moment = buildMoment(input);
  const options = readOptions(input, maxSeconds);
  const errors: BranchErrors = { ...moment.errors, ...options.errors };
  if (trial === undefined) errors.trial = 'Give the number of a trial of this run; the first is 0';
  if (seeds === undefined) errors.seeds = 'Seeds must be between 1 and 1,000';
  if (moment.at === undefined || trial === undefined || seeds === undefined || options.body === undefined) return { ok: false, errors };
  return { ok: true, body: { trial, at: moment.at, seeds, ...options.body } };
}
