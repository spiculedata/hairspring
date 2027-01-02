/** Every phrase about a run beside the earlier runs of its target. "Not seen" is never called fixed. */
import { absoluteTime } from '../format';
import { runStateEntry } from '../statusMap';
import type { Run } from '../types';
import { formatCount, plural } from '../wording';
import type { ComparedRun, EarlierWays, InRun, NotSeen, Seen, WayMark } from './earlierApi';

export const EARLIER_TITLE = 'Beside an earlier run';
export const CHOOSE_LABEL = 'Compare with';
export const NEWEST_OPTION = 'The newest earlier run with a result';
export const NOT_FIXED =
  'Not seen does not mean fixed. Other seeds can run into other failures, a rare failure can stay away, and a program can behave otherwise the next time.';
export const NO_EARLIER = 'No earlier finished run of this target is stored.';
export const NONE_WITH_RESULT = 'No earlier run of this target came to a result, so there is none to compare with unless you choose one.';
export const NOT_FINISHED = 'This run has not finished, so it may still fail in more ways.';
export const OPEN_THERE = 'Open its first trial';
export const NOT_BEFORE = 'Not seen before:';
export const PART_UNNAMED = 'Which part is not among the names listed.';
export const REFUSED = 'That run cannot be compared with. It may have been removed since this page was opened. Choose another.';
export const NOT_HERE = 'Not seen in this run:';

export const SEEN_LABEL: Record<Seen, string> = { new: 'New', not_before: 'Not seen before', before: 'Seen before', part: 'Seen before in part', not_known: 'Not known' };

/** What "not seen before" rests on: the complete earlier runs that can tell, and how many others there are. */
export function basisText(mark: WayMark, e: EarlierWays): string {
  const { runs, not_looked_at: left, in_part: part, complete } = e.earlier;
  const lost = complete - mark.complete;
  const unclear = runs - left - part - complete;
  const others = [
    ...(part > 0 ? [`${formatCount(part)} more ${part === 1 ? 'is' : 'are'} incomplete`] : []),
    ...(left > 0 ? [`${formatCount(left)} more ${left === 1 ? 'has' : 'have'} not been looked at`] : []),
    ...(lost > 0 ? [`${formatCount(lost)} more lost a report of ${lost === 1 ? 'its' : 'their'} properties`] : []),
    ...(unclear > 0 ? [`${formatCount(unclear)} more gave no clear result`] : []),
  ];
  return `In none of ${plural(mark.complete, 'complete earlier run', 'complete earlier runs')}${others.length > 0 ? `; ${others.join(', ')}` : ''}.`;
}

function unknownText(why: string | null, e: EarlierWays): string {
  const left = e.earlier.not_looked_at;
  switch (why) {
    case 'cannot_tell':
      return 'An earlier run ended with the same exit status, and what is stored does not tell whether it failed for the same reason.';
    case 'reports_missing':
      return 'Every complete earlier run lost a report of its properties, so this property may have failed there.';
    case 'runs_left':
      return `None of the earlier runs looked at is complete, and ${plural(left, 'other has', 'others have')} not been looked at.`;
    case 'in_part':
      return 'No earlier run is complete.';
    case 'no_answer':
      return 'No earlier run gave a clear result.';
    case 'too_many':
      return 'More failed together than is compared.';
    default:
      return 'The earlier runs do not tell whether this was seen before.';
  }
}

/** Of the rest only what is named was in no complete earlier run; of anything else it is not known. */
function partText(mark: WayMark, e: EarlierWays): string {
  const some = 'Some of what failed together was seen before.';
  const named = mark.complete > 0 && mark.guest.not_before.length > 0;
  return named ? `${some} What is named as not seen before was i${basisText(mark, e).slice(1)}` : some;
}

/** What a mark says beside its label, without the run it was first seen in. */
export function seenText(mark: WayMark, e: EarlierWays): string {
  switch (mark.seen) {
    case 'new':
      return `In none of the ${plural(e.earlier.runs, 'earlier run', 'earlier runs')}.`;
    case 'not_before':
      return basisText(mark, e);
    case 'part':
      return partText(mark, e);
    case 'not_known':
      return unknownText(mark.why, e);
    default:
      return '';
  }
}

