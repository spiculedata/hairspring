import type { ReactNode } from 'react';
import { useBranchPoints, type Refusals } from '../abilities';
import { ErrorLine } from '../components/ErrorLine';
import { Link } from '../components/Layout';
import { ReplayVerdict } from '../components/ReplayVerdict';
import { useMe } from '../meStore';
import { OtherMachineNote, ReplayAnyway } from '../replay/ReplayAnyway';
import type { Replay } from '../replay/useReplay';
import { branchFormPath } from '../router';
import { useRunWithoutFaults, WithoutFaultsButton, WithoutFaultsNote, type RerunWithoutFaults } from '../timeline/RunWithoutFaults';
import * as w from './sideWording';

interface Props {
  readonly runId: string;
  readonly target?: string;
  readonly failed: boolean;
  /** Set once the trial is known. */
  readonly seq?: number;
  /** The seed, when faults were planned for the trial and the seed alone is the same trial. */
  readonly faultySeed?: string;
  /** Replays of its stored failure, when there is one. */
  readonly replay?: Replay;
  readonly refusals: Refusals;
  /** A failed trial for which the server says that no failure is stored. */
  readonly notStored: boolean;
}

/** The ways to run it again: the one that stands under the answer, and the section with the others. Each is left out when there is none. */
export interface Again {
  readonly action?: ReactNode;
  readonly section?: ReactNode;
}

function ReplayAnswer({ replay }: { replay: Replay }) {
  const { result, error, machineChanged, going } = replay;
  return (
    <>
      {going !== undefined && <p className="muted" role="status">{w.REPLAY_GOING}</p>}
      {error !== undefined && <ErrorLine message={error} />}
      {machineChanged !== undefined && <ReplayAnyway reason={machineChanged} pending={going === 'anyway'} onReplay={() => void replay.runAnyway()} />}
      {result?.ran === false && (
        <p role="status">
          Nothing was run: the bundle was recorded on another backend than this target's. This does not show the bug is fixed.
        </p>
      )}
      {result !== undefined && result.ran !== false && (
        <>
          <ReplayVerdict replay={result} />
          <OtherMachineNote replay={result} />
        </>
      )}
    </>
  );
}

function ReplayAction({ replay, main }: { replay: Replay; main: boolean }) {
  return (
    <div className="case-action">
      <button ref={replay.button} type="button" className={main ? undefined : 'secondary'} aria-disabled={replay.going !== undefined} onClick={() => void replay.run()}>
        {replay.going === 'replay' ? w.REPLAYING : w.REPLAY}
      </button>
      <p className="muted">{w.REPLAY_NOTE}</p>
      <ReplayAnswer replay={replay} />
    </div>
  );
}

function RerunAction({ rerun, main, failed }: { rerun: RerunWithoutFaults; main: boolean; failed: boolean }) {
  return (
    <div className="case-action">
      <WithoutFaultsButton rerun={rerun} main={main} />
      <WithoutFaultsNote rerun={rerun} plain={failed ? undefined : w.WITHOUT_FAULTS_PLAIN} />
    </div>
  );
}

/**
 * One button is filled and stands under the answer: for a failed trial that had faults the first question is whether it fails
 * without them; otherwise it is the replay. Who may do nothing with a failure is told so once.
 */
export function useAgain({ runId, target, failed, seq, faultySeed, replay, refusals, notStored }: Props): Again {
  const me = useMe();
  const role = me.status === 'ready' && !me.me.can.run ? me.me.role : undefined;
  const without = useRunWithoutFaults(faultySeed === undefined ? undefined : target, faultySeed ?? '');
  const branchPoints = useBranchPoints(target);
  const moment = branchPoints && seq !== undefined && role === undefined ? branchFormPath(runId, seq) : undefined;
  // A button is drawn once it is clear which one leads, so that none moves away from under the keyboard.
  const isSettled = me.status !== 'loading' && without !== 'unknown' && refusals.isPending !== true;
  const rerun = role === undefined && without !== 'unknown' ? without : undefined;
  const canReplay = isSettled && replay !== undefined && refusals.replay === undefined && role === undefined;
  const rerunLeads = failed && rerun?.canStart === true;
  const replayLeads = canReplay && !rerunLeads;
  const notes = [
    ...(role !== undefined && failed ? [w.roleNote(role)] : []),
    ...(notStored ? [w.NOT_STORED] : []),
    ...(replay !== undefined && refusals.replay !== undefined ? [refusals.replay] : []),
  ];
  const hasMore = notes.length > 0 || (rerun !== undefined && !rerunLeads) || (canReplay && !replayLeads) || moment !== undefined;
  return {
    action: rerunLeads ? <RerunAction rerun={rerun} main failed /> : replayLeads ? <ReplayAction replay={replay} main /> : undefined,
    section: hasMore ? (
      <section aria-labelledby="again-title">
        <h2 id="again-title" tabIndex={-1}>{w.AGAIN_TITLE}</h2>
        {notes.map((n) => (
          <p key={n}>{n}</p>
        ))}
        {rerun !== undefined && !rerunLeads && <RerunAction rerun={rerun} main={false} failed={failed} />}
        {canReplay && !replayLeads && <ReplayAction replay={replay} main={false} />}
        {moment !== undefined && (
          <div className="case-action">
            <Link className="button secondary" to={moment}>{w.FROM_A_MOMENT}</Link>
          </div>
        )}
      </section>
    ) : undefined,
  };
}
