import { useRef, type RefObject } from 'react';
import { useSharesStart } from '../abilities';
import { LoadFailed } from '../components/Notices';
import { longestRunSecs, startAccess } from '../me';
import { useMe } from '../meStore';
import { trialFromHash, useHash } from '../router';
import { usePolling } from '../usePolling';
import { BranchList, BranchPlace } from './BranchList';
import { branchesApi, isGoingOn, type RunPoints } from './branches';
import * as w from './branchWording';
import { SavedPointPanel, type PointRoot } from './SavedPointPanel';
import { StartBranchForm } from './StartBranchForm';
import './branches.css';

const POLL_MS = 5000;

/** Once nothing in the answer can change, there is nothing to ask for again. */
const settled = (live: boolean, p: RunPoints): boolean => !live && !p.branches.some(isGoingOn);

function Branches({ points, start, broughtFor }: { points: RunPoints; broughtFor: RefObject<string | undefined>; start: React.ComponentProps<typeof StartBranchForm>['start'] }) {
  const me = useMe();
  const trial = trialFromHash(useHash());
  return (
    <section className="branches" aria-labelledby="branches-title">
      <h2 id="branches-title">{w.BRANCHES_TITLE}</h2>
      <p>{w.BRANCHES_LEAD}</p>
      <BranchList branches={points.branches} total={points.branch_count} />
      {points.available && (
        <details key={trial} open={trial !== undefined}>
          <summary>{w.FORM_SUMMARY}</summary>
          <StartBranchForm start={start} access={startAccess(me)} maxSeconds={longestRunSecs(me)} trial={trial} broughtFor={broughtFor} />
        </details>
      )}
    </section>
  );
}

function WithPoints({ runId, backend, live, broughtFor }: { runId: string; backend: string; live: boolean; broughtFor: RefObject<string | undefined> }) {
  const { data, error, reload } = usePolling(() => branchesApi.points(runId), POLL_MS, (p) => settled(live, p));
  const of = data?.branch_of ?? undefined;
  // A target without branch points says nothing of them: a run of it looks as it always did.
  const shown = data !== undefined && (data.available || data.branches.length > 0);
  const rootOf = (): PointRoot | undefined => {
    if (data === undefined) return w.ROOT_NOT_KNOWN;
    if (of !== undefined) return w.branchRoot(of);
    return data.branches.length > 0 ? { caption: w.ROOT_WITH_BRANCHES } : undefined;
  };
  return (
    <>
      {of !== undefined && (
        <p className="branch-of">
          {'This run is a branch: '}
          <BranchPlace branch={of} />
        </p>
      )}
      <SavedPointPanel runId={runId} backend={backend} live={live} root={rootOf()} />
      {error !== undefined && <LoadFailed what="the run's branches" message={error} />}
      {shown && (
        <Branches
          points={data}
          broughtFor={broughtFor}
          start={async (body) => {
            await branchesApi.start(runId, body);
            reload();
          }}
        />
      )}
    </>
  );
}

/** The run page's saved points: the one its seeds start from and, for a target that has them, the points inside its trials. */
export function RunPointsPanel(props: { runId: string; backend: string; live: boolean }) {
  const broughtFor = useRef<string | undefined>(undefined);
  return useSharesStart(props.backend) ? <WithPoints key={`${props.runId}:${props.live}`} {...props} broughtFor={broughtFor} /> : null;
}
