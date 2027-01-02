import { ApiError } from '../api';
import { escapeGuest } from '../guest/escape';
import { formatCount, plural } from '../wording';
import type { ServiceChoice, ServiceEnd, Standing } from './serviceChoice';
import { MAX_LISTED, type ExperimentEnd, type ExperimentState } from './experimentsApi';

export const TITLE = 'Experiments';
export const LEAD =
  'Run one command, or read one file, in a copy of this trial’s machine at a moment you choose. The stored trial and its verdict do not change.';
export const RECORD_NOTE =
  'An experiment is a record of its own: who asked, when, for what and how it ended. It is not a run, a trial or a failure, and it is in no count and no rate.';
export const FORM_SUMMARY = 'Run a command or read a file';
export const FORM_LABEL = 'Start an experiment';
export const WHAT_LEGEND = 'What to do';
export const DO_COMMAND = 'Run a command';
export const DO_COPY = 'Read a file';
export const PROGRAM_LABEL = 'Program';
export const PROGRAM_HINT = 'For example /bin/ls. It runs as root, beside the program under test. No shell reads it.';
export const ARGS_LABEL = 'Arguments, one on each line';
export const ARGS_HINT = 'A line is one argument, with its spaces. Empty lines are left out. For a shell, run /bin/sh with -c on the first line and the command on the second.';
/** In a Compose project the command is not root's, unless the service is. */
export const PROGRAM_HINT_IN_SERVICE = 'For example /bin/ls. It runs as the user of the service, with its files and its environment. No shell reads it.';
export const PATH_LABEL = 'Path of the file in the guest';
export const PATH_LABEL_IN_SERVICE = 'Path of the file, as the service sees it';
export const LINE_HINT_IN_PROJECT = 'Each line starts with the name of its service, as in “web: ready”.';
export const pathHint = (maxBytes: number): string => `One regular file of at most ${sizeOf(maxBytes)}. You can save it afterwards; this page does not open it.`;
export const TIME_LABEL = 'Time limit in milliseconds, by the clock of the machine';
export const OUTPUT_LABEL = 'Output limit in KiB';
export const NO_SECRETS = 'Do not type a password or a key: what you type is stored as it is, every admin can read it, and it stays when the run is removed.';
export const COST_NOTE = 'The trial is run again up to the moment and checked first, so this takes about as long as three trials, and first the set-up of the machine, often some minutes, when the server keeps no save. It cannot be cancelled.';
export const START = 'Start the experiment';
export const STARTING = 'Starting…';
export const STARTED = 'Started. Its record is the first one below.';
export const CHECKING = 'Asking the server whether this trial can be used…';
export const LIST_LABEL = 'Experiments with this trial';
export const NONE = 'No experiment has been made with this trial.';
export const NOT_ENABLED = 'New experiments are off on this server; those made before can only be read. The server starts them when it is run with “hairspring serve --allow-exec” and has workers of its own (“--workers” above 0).';
export const CANNOT_USE = 'No experiment can be made with this trial:';
export const NO_SERVICES = 'This trial is of a Compose project, and the server does not say which services it has, so nothing can be started here. It may be unable to read the project’s file.';
export const NO_TARGET = 'This server does not have the target of this trial, so nothing can be started here. The target may have been removed or renamed.';
export const LIST_CUT = `The server lists the newest ${MAX_LISTED} experiments of a run, so older ones of this trial may be missing.`;
export const COMMAND_TITLE = 'Command';
export const FILE_TITLE = 'File';
export const SERVICE_TITLE = 'Service';
export const SHOW_ANSWER = 'Show the output';
export const SHOW_FILE = 'Get the file';
export const HIDE_ANSWER = 'Hide it';
export const ASKING_ANSWER = 'Asking for the answer…';
export const NOW = 'Now';
export const HOW_ENDED = 'How it ended';
export const NOT_DONE = 'Not done:';
export const ENDED_IN_ERROR = 'Ended with an error:';
export const RUNNING = 'Running. The trial is run again up to the moment first.';
export const SAVE_FILE = 'Save the file';
export const NO_OUTPUT = 'The command wrote nothing.';
export const MORE_LINES = 'Show more lines';
export const UNTRUSTED = 'What follows is what the guest said.';
export const INTERRUPTED = 'No end was recorded, for example because the server was stopped. What it did is not known.';
export const UNKNOWN_END = 'It ended, but this page cannot read how. Reload the page: the server may have been updated.';