/** What goes before the link to the first run that shows a way, and after it. */
export function firstText(mark: WayMark, e: EarlierWays): readonly [string, string] {
  const before = mark.first_seen?.whole_way ? 'First seen in run' : mark.seen === 'part' ? 'Part of it was first seen in run' : 'Each part of it was seen before, the earliest in run';
  const { not_looked_at: left, in_part: part } = e.earlier;
  const open = left > 0 ? 'older runs have not all been looked at' : part > 0 ? 'some earlier runs are not complete' : mark.complete < e.earlier.complete ? 'some earlier runs lost a report of their properties' : '';
  return [before, open === '' ? '.' : `, as far as is known: ${open}.`];
}

const IN_COMPARED: Record<InRun, string> = {
  yes: '',
  part: 'The run compared with had only part of it.',
  no: 'The run compared with did not have it.',
  not_known: 'Whether the run compared with had it is not known.',
};

/** Said only where it adds something: a way that no earlier run had is not in the one compared with either. */
export function comparedText(mark: WayMark): string {
  if (mark.in_compared === null || mark.seen === 'new' || mark.seen === 'not_before') return '';
  return mark.seen === 'not_known' && mark.in_compared !== 'no' ? '' : IN_COMPARED[mark.in_compared];
}

/** How much a run ran, which is what "seen" rests on. */
export function ranText(r: ComparedRun): string {
  const unclear = r.no_answer > 0 && r.trials_stored > 0 ? `, ${formatCount(r.no_answer)} without a clear result` : '';
  const stored = r.trials_stored === 0 ? ', none of them stored' : '';
  return `${plural(r.trials, 'seed', 'seeds')}${stored}${unclear}, ${plural(r.ways, 'way', 'ways')} of failing`;
}

const WHAT: Record<string, string> = { program: 'the program', environment: 'the environment', input: 'the program, machine or settings', settings: 'the settings', seeds: 'the seeds' };
const FIELDS: Record<string, string> = { backend: 'backend', budget: 'budget', mode: 'kind of run', faults: 'faults', start: 'starting point' };

function listed(e: EarlierWays, standing: string): string {
  const of = e.alike.filter((a) => a.standing === standing);
  const named = of.map((a) => {
    const fields = a.fields.map((f) => FIELDS[f] ?? f);
    return `${WHAT[a.what] ?? a.what}${fields.length > 0 ? ` (${fields.join(', ')})` : ''}`;
  });
  return named.length < 2 ? named.join('') : `${named.slice(0, -1).join(', ')} and ${named[named.length - 1]}`;
}

/** Whether the two runs can be compared, in up to three sentences. */
export function alikeText(e: EarlierWays): string[] {
  const [differs, unknown, same] = [listed(e, 'differs'), listed(e, 'not_known'), listed(e, 'same')];
  return [
    ...(differs !== '' ? [`Not the same in both runs: ${differs}. A difference in how they failed can come from that.`] : []),
    ...(unknown !== '' ? [`Not known to be the same: ${unknown}. It was not recorded, or not in full, in one or both runs.`] : []),
    ...(same !== '' ? [`The same in both runs: ${same}.`] : []),
  ];
}

/** What the answer could not look at, one sentence each. */
export function earlierNotes(e: EarlierWays): string[] {
  const { not_looked_at: left, in_part: part, goes_on } = e.earlier;
  const c = e.compared;
  const next = goes_on ? 'This page goes on with them.' : 'This page has stopped looking at the remaining earlier runs, because it could not save what it saw of them in this database.';
  return [
    ...(left > 0 ? [`${plural(left, 'earlier run has', 'earlier runs have')} not been looked at. ${next}`] : []),
    ...(part > 0 ? [`Not everything of ${plural(part, 'earlier run', 'earlier runs')} was stored or could be read, so a way that is in none of the others is not called new.`] : []),
    ...(c !== null && e.passed_over > 0
      ? [`${plural(e.passed_over, 'run', 'runs')} between that one and this one ${e.passed_over === 1 ? 'was' : 'were'} passed over: cancelled, ended by an error, run without faults, or started from a point of a trial.`]
      : []),
    ...(c !== null && !c.whole ? ['Not everything of the run compared with was stored or could be read, so more may be missing here than is listed.'] : []),
    ...(e.finished && !e.run.whole ? ['Not everything of this run was stored or could be read, so it is not known what it did not see.'] : []),
    ...(c !== null && c.ways > c.ways_compared ? [`Only the ${formatCount(c.ways_compared)} ways with the most trials of that run are compared.`] : []),
  ];
}

