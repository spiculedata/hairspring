/** Adding up the pages of a search, and what may be said from them. Every function returns a new value. */
import type { OutputHit, OutputHitsPage, OutputRead, OutputRun, OutputSeedsPage, OutputTrial, TextState, TrialGroup } from './types';

export interface SeedsSoFar {
  readonly run: OutputRun;
  readonly read: OutputRead;
  readonly trials: readonly OutputTrial[];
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
    cursor: page.next_cursor ?? undefined,
  };
}

export function addHits(before: HitsSoFar | undefined, page: OutputHitsPage): HitsSoFar {
  return { hits: [...(before?.hits ?? []), ...page.hits], cursor: page.next_cursor ?? undefined };
}

export const trialsWith = (s: SeedsSoFar, group: TrialGroup, text: TextState): readonly OutputTrial[] =>
  s.trials.filter((t) => t.group === group && t.text === text);

export const countOf = (s: SeedsSoFar, text: TextState): number => s.trials.filter((t) => t.text === text).length;

/** Trials the run says it ran that have no stored row, so nothing about them can be searched. */
export const notStored = (run: OutputRun): number => Math.max(0, run.trials_run - run.trials_stored);

/** Whether there was something to read and all of it was read: only then does "no line has it" speak for the run. */
export function readEverything(s: SeedsSoFar): boolean {
  return s.cursor === undefined && s.run.finished && notStored(s.run) === 0 && s.read.trials > 0 && s.read.searched === s.read.trials;
}
