import type { RoleName } from '../me';

/** Every phrase of the part beside the evidence: what can be done with a failure or a trial. */
export const WITHOUT_FAULTS_PLAIN = 'The same seed, with nothing done to the services.';
export const AGAIN_TITLE = 'Run it again';
export const KEEP_TITLE = 'Keep and share';
export const REPLAY = 'Replay';
export const REPLAYING = 'Replaying…';
export const REPLAY_GOING = 'The server is replaying the failure.';
export const REPLAY_NOTE = 'Runs the stored bundle once more on this server and says whether it fails.';
export const FROM_A_MOMENT = 'Run other seeds from a moment of it';
export const NOT_STORED = 'The server names no stored failure for this trial, so there is nothing to replay or confirm here. A run stores only some of its failures.';
export const BUNDLE_SUMMARY = 'What is in the bundle';
export const BUNDLE_NOTE = 'What is needed to run this failing trial again, and what it was made from. You do not have to read it: Download bundle saves it, to keep or to give to somebody else.';
export const roleNote = (role: RoleName): string =>
  `Your role (${role}) can read this page, but cannot replay or confirm a failure, or start a run. Ask an administrator for the run role.`;

export const TRIAL_LOADING = 'Loading what its trial recorded…';
export const TRIAL_NOT_KEPT = 'No record of this trial is stored, so its output and what happened in it cannot be shown. The stored failure and its bundle are kept.';
export const TRIAL_NOT_NAMED = 'The server does not say which trial this failure is from, so its output and what happened in it are not shown here. Its run can have them.';
export const TRIAL_NOT_LOADED = 'what its trial recorded';
export const END_HINT = 'Press a line to see what was recorded with it.';
export const END_TITLE = 'The end of the trial, from its bundle';
export const stepsLead = (shortest: number, original: number): string =>
  original > shortest ? `The ${shortest === 1 ? 'one step that still fails' : `${shortest} steps that still fail`}, shortened from ${original}.` : `${shortest === 1 ? 'One step' : `${shortest} steps`}.`;
export const MESSAGE_SUMMARY = 'The message as recorded';