/** All that the run compared with did was there to compare. */
const allCompared = (c: ComparedRun): boolean => c.whole && c.ways <= c.ways_compared;

export function notSeenTitle(e: EarlierWays): string {
  const n = e.not_seen.length;
  if (n === 0) return e.compared !== null && allCompared(e.compared) ? 'Nothing of that run is missing here' : 'Nothing that was compared is missing here';
  const how = e.not_seen.every((w) => w.here === 'no') ? 'not seen' : 'not seen, or not known to be seen whole,';
  return `${plural(n, 'way', 'ways')} of failing of that run ${n === 1 ? 'was' : 'were'} ${how} in this run`;
}

/** One line for a reader who cannot see the comparison change. */
export const comparedStatus = (e: EarlierWays): string => (e.compared === null ? NONE_WITH_RESULT : `Compared with run ${e.compared.run_id}. ${notSeenTitle(e)}.`);

/** What to say when nothing is missing: a run without failures has nothing that could be. */
export function nothingMissing(c: ComparedRun): string {
  if (c.ways === 0) return c.whole && c.no_answer === 0 ? 'That run had no way of failing.' : 'That run has no stored way of failing.';
  return allCompared(c) ? 'Each way that run failed was seen in this run too.' : 'Each way that was compared was seen in this run too.';
}

export const HERE: Record<NotSeen['here'], string> = { no: 'Not seen here', part: 'Seen in part', not_known: 'Not known' };

export function thereText(n: NotSeen): string {
  const more = n.trials - n.seeds.length;
  return `${plural(n.trials, 'trial', 'trials')} of that run. ${n.trials === 1 ? 'Seed' : 'Seeds'} ${n.seeds.join(', ')}${more > 0 ? ` and ${formatCount(more)} more` : ''}.`;
}

/** Why it is not known whether this run failed in a way, or nothing when it is. */
export function unknownHereText(n: NotSeen): string {
  switch (n.why) {
    case 'cannot_tell':
      return 'This run ended with the same exit status, and what is stored does not tell whether it failed for the same reason.';
    case 'reports_missing':
      return 'This run lost a report of its properties, so this property may have failed here.';
    case 'going_on':
      return 'This run has not finished.';
    case 'in_part':
      return 'Not everything of this run was stored or could be read.';
    case 'no_answer':
      return 'This run gave no clear result.';
    case 'too_many':
      return 'More failed together than is compared.';
    default:
      return '';
  }
}

/** Whether the seeds that failed there ran here at all, and how they ended: without them, not seeing the failure says little. */
export function ranHereText(n: NotSeen, finished = true): string {
  const all = n.seeds.length;
  const so_far = finished ? '' : ' so far';
  const ran = n.seeds_ran_here;
  if (ran === null) return 'Whether these seeds ran in this run is not known.';
  if (ran === 0) return `${all === 1 ? 'This seed did not run' : 'None of these seeds ran'} in this run${so_far}, or ${all === 1 ? 'it' : 'they'} gave no clear result.`;
  const which = all === 1 ? 'This seed' : ran === all ? `All ${formatCount(all)} of the seeds listed` : `${formatCount(ran)} of the ${formatCount(all)} seeds listed`;
  return `${which} ran in this run too${ran < all ? ' and gave a clear result' : ''}${so_far}${endedText(ran, n.seeds_failed_here, n.here === 'no' ? 'failed in another way' : 'failed here')}.`;
}

/**
 * A seed that failed in another way can have stopped before this failure could show. That it was another way is known only when
 * this one was not seen here at all.
 */
function endedText(ran: number, failed: number | null, how: string): string {
  if (failed === null) return ', whatever came of it';
  if (failed === 0) return ran === 1 ? ' and passed' : ', and all of those passed';
  if (ran === 1) return ` and ${how}`;
  return failed >= ran ? `, and all of those ${how}` : `; ${formatCount(failed)} of them ${how}`;
}

export function runOption(r: Run): string {
  const { label } = runStateEntry(r.state);
  const state = label === 'Unknown' ? r.state : label.toLowerCase();
  return `${absoluteTime(r.created_at)}, ${state}, ${plural(r.trials, 'trial', 'trials')}, ${r.id}`;
}
