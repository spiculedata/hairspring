import { MAX_SEARCH_CHARS, MIN_SEARCH_CHARS } from './searchText';

/** The words of the search box, in one place. */
export const SEARCH_LABEL = 'Search ids and names';
export const SEARCH_PLACEHOLDER = 'Run, failure, target, seed';
export const RESULTS_LABEL = 'Search results';
export const SEARCHING = 'Searching…';
export const NO_MATCHES = 'No matches.';
/** Where a phrase is looked for, for somebody who typed one here. */
export const OUTPUT_HINT = 'To search what programs printed, open a run and its Output tab.';
export const SOME_HIDDEN = 'Some results could not be shown.';
export const SEARCH_OFFLINE = 'Search is unavailable until the connection returns.';
export const MORE_NOTE = 'A group marked "more" has further matches than are listed. Type more of the id to narrow it.';

export const TOO_SHORT = `Type at least ${MIN_SEARCH_CHARS} characters.`;
export const BAD_CHARACTERS = `This box looks for ids and names, which have only letters, digits and _ - . : / in them. ${OUTPUT_HINT}`;
export const TOO_LONG = `Use at most ${MAX_SEARCH_CHARS} characters.`;

export const matchCount = (n: number): string => (n === 1 ? '1 match.' : `${n} matches.`);

export function tooManySearches(retryAfterMs: number | undefined): string {
  if (retryAfterMs === undefined) return 'Too many searches just now. Try again in a minute.';
  const seconds = Math.max(1, Math.ceil(retryAfterMs / 1000));
  return `Too many searches just now. Try again in ${seconds} ${seconds === 1 ? 'second' : 'seconds'}.`;
}

export const searchFailed = (reason: string): string => `Search failed: ${reason}`;
