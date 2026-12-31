import { runStateEntry, type Tone } from './statusMap';
import type { RunCompletion } from './types';
import { formatCount } from './wording';

export interface RunOutcomeInput {
  /** The run's state as the server sends it. */
  readonly state: string;
  /** Trials the run has stored (`Run.trials`). */
  readonly trials: number;
  /** The run header's completion. Absent until the property page has loaded, and in the run list, which has none. */
  readonly completion?: RunCompletion;
}

export interface RunOutcome {
  readonly label: string;
  /** What the label covers, such as "2 of 30 planned trials". Absent for states that make no claim about trials. */
  readonly scope?: string;
  readonly tone: Tone;
  /** The server's own word, for a tooltip, so the plainer label never hides it. */
  readonly title: string;
}

export const NO_FAILURE_SEEN = 'No failure seen';
export const STOPPED_EARLY = 'Stopped early';
export const NO_TRIALS_RUN = 'No trials run';
export const FINISHED = 'Finished';
export const STOPPED_AT_FIRST_FAILURE = 'Stopped at first failure';

const trialsPhrase = (n: number): string => `${formatCount(n)} ${n === 1 ? 'trial' : 'trials'}`;

/** "2 of 30 planned trials" for a run its time or step limit cut short. None when every planned trial ran first. */
function limitedScope(completion: RunCompletion | undefined): string | undefined {
  if (completion?.kind !== 'time_or_step_limited') return undefined;
  const { trials_run: run, trials_budget: budget } = completion;
  return budget > 0 && run < budget ? `${formatCount(run)} of ${formatCount(budget)} planned trials` : undefined;
}

/**
 * The outcome shown for a run. A run the server calls `passed` is never shown as "passed": that reads as a clean bill
 * of health. "No failure seen" needs two things: the run's completion is known and it finished, and at least one trial
 * ran. Until the completion is known the label is the neutral "Finished". The word "planned" is used only when the
 * server sent a planned count (a run cut short by a time or step limit). Every other state comes from the status table; one it does not know is a neutral "Unknown".
 * The tone is neutral as well: green would say that all is well, and the trials that ran do not show that.
 * An inconclusive run that a limit cut short keeps its word and also says how much of the plan ran, which is often why.
 */
export function runOutcome({ state, trials, completion }: RunOutcomeInput): RunOutcome {
  const title = `Server state: ${state}`;
  const limited = limitedScope(completion);
  if (state === 'inconclusive' && limited !== undefined) return { ...runStateEntry(state), scope: limited, title };
  if (state !== 'passed') return { ...runStateEntry(state), title };
  const stopped = (scope: string): RunOutcome => ({ label: STOPPED_EARLY, scope, tone: 'idle', title });
  switch (completion?.kind) {
    case 'running':
      return { ...runStateEntry('running'), title };
    case 'stopped_at_first_failure':
      return { label: STOPPED_AT_FIRST_FAILURE, tone: 'bad', title };
    case 'aborted':
    case 'ended_early':
    case 'digest_allowance_used_up':
    case 'rows_refused':
      return stopped(trialsPhrase(trials));
    case 'time_or_step_limited':
      if (limited !== undefined) return stopped(limited);
      break;
    case 'complete':
      break;
    default:
      // Not known yet (no completion loaded) or not a kind this browser knows: neutral, never "No failure seen".
      return trials === 0
        ? { label: NO_TRIALS_RUN, tone: 'idle', title }
        : { label: FINISHED, scope: trialsPhrase(trials), tone: 'idle', title };
  }
  if (trials === 0) return { label: NO_TRIALS_RUN, tone: 'idle', title };
  return { label: NO_FAILURE_SEEN, scope: trialsPhrase(trials), tone: 'idle', title };
}
