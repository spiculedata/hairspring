import type { StripCode } from '../seeds/strip';
import { codeLabel, formatCount, plural } from '../wording';
import type { PointLine } from './pointModel';

export const POINT_TITLE = 'Where the seeds start';
export const POINT_NAME = 'Saved point';
export const POINT_DETAIL = 'The machine was saved once, before any seed was used.';
export const POINT_LIST_LABEL = 'Seeds that start from the saved point';
export const POINT_CAPTION = 'The seeds of this run start from this one saved point. There are no other points in this run.';
export const POINT_GROUPED = 'This run has many seeds, so those with the same result share a line.';
export const POINT_FIRST_FAILURES = 'The first failures have lines of their own.';
export const POINT_INFRA_NOTE = 'A seed with an infrastructure error may never have started.';
export const POINT_EXCLUDED_NOTE = 'A seed with no failure seen is not counted in any rate, because this backend does not report properties.';
export const POINT_WAITING = 'No results are stored yet. This backend stores them when the run ends.';
export const POINT_NONE_STORED = 'This run holds no stored results, so there is nothing to draw. A run that was cancelled or ended in an error may have none.';
export const POINT_SHOW = 'Show them';

export function noTree(backend: string): string {
  return `The ${backend} backend does not start its seeds from a shared saved point, so there is no tree to draw.`;
}

/** The result in words. This backend's trials are stored outside every rate, so one without a failure is not said to have held. */
export const resultLabel = (code: StripCode): string => (code === 'e' ? 'no failure seen' : codeLabel(code));

export function lineName(line: PointLine): string {
  if (line.kind === 'group') return line.more ? `${formatCount(line.count)} more` : plural(line.count, 'seed', 'seeds');
  return line.seed === undefined ? `Trial ${line.seq}` : `Seed ${line.seed}`;
}

export function pointTruncated(shown: number): string {
  return `Only the first ${formatCount(shown)} trials are drawn.`;
}
