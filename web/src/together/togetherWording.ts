/** Every phrase of the output of all services in one order. Text of the program is never in here. */
import { seconds } from '../timeline/model';
import { formatCount, plural, TEST_SERVICE } from '../wording';
import type { Stretch } from './model';

export const ALL_SERVICES = 'All services';
export const BOTH_STREAMS = 'stdout and stderr';
export const LIST_LABEL = 'Output of all services with the events of the trial';
export const NAMED = 'named in the message';
export const ORDER_SUMMARY = 'How sure the order of these lines is';
/** What the order rests on, and what it does not show. */
export const ORDER_NOTE =
  'Lines are in the order in which they reached the machine’s console. Two things are certain: the lines of one stream are in the order they were written, and each line was written before the machine noted any event below it. ' +
  'The rest is not. The end of a service is noted a moment after it happened, so a line just above an end can be a result of it. A line can be older than events above it, much older when its line end came late. Of lines from different services between the same two events, the record does not show which was written first.';
export const ORDER_UNKNOWN = 'The record of this trial does not say in which order its services wrote, so they are shown one at a time.';
export const ORDER_WRONG = 'The order in the record of this trial does not fit its lines, so its services are shown one at a time.';
export const NOT_LOADED = 'The output of all services together could not be loaded, so they are shown one at a time:';
export const LOADING = 'Loading the output of all services…';
export const NOTHING = 'No line or event is left with this choice.';
export const DOWNLOAD_HINT = 'Choose a service to download its output.';
export const NO_SUCH_SERVICE = 'The address names a service that this trial does not have.';
export const noSuchLine = (stream: string, line: number): string => ` ${stream} has no line ${formatCount(line)} in the kept output.`;
export const MOMENT = 'Other seeds were run from here';
export const MOMENTS_NOT_LOADED = 'It could not be looked up whether other seeds were run from a moment of this trial.';
export const unplacedText = (n: number): string =>
  `${plural(n, 'moment', 'moments')} from which other seeds were run ${n === 1 ? 'has' : 'have'} no place here, because the line before ${n === 1 ? 'it' : 'them'} is not in the kept output exactly once, or output of its service is missing. The run’s page lists ${n === 1 ? 'it' : 'them'}.`;
export const besideText = (n: number): string =>
  `${plural(n, 'moment', 'moments')} from which other seeds were run ${n === 1 ? 'has' : 'have'} no place here, because an event comes, or may come, right after the line before ${n === 1 ? 'it' : 'them'}, and the record does not show which came first. The run’s page lists ${n === 1 ? 'it' : 'them'}.`;

const UNORDERED: Readonly<Record<NonNullable<Stretch['unordered']>, string>> = {
  services: 'Which service wrote first is not certain.',
  streams: 'Which of stdout and stderr came first is not certain.',
};

/** By when the lines of a stretch had been written, and what is not known of their order. */
export function stretchText({ before, unordered }: Pick<Stretch, 'before' | 'unordered'>): string {
  const by = before === undefined ? 'Written before the trial ended.' : before === 0 ? 'Written before the test started.' : `Written before ${seconds(before)}.`;
  return unordered === undefined ? by : `${by} ${UNORDERED[unordered]}`;
}

export function endOfTest(exitCode: number | null, signal: number | null): string | undefined {
  if (signal !== null) return `${TEST_SERVICE} was ended by signal ${signal}`;
  return exitCode === null ? undefined : `${TEST_SERVICE} ended with exit code ${exitCode}`;
}

export function trimmedText(earlier: number, later: number): string {
  const parts = [earlier > 0 ? `${formatCount(earlier)} earlier` : undefined, later > 0 ? `${formatCount(later)} later` : undefined];
  return `${parts.filter((p) => p !== undefined).join(' and ')} ${earlier + later === 1 ? 'line or event is' : 'lines and events are'} not shown. Choose a service, or only matching lines, to see more of them.`;
}
