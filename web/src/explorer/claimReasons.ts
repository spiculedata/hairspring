/**
 * Why a run has no claim sentence, in plain words. The server's reasons use the terms of docs/guest-protocol.md; each one
 * known here is said for a reader who has not read that, with what can be done about it. The server's own words are always
 * shown beside these (NoClaim.tsx), and a reason not known here is shown as sent.
 */
export const NO_CLAIM_INTRO = 'Hairspring does not write a sentence about this run for you to quote.';
export const NO_CLAIM_LIVE = 'The run has not finished. Whether Hairspring can write a sentence about it to quote is known then.';
export const NO_CLAIM_EXACT = 'The exact reasons';

/** The start of the server's reason, and what it means to a reader. */
const PLAIN: readonly (readonly [string, string])[] = [
  [
    'label not declared',
    'Nothing records how much help the test had: what was known about a bug beforehand, and what was changed to make it show. No setting of the server records this yet. If you pass the result on, say it in your own words.',
  ],
  ['no trial was rated for properties', 'No trial sent a property report that can be rated.'],
  ['the rated-trial count is not recorded', 'The server did not store how many trials can be rated.'],
  ['a failure with no confirming replay', 'The failure has not been confirmed. Its page says whether that can be done here, and how.'],
  ['a failure has no ', 'A failure has no confirmation that counts. A trusted worker must see it fail again; where there are several, one other than the worker that reported it. Its page says whether it can be confirmed here, and how.'],
  ['some trials came from a worker that is not trusted', 'Some trials came from a worker that is not trusted. An administrator can mark a worker as trusted.'],
  ['no trial data was stored', 'No trials were stored for this run. A sweep stores them.'],
  ['the run did not complete', 'The run stopped before it was complete. Run the target again for a full result.'],
  ['this backend is experimental', 'The backend is experimental, so its runs are not used for such a sentence.'],
];

/** One plain sentence for each reason, in the server's order. */
export function plainReasons(withheld: readonly string[]): string[] {
  return withheld.map((reason) => PLAIN.find(([start]) => reason.startsWith(start))?.[1] ?? reason);
}
