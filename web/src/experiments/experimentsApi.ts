/**
 * Experiments: one command run, or one file read out, in a copy of a trial's machine. This file has every call to the server
 * about them, and the checks of what it answers; nothing is drawn or worded here.
 */
import { request, requestBlob, unreadableAnswer } from '../api';
import { isAt, type PointAt } from '../savedPoint/branches';

/** What was asked for. Its texts are what a person typed. */
export type Asked = { readonly at: PointAt; /** Only in a Compose project: where it was done. */ readonly service?: string } & ({ readonly command: readonly string[] } | { readonly copy: string });

export type ExperimentState = 'running' | 'ended' | 'interrupted';

/** One record. `end` is as the server gave it; `endOf` reads it. */
export interface Experiment {
  readonly id: string;
  readonly run_id: string;
  readonly trial: number;
  readonly who: string;
  readonly request: Asked;
  readonly started_at: number;
  readonly finished_at: number | null;
  readonly end: Readonly<Record<string, unknown>> | null;
  readonly state: ExperimentState;
}

/** A line of the guest's. Untrusted text. */
export interface AnswerLine {
  readonly stream: 'out' | 'err';
  readonly text: string;
}

export interface ExperimentAnswer {
  readonly experiment: Experiment;
  /** Absent once the server no longer keeps it, and when there is none. */
  readonly answer?: { readonly lines: readonly AnswerLine[]; readonly file_bytes: number };
  /** Why there is no answer. */
  readonly error?: string;
}

export interface ExperimentList {
  /** Whether one can be started on this server now. */
  readonly enabled: boolean;
  readonly experiments: readonly Experiment[];
  /** How many records this page could not read. They are left out of `experiments`. */
  readonly unreadable?: number;
}

export type StartExperiment = { readonly trial: number; readonly at: PointAt; /** Only for a Compose project, and needed there. */ readonly service?: string } & (
  | { readonly command: readonly string[]; readonly time_ms: number; readonly output_kib: number }
  | { readonly copy: string }
);

/** The most records one list has. */
export const MAX_LISTED = 100;

const STATES: readonly unknown[] = ['running', 'ended', 'interrupted'];
const isObject = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const isText = (v: unknown): v is string => typeof v === 'string';
const isNumber = (v: unknown): v is number => typeof v === 'number' && Number.isFinite(v);

function isAsked(v: unknown): v is Asked {
  if (!isObject(v) || !isAt(v.at) || !(v.service === undefined || isText(v.service))) return false;
  return isText(v.copy) || (Array.isArray(v.command) && v.command.length > 0 && v.command.every(isText));
}

function isExperiment(v: unknown): v is Experiment {
  if (!isObject(v) || v.experiment !== true || !isAsked(v.request) || !STATES.includes(v.state)) return false;
  if (![v.id, v.run_id, v.who].every(isText) || !isNumber(v.trial) || !isNumber(v.started_at)) return false;
  return (v.finished_at === null || isNumber(v.finished_at)) && (v.end === null || isObject(v.end));
}

const isLine = (v: unknown): v is AnswerLine => isObject(v) && (v.stream === 'out' || v.stream === 'err') && isText(v.text);

function isAnswer(v: unknown): v is ExperimentAnswer {
  if (!isObject(v) || !isExperiment(v.experiment) || !(v.error === undefined || isText(v.error))) return false;
  if (v.answer === undefined) return true;
  return isObject(v.answer) && isNumber(v.answer.file_bytes) && Array.isArray(v.answer.lines) && v.answer.lines.every(isLine);
}

/** One record that cannot be read does not hide the others: it is counted. */
function listOf(v: unknown): ExperimentList | undefined {
  if (!isObject(v) || typeof v.enabled !== 'boolean' || !Array.isArray(v.experiments)) return undefined;
  const experiments = v.experiments.filter(isExperiment);
  return { enabled: v.enabled, experiments, unreadable: v.experiments.length - experiments.length };
}

const ofRun = (runId: string): string => `/api/runs/${encodeURIComponent(runId)}/experiments`;
const one = (id: string): string => `/api/experiments/${encodeURIComponent(id)}`;

export const experimentsApi = {
  list: async (runId: string): Promise<ExperimentList> => {
    const list = listOf(await request<unknown>(ofRun(runId)));
    if (list === undefined) throw unreadableAnswer('the experiments');
    return list;
  },
  /** Answers once it is recorded and started; the work goes on. */
  start: async (runId: string, body: StartExperiment): Promise<Experiment> => {
    const answer = await request<unknown>(ofRun(runId), { method: 'POST', body: JSON.stringify(body) });
    if (!isObject(answer) || !isExperiment(answer.experiment)) throw unreadableAnswer('the experiment');
    return answer.experiment;
  },
  get: async (id: string): Promise<ExperimentAnswer> => {
    const body = await request<unknown>(one(id));
    if (!isAnswer(body)) throw unreadableAnswer('the experiment');
    return body;
  },
  /** The bytes of a file that was read out. They are only ever saved, never opened in the page, so no type is taken from the answer. */
  file: async (id: string): Promise<Blob> => new Blob([await requestBlob(`${one(id)}/file`)], { type: 'application/octet-stream' }),
};

/** How an experiment ended. `unknown` is an end this page cannot read. */
export type ExperimentEnd =
  | { readonly kind: 'done'; readonly code: number; readonly signal: number; readonly bytes: number; readonly cut: boolean; readonly late: boolean; readonly sha256?: string }
  | { readonly kind: 'not_done'; readonly why: string }
  | { readonly kind: 'error'; readonly why: string }
  | { readonly kind: 'unknown' };

export function endOf(end: NonNullable<Experiment['end']>): ExperimentEnd {
  if (isText(end.error)) return { kind: 'error', why: end.error };
  if (isText(end.not_done) && isText(end.why)) return { kind: 'not_done', why: end.why };
  const { code, signal, bytes, cut, late, file_sha256 } = end;
  if (!isNumber(code) || !isNumber(signal) || !isNumber(bytes) || typeof cut !== 'boolean' || typeof late !== 'boolean') return { kind: 'unknown' };
  return { kind: 'done', code, signal, bytes, cut, late, ...(isText(file_sha256) ? { sha256: file_sha256 } : {}) };
}

/** The exact place that was reached, when the end says so. */
export function reached(e: Experiment): number | null {
  const branches = e.end?.branches;
  return isNumber(branches) && branches > 0 ? branches : null;
}
