import type { ReactNode } from 'react';
import { GuestText } from '../components/GuestText';
import { Link } from '../components/Layout';
import { StatusBadge } from '../components/StatusBadge';
import { TimeStamp } from '../components/TimeStamp';
import { Term } from '../glossary/Term';
import { runPath } from '../router';
import type { TrialRow } from '../trial/types';

const NOT_CONFIRMED_YET = 'not confirmed yet';
const HOW_CHARS = 400;

const Fact = ({ name, children }: { name: ReactNode; children: ReactNode }) => (
  <div>
    <dt>{name}</dt>
    <dd>{children}</dd>
  </div>
);

function exitText(t: TrialRow): string {
  if (t.signal !== null) return `signal ${t.signal}`;
  if (t.timed_out) return 'timed out';
  return t.exit_code === null ? 'no exit status' : `exit code ${t.exit_code}`;
}

interface Props {
  readonly runId: string;
  readonly trial?: TrialRow;
  readonly seed?: string;
  readonly finding?: string;
  /** What the message says of the reruns of the run itself. */
  readonly how?: string;
  readonly recordedAt?: number;
}

/** The facts that name a trial, in one quiet row under the answer. */
export function CaseFacts({ runId, trial, seed, finding, how, recordedAt }: Props) {
  return (
    <>
      {finding !== undefined && (
        <Fact name="Confirmation">
          <StatusBadge kind="finding" status={finding} />
          {finding === 'candidate' && <span className="muted"> {NOT_CONFIRMED_YET}</span>}
        </Fact>
      )}
      {seed !== undefined && <Fact name={<Term term="seed">Seed</Term>}>{seed}</Fact>}
      {trial !== undefined && <Fact name="Trial">{trial.seq}</Fact>}
      <Fact name="Run">
        <Link to={runPath(runId)}>
          <code>{runId}</code>
        </Link>
      </Fact>
      {trial !== undefined && (
        <Fact name="Ended with">{exitText(trial)}{trial.report_missing && ', no property report'}</Fact>
      )}
      {trial?.rated === false && <Fact name={<Term term="rated-trial">Counts in a rate</Term>}>no</Fact>}
      {recordedAt !== undefined && (
        <Fact name="Recorded">
          <TimeStamp ms={recordedAt} />
        </Fact>
      )}
      {how !== undefined && (
        <Fact name="In its run">
          <GuestText text={how} max={HOW_CHARS} />
        </Fact>
      )}
    </>
  );
}
