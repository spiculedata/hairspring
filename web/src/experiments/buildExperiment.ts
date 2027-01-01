import type { ExecLimits } from '../me';
import { buildMoment, whole, type MomentErrors, type MomentInput } from '../savedPoint/branches';
import type { StartExperiment } from './experimentsApi';

/** The program and its arguments, as the server counts them. */
export const MAX_WORDS = 64;

export interface ExperimentInput extends MomentInput {
  readonly what: 'command' | 'copy';
  readonly program: string;
  /** One argument on each line. */
  readonly args: string;
  readonly path: string;
  readonly time: string;
  readonly output: string;
}

export type ExperimentField = 'program' | 'args' | 'path' | 'time' | 'output' | 'service' | keyof MomentErrors;
export type ExperimentErrors = Partial<Record<ExperimentField, string>>;
export type ExperimentFormResult = { readonly ok: true; readonly body: StartExperiment } | { readonly ok: false; readonly errors: ExperimentErrors };

const DEFAULT_TIME_MS = 5000;
const DEFAULT_OUTPUT_KIB = 64;

export const emptyInput = (limits: ExecLimits): ExperimentInput => ({
  what: 'command',
  program: '',
  args: '',
  path: '',
  time: String(Math.min(DEFAULT_TIME_MS, limits.max_time_ms)),
  output: String(Math.min(DEFAULT_OUTPUT_KIB, limits.max_output_kib)),
  by: 'line',
  text: '',
  occurrence: '1',
  count: '',
});

/** The empty choice of the picker, and what is said when it is still there. */
export const CHOOSE_SERVICE = 'Choose a service';

const between = (max: number): string => `This must be a whole number from 1 to ${max.toLocaleString('en-GB')}`;

/**
 * What to send. Each word goes as it was typed, spaces too: no shell will split or trim it. `service` is the chosen one of a Compose
 * project, empty when none is chosen yet, and undefined for a single program, where the server takes none.
 */
export function buildExperiment(trial: number, input: ExperimentInput, limits: ExecLimits, service?: string): ExperimentFormResult {
  const moment = buildMoment(input);
  const errors: ExperimentErrors = { ...moment.errors, ...(service === '' ? { service: CHOOSE_SERVICE } : {}) };
  const where = service === undefined ? {} : { service };
  if (input.what === 'copy') {
    if (!input.path.startsWith('/')) errors.path = 'Give the whole path of the file, starting with /';
    if (moment.at === undefined || Object.keys(errors).length > 0) return { ok: false, errors };
    return { ok: true, body: { trial, at: moment.at, ...where, copy: input.path } };
  }
  const args = input.args.split(/\r?\n/).filter((line) => line !== '');
  const time_ms = whole(input.time, 1, limits.max_time_ms);
  const output_kib = whole(input.output, 1, limits.max_output_kib);
  if (input.program.trim() === '') errors.program = 'Say which program to run';
  if (args.length + 1 > MAX_WORDS) errors.args = `There can be at most ${MAX_WORDS - 1} arguments`;
  if (time_ms === undefined) errors.time = between(limits.max_time_ms);
  if (output_kib === undefined) errors.output = between(limits.max_output_kib);
  if (moment.at === undefined || time_ms === undefined || output_kib === undefined || Object.keys(errors).length > 0) return { ok: false, errors };
  return { ok: true, body: { trial, at: moment.at, ...where, command: [input.program, ...args], time_ms, output_kib } };
}
