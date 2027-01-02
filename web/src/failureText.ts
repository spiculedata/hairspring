/**
 * Said of reruns. The backend counts one only when it failed in the same way: the same kind, the same properties, and the same exit status,
 * standard output and events. Any other may have failed too, so the rest are not said to have passed.
 */
export const againText = (again: number, of: number): string => `failed in the same way, with the same standard output, in ${again} of ${of} reruns`;
export const REST_OF_RERUNS = 'The rest did not fail, failed differently or gave no answer.';

/**
 * A stored failure's message as a person reads it. The Hermit backend writes its own frame round what the program did:
 * "property violated at sched-seed 3 (WHAT); WORD 3/3", and lists cut the line before WHAT ends. Here WHAT comes first, and
 * the count is in words. It counts the reruns with the same failing properties, exit status, standard output and reported
 * events; of the others the message does not say whether they failed. A message of any other form is shown as it is stored.
 */
const FRAMED = /^(?:property violated|(deadlock)) at sched-seed (\d+) \((.*)\); repro\w+ (\d+)\/(\d+)(.*)$/s;
/** What a backend writes for a property that failed (`PropertyFailure::describe`): its kind and name, how often and where, and what it says. */
const PROPERTY = /^[a-z_]+ '([^']+)' was (false|reached) \d+ time\(s\)(?: \(proc [^)]*\))?(?:: (.*))?$/s;

export interface FailureText {
  /** What failed. Untrusted text. */
  readonly what: string;
  /** The seed and how often the reruns failed in the same way; undefined when the message does not say. */
  readonly how: string | undefined;
  /** The reruns of the run itself: how many of them failed in the same way. */
  readonly reruns: { readonly same: number; readonly of: number } | undefined;
  /** The backend said more of the reruns than their count. */
  readonly saysMore?: boolean;
}

/** `isFramed` is false where the backend is known to write no frame: then a message that looks like one is the program's own. */
export function failureText(message: string, isFramed = true): FailureText {
  const m = isFramed ? FRAMED.exec(message) : null;
  if (m === null) return { what: message, how: undefined, reruns: undefined };
  const [, deadlock, seed, what, again, of, rest] = m;
  return {
    what: deadlock === undefined ? what : `deadlock: ${what}`,
    how: `Seed ${seed}. It ${againText(Number(again), Number(of))}${rest}.${Number(again) < Number(of) ? ` ${REST_OF_RERUNS}` : ''}`,
    reruns: { same: Number(again), of: Number(of) },
    saysMore: rest.trim() !== '',
  };
}

/**
 * What failed, as a headline. The text of a property says what should be true, so alone it reads as the opposite of what
 * happened: the headline says first that it did not hold. Any other text stays as it is.
 */
export function headline(what: string): string {
  const m = PROPERTY.exec(what);
  if (m === null) return what;
  const [, name, how, says] = m;
  const broken = `${name} ${how === 'false' ? 'did not hold' : 'was reached, and should not be'}`;
  return says === undefined || says === '' ? broken : `${broken}: ${says}`;
}

/** For a line of a list: how many reruns failed in the same way, when it was not all of them. */
export function rerunsMark({ reruns }: FailureText): string | undefined {
  return reruns === undefined || reruns.same >= reruns.of ? undefined : `(failed in the same way in ${reruns.same} of ${reruns.of} reruns)`;
}
