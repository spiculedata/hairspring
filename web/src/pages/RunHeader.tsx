import type { ReactNode } from 'react';
import { Crumbs } from '../components/Crumbs';
import { GuestText } from '../components/GuestText';
import { Link } from '../components/Layout';
import { StatusBadge } from '../components/StatusBadge';
import { TimeStamp } from '../components/TimeStamp';
import { UpdatedAt } from '../components/UpdatedAt';
import { formatDuration } from '../format';
import { Term } from '../glossary/Term';
import { comparePath, failurePath, trialPath } from '../router';
import { ranWithoutFaults, timeLimitSecs } from '../runConfig';
import { BranchOf } from '../runRequest/MomentText';
import { readRequest } from '../runRequest/request';
import { SIMULATION_BACKEND } from '../startRunWording';
import { AgainLink } from '../runRequest/AgainLink';
import { RequestPanel } from '../runRequest/RequestPanel';
import type { FailureSummary, Run, RunCompletion } from '../types';
import { formatCount, plural } from '../wording';

const SET_UP_CHARS = 400;
const LIVE: ReadonlySet<string> = new Set(['queued', 'running']);
const FAULTS_LEFT_OUT = 'left out: the same seed with nothing done to its services';

function Fact({ term, children }: { term: ReactNode; children: ReactNode }) {
  return (
    <div>
      <dt>{term}</dt>
      <dd>{children}</dd>
    </div>
  );
}

/** How long a run that is going on has taken, and what it may take. The page reads the run again every second. */
function timeSoFar(run: Run, now: number): string | undefined {
  if (run.started_at === null || run.finished_at !== null) return undefined;
  const limit = timeLimitSecs(run);
  const soFar = `${formatDuration(Math.max(0, Math.floor((now - run.started_at) / 1000)) * 1000)} since it was first started`;
  return limit === undefined ? soFar : `${soFar}; time limit ${formatDuration(limit * 1000)}`;
}

export const startedAgain = (starts: number): string =>
  `${starts} times. Its worker was lost or its server stopped, so it began again at its first seed, with its whole time limit`;

interface HeaderProps {
  readonly run: Run;
  readonly completion: RunCompletion | undefined;
  readonly inputId: string | undefined;
  /** What the run is doing before its first trial; shown until then. */
  readonly setUp: string | undefined;
  readonly updatedAt: number | undefined;
  /** How many times the run was started, as far as its events say. */
  readonly starts?: number;
}

/** How far the run is. Only a simulation has steps of its own; for every other backend they are the trials again. */
function progressText(run: Run, live: boolean): string {
  const most = live ? readRequest(run)?.budget?.max_trials : undefined;
  const trials = most === undefined ? plural(run.trials, 'trial', 'trials') : `${formatCount(run.trials)} of at most ${plural(most, 'trial', 'trials')}`;
  const duration = run.started_at && run.finished_at ? `, ${formatDuration(run.finished_at - run.started_at)}` : '';
  return `${run.backend === SIMULATION_BACKEND ? `${plural(run.steps, 'step', 'steps')}, ` : ''}${trials}${duration}`;
}

/** Which run this is and how it stands: the trail, the title with its state, and one row of facts. The same on every tab. */
export function RunHeader({ run, completion, inputId, setUp, updatedAt, starts = 1 }: HeaderProps) {
  const time = timeSoFar(run, updatedAt ?? Date.now());
  return (
    <>
      <Crumbs trail={[{ label: 'Runs', to: '/runs' }, { label: run.target }]} />
      <h1>
        <span>{run.target}</span> <StatusBadge kind="run" state={run.state} trials={run.trials} completion={completion} />
      </h1>
      <BranchOf run={run} />
      <dl className="facts facts-row">
        <Fact term="Run"><code>{run.id}</code></Fact>
        <Fact term={<Term term="seed">Seed</Term>}><code>{run.seed}</code></Fact>
        <Fact term={<Term term="backend">Backend</Term>}>{run.backend}</Fact>
        {ranWithoutFaults(run) && <Fact term="Faults">{FAULTS_LEFT_OUT}</Fact>}
        {inputId !== undefined && <Fact term={<Term term="input-id">Input id</Term>}><code>{inputId}</code></Fact>}
        <Fact term="Progress">{progressText(run, LIVE.has(run.state))}</Fact>
        {time !== undefined && <Fact term="Time">{time}</Fact>}
        {starts > 1 && <Fact term="Started">{startedAgain(starts)}</Fact>}
        {setUp !== undefined && <Fact term="Now"><GuestText text={setUp} max={SET_UP_CHARS} expandable={false} /></Fact>}
        <Fact term="Created"><TimeStamp ms={run.created_at} /></Fact>
      </dl>
      <UpdatedAt at={updatedAt} />
      <RequestPanel run={run} />
    </>
  );
}

interface ActionsProps {
  readonly run: Run;
  readonly failures: readonly FailureSummary[];
  /** The sequence number of the first failing trial in judging order, when the run has stored one. */
  readonly firstFailing: number | undefined;
  /** Cancels the run; given only while it can be cancelled. */
  readonly onCancel: (() => void) | undefined;
}

/** What to do next with a run. The filled button is the failure, if there is one; a failure and its trial are one page, so there is one way to it. */
export function RunNextSteps({ run, failures, firstFailing, onCancel }: ActionsProps) {
  const failure = failures[0] === undefined ? undefined : failurePath(failures[0].id);
  const trial = firstFailing === undefined ? undefined : trialPath(run.id, firstFailing);
  return (
    <div className="actions">
      {failure !== undefined && <Link className="button" to={failure}>{failures.length === 1 ? 'Open the failure' : failures[0].seed === undefined ? 'Open a failure' : `Open the failure of seed ${failures[0].seed}`}</Link>}
      {failure === undefined && trial !== undefined && <Link className="button" to={trial}>Open the first failing trial</Link>}
      {onCancel !== undefined && <button type="button" className="secondary" onClick={onCancel}>Cancel run</button>}
      <Link to={comparePath(run.id)}>Compare with another run</Link>
      <AgainLink run={run} />
    </div>
  );
}
