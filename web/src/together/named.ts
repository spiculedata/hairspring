import type { TrialDetailResponse } from '../trial/types';

/** The service that a message such as `service web ended with code 3` is about. Untrusted: it is only compared with names. */
export const serviceIn = (message: string): string | undefined => /^service (\S+) /.exec(message)?.[1];

/** The shortest quoted text that is looked for: a shorter one is in lines it does not come from. */
const MIN_QUOTED = 4;

/** What a message quotes in double quotes, each on its own. */
export const quotesIn = (message: string): ReadonlySet<string> =>
  new Set([...message.matchAll(/"([^"\n]+)"/g)].map((m) => m[1].trim()).filter((q) => q.length >= MIN_QUOTED));

/** Whether a kept output has a line that the message quotes whole. */
export function isQuotedIn(text: string, message: string): boolean {
  const quotes = quotesIn(message);
  return quotes.size > 0 && text.split('\n').some((l) => quotes.has(l.trim()));
}

/** The number of the service that the message of a failed trial names, when its output was kept apart. */
export function namedService({ trial, output_services: services }: TrialDetailResponse): number | undefined {
  const name = trial.verdict === 'violation' ? serviceIn(trial.guest.reason) : undefined;
  return name === undefined ? undefined : services?.find((s) => s.guest.name === name)?.service;
}