export const STATE_WORDS: Readonly<Record<ExperimentState, string>> = { running: 'Running', ended: 'Ended', interrupted: 'Interrupted' };
export const STREAM_WORDS = { out: 'out', err: 'err' } as const;

export function sizeOf(bytes: number): string {
  const MIB = 1024 * 1024;
  if (bytes >= MIB && bytes % MIB === 0) return `${bytes / MIB} MiB`;
  return plural(bytes, 'byte', 'bytes');
}

export const keptFor = (secs: number): string =>
  `What a command prints and what a file holds are never stored. The server keeps the last few for about ${plural(Math.max(1, Math.round(secs / 60)), 'minute', 'minutes')}, and every admin can read them.`;

export const GONE = 'The server no longer keeps the answer. It is never stored, so only the record is left.';

const NAME_CHARS = 128;
const endWords = (end: ServiceEnd): string => ('code' in end ? `exit code ${end.code}` : `signal ${end.signal}`);

function standingWords(s: Standing): string {
  switch (s.kind) {
    case 'before': return ` (had ended, ${endWords(s.end)})`;
    case 'during': return ` (ended in this trial, ${endWords(s.end)})`;
    case 'killed': return ' (killed by a fault in this trial)';
    case 'test': return ' (the test)';
    case 'none': return '';
  }
}

/** One choice of the picker. An option holds text only, so the name is escaped here as GuestText would. */
export const serviceOption = ({ name, standing }: ServiceChoice): string =>
  `${escapeGuest(name, NAME_CHARS).segments.map((part) => part.text).join('')}${standingWords(standing)}`;

const NOT_RUNNING = 'The server refuses a service that is not running, but finds that out only after the trial was run again.';

/** What the stored trial says against the chosen service. The page refuses nothing: the server decides. */
export function serviceNote(s: Standing | undefined): string | undefined {
  if (s?.kind === 'before') return `This service did its work and had ended before the test started, so it is not running at any moment of the trial. ${NOT_RUNNING}`;
  if (s?.kind === 'during' || s?.kind === 'killed') {
    const how = s.kind === 'during' ? 'ended by itself' : 'was killed by a fault and not started again';
    return `This service ${how} in this trial. The page does not say whether that was before the moment you choose. ${NOT_RUNNING}`;
  }
  return undefined;
}

type Done = Extract<ExperimentEnd, { kind: 'done' }>;

/** How a command ended. The code is only told, never judged. */
export function commandEnd(end: Done): string {
  const how = end.signal > 0 ? `Ended by signal ${end.signal}` : `Exit code ${end.code}, the command’s own`;
  return [
    end.late ? `Stopped at its time limit (${how.charAt(0).toLowerCase()}${how.slice(1)})` : how,
    end.cut ? 'it wrote more than the output limit, and the rest is missing' : `${plural(end.bytes, 'byte', 'bytes')} of output`,
  ].join('; ');
}

export function fileEnd(end: Done): string {
  const size = plural(end.bytes, 'byte', 'bytes');
  if (end.cut || end.late) return `Not read whole: ${size} came.`;
  return end.bytes === 0 ? 'The file is empty.' : `Read whole: ${size}.`;
}

export const linesShown = (shown: number, all: number): string => `The first ${formatCount(shown)} of ${plural(all, 'line', 'lines')} are shown.`;

export const notRead = (n: number): string =>
  `${plural(n, 'record', 'records')} of this run cannot be read by this page, so ${n === 1 ? 'it is' : 'they are'} not listed. Reload the page: the server may have been updated.`;

const NOT_KNOWN = 'It is not known whether the experiment was started. Look at the list below before you start it again.';

/** Why a start failed. Only a refusal (4xx) says that nothing was started: after any other failure the server may have started it. */
export function startFailedText(e: unknown): string {
  if (!(e instanceof ApiError)) return `${NOT_KNOWN} The server could not be reached: ${e instanceof Error ? e.message : String(e)}`;
  if (e.status < 400 || e.status > 499) return `${NOT_KNOWN} The answer was: ${e.message}`;
  if (e.status === 429) {
    const wait = e.retryAfterMs === undefined ? 'Try again shortly' : `Try again in about ${plural(Math.max(1, Math.ceil(e.retryAfterMs / 1000)), 'second', 'seconds')}`;
    return `Not started, and not queued: ${e.message.replace(/; try again shortly$/, '')}. ${wait}.`;
  }
  return `Not started: ${e.message}`;
}
