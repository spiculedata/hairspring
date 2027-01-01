import { useEffect, useState, type ReactNode } from 'react';
import { api } from '../api';
import { useBranchPoints } from '../abilities';
import { Link } from '../components/Layout';
import { branchFormPath, failurePath, trialPath } from '../router';
import { CopyButtons } from '../share/CopyButton';
import { trialSummary } from '../share/summary';
import { type RerunWithoutFaults, useRunWithoutFaults, WithoutFaultsButton, WithoutFaultsNote } from '../timeline/RunWithoutFaults';
import type { FailureSummary } from '../types';
import type { RunContext } from './TrialHeader';
import type { TrialRow } from './types';

const FROM_A_MOMENT = 'Run other seeds from a moment of it';
const LINK_TEXT = 'Shortest failing steps for this run';
/** For a run whose failures are single seeds, with no steps to shorten. */
const STORED_TEXT = 'Open the first stored failure of this run';

/**
 * The run's first bundle failure, from the run's own detail. A failed lookup shows no link and no error: the
 * trial page is complete without it.
 */
function useRunFailure(runId: string): FailureSummary | undefined {
  const [failure, setFailure] = useState<FailureSummary>();
  useEffect(() => {
    setFailure(undefined);
    let current = true;
    api
      .run(runId)
      .then((d) => {
        const first = Array.isArray(d.failures) ? d.failures[0] : undefined;
        if (current && first !== undefined) setFailure(first);
      })
      .catch(() => undefined);
    return () => {
      current = false;
    };
  }, [runId]);
  return failure;
}

interface Props {
  runId: string;
  trial: TrialRow;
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
 * main button when it can be pressed; otherwise the main one is the way to the shortest steps.
 */
function Row({ failureHref, failureText, rerun, failed, children }: { failureHref: string | undefined; failureText: string; rerun?: RerunWithoutFaults; failed: boolean; children: ReactNode }) {
  const rerunLeads = failed && rerun?.canStart === true;
  return (
    <>
      <div className="row trial-actions">
        {rerun !== undefined && <WithoutFaultsButton rerun={rerun} main={rerunLeads} />}
        {failureHref !== undefined && <Link className={rerunLeads ? 'button secondary' : 'button'} to={failureHref}>{failureText}</Link>}
        {children}
      </div>
      {rerun !== undefined && <WithoutFaultsNote rerun={rerun} />}
    </>
  );
}

/** Only for a trial that had faults, so that another trial asks the server nothing more. */
function RowAfterFaults({ target, seed, ...rest }: { target: string | undefined; seed: string; failureHref: string | undefined; failureText: string; failed: boolean; children: ReactNode }) {
  return <Row {...rest} rerun={useRunWithoutFaults(target, seed)} />;
}

/** What a reader can do from a trial: run it without its faults, go to the run's bundle failure, copy the link or a summary with no program output. */
export function TrialActions({ runId, trial, context, target, hadFaults = false }: Props) {
  const failure = useRunFailure(runId);
  const failureHref = failure === undefined ? undefined : failurePath(failure.id);
  const failureText = failure?.shrunk_len === 0 ? STORED_TEXT : LINK_TEXT;
  const link = (): string => new URL(trialPath(runId, trial.seq) ?? window.location.pathname, window.location.href).href;
  const row = { failureHref, failureText, failed: trial.verdict === 'violation' };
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
  return hadFaults ? <RowAfterFaults {...row} target={target} seed={trial.seed}>{others}</RowAfterFaults> : <Row {...row}>{others}</Row>;
}
