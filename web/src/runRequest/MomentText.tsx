import { GuestText } from '../components/GuestText';
import { Link } from '../components/Layout';
import { trialPath } from '../router';
import type { Run } from '../types';
import { formatCount } from '../wording';
import { readRequest, type Moment } from './request';
import { MOMENT_BY_COUNT, MOMENT_NOT_READ } from './requestWording';

/** The trial and the moment of it that a branch began from, with the way to that trial. */
export function MomentText({ moment }: { moment: Moment }) {
  const to = trialPath(moment.runId, moment.trial);
  const name = `Trial ${moment.trial} of run ${moment.runId}`;
  return (
    <>
      {to === undefined ? name : <Link to={to}>{name}</Link>}
      {', '}
      {'after_line' in moment.at ? (
        <>
          right after the line <code><GuestText text={moment.at.after_line.text} /></code>
          {moment.at.after_line.occurrence > 1 && ` (match ${formatCount(moment.at.after_line.occurrence)})`}
        </>
      ) : (
        <span title={`${formatCount(moment.at.branches)} processor branches after the save`}>{MOMENT_BY_COUNT}</span>
      )}
    </>
  );
}

/** One line that says a run is a branch, and of what; nothing for any other run. */
export function BranchOf({ run }: { run: Run }) {
  const request = readRequest(run);
  if (request?.kind !== 'from-a-moment') return null;
  return (
    <p className="branch-of">
      <strong>A branch.</strong> Its trials were to begin at a moment of an earlier one: {request.from === undefined ? MOMENT_NOT_READ : <MomentText moment={request.from} />}
    </p>
  );
}
