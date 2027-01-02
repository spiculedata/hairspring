import type { ReactNode } from 'react';
import { api } from '../api';
import { Link } from '../components/Layout';
import { LoadFailed, Loading } from '../components/Notices';
import { branchFormPath, isRunId, runPath, START_PATH } from '../router';
import type { Run, Target } from '../types';
import { usePolling } from '../usePolling';
import { AgainWithoutFaults } from './AgainWithoutFaults';
import { filledIn, type Asked } from './filledIn';
import { readRequest, type Moment } from './request';
import * as w from './requestWording';
import './runRequest.css';

const RETRY_MS = 5000;

interface Props {
  /** The address's query string, which can name a run (`?from=`). */
  readonly search: string;
  readonly targets: readonly Target[];
  /** The longest time limit this server gives a run; undefined until it is known, because the form is filled in only once. */
  readonly maxSeconds: number | undefined;
  /** The start form, filled in when a run is given. */
  readonly children: (asked: Asked | undefined) => ReactNode;
}

const Another = () => <p><Link to={START_PATH}>{w.START_ANOTHER}</Link></p>;
const RunName = ({ run }: { run: Run }) => <Link to={runPath(run.id)}>{run.id}</Link>;

function BranchAgain({ run, from }: { run: Run; from: Moment | undefined }) {
  const to = from === undefined ? undefined : branchFormPath(from.runId, from.trial);
  return (
    <>
      <p className="filled-in">The run <RunName run={run} />{w.BRANCH_LEAD}</p>
      {to !== undefined && from !== undefined && <p><Link className="button" to={to}>{w.branchLink(from.trial)}</Link></p>}
      <Another />
    </>
  );
}

function Filled({ run, targets, maxSeconds, children }: { run: Run; maxSeconds: number } & Pick<Props, 'targets' | 'children'>) {
  const target = targets.find((t) => t.name === run.target);
  const request = readRequest(run);
  if (target === undefined) {
    return (
      <>
        <p className="note filled-in">{w.targetGone(run.target)}</p>
        <Another />
      </>
    );
  }
  if (request === undefined) {
    const asked: Asked = { target: run.target, mode: 'search', seedText: '', trialsText: '', secondsText: '', budget: undefined };
    return (
      <>
        <p className="note filled-in">The run <RunName run={run} />{w.ONLY_TARGET}</p>
        {children(asked)}
      </>
    );
  }
  if (request.kind === 'from-a-moment') return <BranchAgain run={run} from={request.from} />;
  if (request.kind === 'without-faults') {
    return (
      <>
        <p className="filled-in">The run <RunName run={run} />{w.WITHOUT_FAULTS_LEAD}</p>
        <AgainWithoutFaults target={target} request={request} />
        <Another />
      </>
    );
  }
  const { asked, notes } = filledIn({ run, request, target, maxSeconds });
  return (
    <>
      <p className="filled-in">
        Filled in from the run <RunName run={run} />.{asked.seedText !== '' && ` ${w.SAME_SEEDS}`}
      </p>
      {notes.map((n) => (
        <p key={n} className="note filled-in">{n}</p>
      ))}
      {children(asked)}
    </>
  );
}

function Loaded({ id, targets, maxSeconds, children }: { id: string } & Omit<Props, 'search'>) {
  const detail = usePolling(() => api.run(id), RETRY_MS, () => true);
  if (detail.data !== undefined && maxSeconds !== undefined) return <Filled run={detail.data.run} targets={targets} maxSeconds={maxSeconds}>{children}</Filled>;
  if (detail.notFound) {
    return (
      <>
        <p className="note filled-in">{w.runGone(id)}</p>
        {children(undefined)}
      </>
    );
  }
  if (detail.error === undefined) return <Loading what="the settings of the run" />;
  return (
    <>
      <LoadFailed what="the settings of the run" message={detail.error} network={detail.networkError} />
      <Another />
    </>
  );
}

/** Puts the settings of the run that the address names into the start form, or says why they cannot be used. Without one it is only the form. */
export function FromRun({ search, targets, maxSeconds, children }: Props) {
  const id = new URLSearchParams(search).get('from') ?? '';
  return isRunId(id) ? <Loaded key={id} id={id} targets={targets} maxSeconds={maxSeconds}>{children}</Loaded> : <>{children(undefined)}</>;
}
