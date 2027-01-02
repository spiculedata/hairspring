import type { MeState } from '../me';

export const trustLabel = (trusted: boolean, name: string): string => (trusted ? `Stop trusting ${name}` : `Trust ${name}`);
export const trustQuestion = (trusted: boolean, name: string): string => `${trustLabel(trusted, name)}?`;
export const trustEffect = (trusted: boolean): string =>
  trusted
    ? 'What it reports from now on is labelled as unverified and can back no claim. What it reported while it was trusted stays as it is. But one of the server’s own workers is trusted again when the server starts.'
    : 'What it reports from now on can back a claim. Trust a worker only when you know who runs it: the server cannot check what it reports. What it has already reported stays unverified.';
export const trustConfirm = (trusted: boolean): string => (trusted ? 'Stop trusting this worker' : 'Trust this worker');
export const TRUST_SAVING = 'Saving…';
export const TRUST_NOT_NOW = 'Not now';
export const trustFailed = (name: string, why: string): string => `The trust of ${name} was not changed: ${why}`;

const TRUST_MEANS = 'Claims need trusted workers. Data from an untrusted worker is shown, labelled as unverified.';

/** What trust is, and who can change it here. */
export function trustNote(me: MeState): string {
  if (me.status !== 'ready') return `${TRUST_MEANS} An administrator sets trust.`;
  if (me.me.can.admin) return `${TRUST_MEANS} A change counts for what the worker reports afterwards.`;
  return `${TRUST_MEANS} An administrator can change it on this page. Your role is ${me.me.role}.`;
}
