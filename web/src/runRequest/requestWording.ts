import { levelText } from '../abilityRows/words';
import { faultKindsText } from '../services/servicesWording';
import { SEARCH_LABEL, SWEEP_LABEL } from '../startRunWording';
import type { RequestKind, StoredFaults } from './request';

export const REQUEST_TITLE = 'What was asked for';
export const NOT_STORED = 'This run was stored without its settings.';
export const LIMITS_NOTE = 'The limits are as the server accepted them. A run can end before it reaches one.';
export const LIMITS_NOT_STORED = 'not stored';
export const MOMENT_NOT_READ = 'an earlier trial; this page cannot read which';

export const KIND_TEXT: Readonly<Record<RequestKind, string>> = {
  search: SEARCH_LABEL,
  sweep: SWEEP_LABEL,
  'without-faults': 'One seed again without the faults',
  'from-a-moment': 'Other seeds from a moment of a trial',
};

/** The faults a run had, as the target's configuration names them. */
export function storedFaultsText(f: StoredFaults): string {
  const services = Object.entries(f.services ?? {}).map(([name, level]) => `; ${name}: ${level}`);
  return `${faultKindsText(f.kinds) ?? 'no kinds'}${levelText(f.level)}${services.join('')}`;
}

export const AGAIN = 'Run again with these settings';
export const AGAIN_TARGET_ONLY = 'Start a run of this target';

export const SAME_SEEDS = 'The same seeds run again, on the target as it is configured now. Clear the seed to use new ones.';
export const ONLY_TARGET = ' was stored without its settings, so only the target is filled in.';
export const runGone = (id: string): string => `This server has no run ${id}, so nothing is filled in.`;
export const targetGone = (name: string): string => `This server no longer has the target ${name}, so this run cannot be started again here.`;
export const START_ANOTHER = 'Start another run';
export const noFaultsNow = (target: string): string => `${target} has no faults now, so there are none to leave out.`;
export const WITHOUT_FAULTS_LEAD = ' was one seed with nothing done to the services of its target.';
export const withoutFaultsButton = (seed: string): string => `Run seed ${seed} again without the faults`;
export const STARTING = 'Starting…';
export const BRANCH_LEAD = ' began at a moment of an earlier trial. A run like it is started from the page of the run that trial is in.';
export const branchLink = (trial: number): string => `Run other seeds from a moment of trial ${trial}`;

/** What a list says of a run that began from a moment of an earlier trial. */
export const IS_A_BRANCH = 'Branch';
export const branchOfText = (trial: number, runId: string): string => `Branch of trial ${trial} of ${runId}`;
/** A moment that was given by its place in the machine's own count, which says nothing to a person. */
export const MOMENT_BY_COUNT = 'at a moment given by its count';
