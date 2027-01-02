/**
 * A stored failure's message as a person reads it. The Hermit backend writes its own frame round what the program did:
 * "property violated at sched-seed 3 (WHAT); WORD 3/3", and lists cut the line before WHAT ends. Here WHAT comes first, and
 * the count is in words. It counts the reruns with the same failing properties, exit status, standard output and reported
 * events; of the others the message does not say whether they failed. A message of any other form is shown as it is stored.
 */
const FRAMED = /^(?:property violated|(deadlock)) at sched-seed (\d+) \((.*)\); repro\w+ (\d+)\/(\d+)(.*)$/s;

const THE_REST = ' The rest did not fail, failed differently or gave no answer.';

export interface FailureText {
  /** What failed. Untrusted text. */
  readonly what: string;
  /** The seed and how many reruns failed in the same way; undefined when the message does not say. */
  readonly how: string | undefined;
  /** The two numbers of that count. */
  readonly reruns: { readonly same: number; readonly of: number } | undefined;
}

export function failureText(message: string): FailureText {
  const m = FRAMED.exec(message);
  if (m === null) return { what: message, how: undefined, reruns: undefined };
  const [, deadlock, seed, what, same, of, rest] = m;
  const reruns = { same: Number(same), of: Number(of) };
  return {
    what: deadlock === undefined ? what : `deadlock: ${what}`,
    how: `Seed ${seed}. It failed in the same way, with the same standard output, in ${same} of ${of} reruns${rest}.${reruns.same < reruns.of ? THE_REST : ''}`,
    reruns,
  };
}

/** For a line of a list: how many reruns failed in the same way, when it was not all of them. */
export function rerunsMark({ reruns }: FailureText): string | undefined {
  return reruns === undefined || reruns.same >= reruns.of ? undefined : `(failed in the same way in ${reruns.same} of ${reruns.of} reruns)`;
}
