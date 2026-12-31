import { useEffect, useState } from 'react';
import { api } from '../api';
import { useBranchPoints } from '../abilities';
import { Link } from '../components/Layout';
import { branchFormPath, failurePath, trialPath } from '../router';
import { CopyButtons } from '../share/CopyButton';
import { trialSummary } from '../share/summary';
import type { RunContext } from './TrialHeader';
import type { TrialRow } from './types';

const FROM_A_MOMENT = 'Run other seeds from a moment of it';
const LINK_TEXT = 'Shortest failing steps for this run';

/**
 * The id of the run's first bundle failure, from the run's own detail. A failed lookup shows no link and no error: the
 * trial page is complete without it.
 */
function useRunFailureId(runId: string): string | undefined {
  const [id, setId] = useState<string>();
  useEffect(() => {
    setId(undefined);
    let current = true;
    api
      .run(runId)
      .then((d) => {
        const first = Array.isArray(d.failures) ? d.failures[0] : undefined;
        if (current && first !== undefined) setId(first.id);
      })
      .catch(() => undefined);
    return () => {
      current = false;
    };
  }, [runId]);
  return id;
}

interface Props {
  runId: string;
  trial: TrialRow;
  context: RunContext | undefined;
  /** The run's target, once it is known. */
  target?: string;
}

/** The way to the form that runs other seeds from inside this trial, for a target that can. */
function FromAMoment({ runId, seq, target }: { runId: string; seq: number; target: string }) {
  const to = branchFormPath(runId, seq);
  return useBranchPoints(target) && to !== undefined ? <Link className="button secondary" to={to}>{FROM_A_MOMENT}</Link> : null;
}

/** What a reader can do from a trial: go to the run's bundle failure, copy the link, copy a summary with no program output. */
export function TrialActions({ runId, trial, context, target }: Props) {
  const failureId = useRunFailureId(runId);
  const failureHref = failureId === undefined ? undefined : failurePath(failureId);
  const link = (): string => new URL(trialPath(runId, trial.seq) ?? window.location.pathname, window.location.href).href;
  return (
    <div className="row trial-actions">
      {failureHref !== undefined && <Link className="button" to={failureHref}>{LINK_TEXT}</Link>}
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
    </div>
  );
}
