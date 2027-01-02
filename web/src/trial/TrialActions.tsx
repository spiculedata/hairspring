import type { ReactNode } from 'react';
import { useBranchPoints } from '../abilities';
import { Link } from '../components/Layout';
import { branchFormPath, failurePath, trialPath } from '../router';
import { CopyButtons } from '../share/CopyButton';
import { trialSummary } from '../share/summary';
import { type RerunWithoutFaults, useRunWithoutFaults, WithoutFaultsButton, WithoutFaultsNote } from '../timeline/RunWithoutFaults';
import type { RunContext } from './TrialHeader';
import type { TrialRow } from './types';

const FROM_A_MOMENT = 'Run other seeds from a moment of it';
const FAILURE_TEXT = 'Open its stored failure';
const NOT_STORED = 'The server names no stored failure for this trial, so there is nothing to replay or confirm here. A run stores only some of its failures.';

interface Props {
  runId: string;
  trial: TrialRow;
  /** The failure stored for this very trial; null when there is none, undefined when the server does not say. */
  failureId?: string | null;
  context: RunContext | undefined;
  /** The run's target, once it is known. */
  target?: string;
  /** Faults were planned for this trial, and its seed alone is the same trial. */
  hadFaults?: boolean;
}

/** The way to the form that runs other seeds from inside this trial, for a target that can. */
function FromAMoment({ runId, seq, target }: { runId: string; seq: number; target: string }) {
  const to = branchFormPath(runId, seq);
  return useBranchPoints(target) && to !== undefined ? <Link className="button secondary" to={to}>{FROM_A_MOMENT}</Link> : null;
}

/**
 * The row itself. For a failed trial that had faults, the first question is whether it fails without them, so that is the
 * main button when it can be pressed; otherwise the main one is the way to its stored failure.
 */
function Row({ failureHref, rerun, failed, children }: { failureHref: string | undefined; rerun?: RerunWithoutFaults; failed: boolean; children: ReactNode }) {
  const rerunLeads = failed && rerun?.canStart === true;
  return (
    <>
      <div className="row trial-actions">
        {rerun !== undefined && <WithoutFaultsButton rerun={rerun} main={rerunLeads} />}
        {failureHref !== undefined && <Link className={rerunLeads ? 'button secondary' : 'button'} to={failureHref}>{FAILURE_TEXT}</Link>}
        {children}
      </div>
      {rerun !== undefined && <WithoutFaultsNote rerun={rerun} />}
    </>
  );
}

/** Only for a trial that had faults, so that another trial asks the server nothing more. */
function RowAfterFaults({ target, seed, ...rest }: { target: string | undefined; seed: string; failureHref: string | undefined; failed: boolean; children: ReactNode }) {
  return <Row {...rest} rerun={useRunWithoutFaults(target, seed)} />;
}

/** What a reader can do from a trial: run it without its faults, go to its stored failure, copy the link or a summary. */
export function TrialActions({ runId, trial, failureId, context, target, hadFaults = false }: Props) {
  const failed = trial.verdict === 'violation';
  const failureHref = failureId == null ? undefined : failurePath(failureId);
  const link = (): string => new URL(trialPath(runId, trial.seq) ?? window.location.pathname, window.location.href).href;
  const row = { failureHref, failed };
  const others = (
    <>
      {target !== undefined && <FromAMoment runId={runId} seq={trial.seq} target={target} />}
      <CopyButtons
        items={[
          { label: 'Copy link', text: link },
          {
            label: 'Copy summary',
            text: () =>
              trialSummary({
                runId,
                target,
                trial,
                link: link(),
                completionLabel: context?.completionLabel,
                stoppedAtFirstFailure: context?.stoppedAtFirstFailure === true,
              }),
          },
        ]}
      />
    </>
  );
  return (
    <>
      {hadFaults ? <RowAfterFaults {...row} target={target} seed={trial.seed}>{others}</RowAfterFaults> : <Row {...row}>{others}</Row>}
      {failed && failureId === null && <p className="muted">{NOT_STORED}</p>}
    </>
  );
}
