/** Adding up the pages of a search, and what may be said from them. Every function returns a new value. */
import type { OutputHit, OutputHitsPage, OutputRead, OutputRun, OutputSeedsPage, OutputTrial, TextState, TrialGroup } from './types';

export interface SeedsSoFar {
  readonly run: OutputRun;
  readonly read: OutputRead;
  readonly trials: readonly OutputTrial[];
  /** Why the pages read so far cannot say that no trial has the text, from the first that could not; null when all were read. */
  readonly unread: string | null;
  /** Where the search goes on; undefined once it has reached the last trial. */
  readonly cursor?: string;
}

export interface HitsSoFar {
  readonly hits: readonly OutputHit[];
  readonly cursor?: string;
}

function addRead(a: OutputRead, b: OutputRead): OutputRead {
  return {
    trials: a.trials + b.trials,
    searched: a.searched + b.searched,
    searched_in_part: a.searched_in_part + b.searched_in_part,
    not_kept: a.not_kept + b.not_kept,
    over_allowance: a.over_allowance + b.over_allowance,
    unreadable: a.unreadable + b.unreadable,
  };
}

export function addSeeds(before: SeedsSoFar | undefined, page: OutputSeedsPage): SeedsSoFar {
  return {
    run: page.run,
    read: before === undefined ? page.read : addRead(before.read, page.read),
    trials: [...(before?.trials ?? []), ...page.trials],
    unread: before?.unread ?? page.unread,
    cursor: page.next_cursor ?? undefined,
  };
}

export function addHits(before: HitsSoFar | undefined, page: OutputHitsPage): HitsSoFar {
  return { hits: [...(before?.hits ?? []), ...page.hits], cursor: page.next_cursor ?? undefined };
}

export const trialsWith = (s: SeedsSoFar, group: TrialGroup, text: TextState): readonly OutputTrial[] =>
  s.trials.filter((t) => t.group === group && t.text === text);

export const countOf = (s: SeedsSoFar, text: TextState): number => s.trials.filter((t) => t.text === text).length;

/** Whether there was something to read and the server read all of it, to the last page. */
export function readEverything(s: SeedsSoFar): boolean {
  return s.cursor === undefined && s.unread === null && s.read.trials > 0;
}
