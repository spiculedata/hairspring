import { useRefusals } from '../abilities';
import { CheckTable } from '../components/CheckTable';
import { FailureConfirmation, useFailureChecks } from '../components/FailureConfirmation';
import { Loading, LoadFailed } from '../components/Notices';
import { useReportSubject } from '../PageStatus';
import { FailureSteps } from '../pages/FailureSteps';
import { useReplay } from '../replay/useReplay';
import { failurePath, trialPath } from '../router';
import { canLeaveOut } from '../timeline/model';
import { navItems } from '../trial/navItems';
import { NamedSectionContext, useIsOver } from '../trial/TrialNav';
import type { TrialDetailResponse } from '../trial/types';
import { useRun, useRunContext } from '../trial/useTrial';
import type { FailureDetail, ReplayResult } from '../types';
import { answerOf } from './answer';
import { CaseFacts } from './CaseFacts';
import { CaseFrame } from './CaseFrame';
import { KeepAndShare } from './KeepAndShare';
import { RecordedTrial } from './RecordedTrial';
import { useAgain } from './RunAgain';
import * as w from './sideWording';
import { hasFrame, hasSteps as isStepwiseBundle } from './steps';
import { trailOf, type Under } from './trail';
import type { Asked } from './useCase';

/** The checks that run the failing program again. */
const REPEATS: ReadonlySet<string> = new Set(['same_seed_rerun', 'bundle_replay']);

/** The steps of a simulation or a module, or what the bundle of a program kept of its end. */
function Steps({ failure, isStepwise, replayed }: { failure: FailureDetail; isStepwise: boolean; replayed: ReplayResult | undefined }) {
  const { record, steps } = failure;
  const shown = replayed === undefined || replayed.ran === false ? steps : replayed.steps;
  if (!isStepwise) return <FailureSteps steps={shown} title={w.END_TITLE} hint={w.END_HINT} />;
  return <FailureSteps steps={shown} lead={shown === steps && record.shrunk_len > 0 ? w.stepsLead(record.shrunk_len, record.original_len) : undefined} />;
}

export interface CaseProps {
  readonly runId: string;
  readonly under: Under;
  readonly trial: Asked<TrialDetailResponse>;
  readonly failure: Asked<FailureDetail>;
}

/** The page, with what has to outlast the change from "no trial yet" to the trial. */
export function Case(props: CaseProps) {
  return (
    <NamedSectionContext value={useIsOver()}>
      <Page {...props} />
    </NamedSectionContext>
  );
}

/** The one page of a failure or a trial, whichever of the two addresses it was opened by. Either part may be missing; the other is shown without it. */
function Page({ runId, under, trial, failure: asked }: CaseProps) {
  const detail = trial.status === 'ready' ? trial.data : undefined;
  const failure = asked.status === 'ready' ? asked.data : undefined;
  const row = detail?.trial;
  const run = useRun(runId);
  const context = useRunContext(runId);
  const target = failure?.record.target ?? run.data?.target;
  const checks = useFailureChecks(failure?.record.id);
  const replay = useReplay(failure?.bundle);
  const refusals = useRefusals(target, failure?.bundle);
  useReportSubject(target);

  const record = failure?.record;
  const stored = checks.data?.checks ?? [];
  // Until its checks have come, the failure stands where its own record says, if that says it.
  const finding = checks.data?.finding ?? record?.finding?.status;
  const hasNoChecks = refusals.confirm !== undefined && checks.data !== undefined && stored.length === 0;
  const isRepeated = checks.data === undefined ? undefined : stored.some((c) => REPEATS.has(c.kind) && (c.status === 'pass' || c.counts.passed > 0));
  const isFramed = failure === undefined ? undefined : hasFrame(failure.bundle);
  const isStepwise = failure !== undefined && isStepwiseBundle(failure.bundle);
  const hasSteps = failure !== undefined && (isStepwise || (failure.steps.length > 0 && trial.status !== 'loading' && trial.status !== 'ready'));
  const steps = hasSteps ? <Steps failure={failure} isStepwise={isStepwise} replayed={replay.result} /> : undefined;
  const table = stored.length > 0 ? <CheckTable checks={stored} confirmationId={checks.data?.confirmation_id ?? null} /> : undefined;
  const own = under === 'failures' && record !== undefined ? failurePath(record.id) : row === undefined ? undefined : trialPath(runId, row.seq);
  const again = useAgain({
    runId,
    target,
    failed: row === undefined || row.verdict === 'violation',
    seq: row?.seq,
    faultySeed: row !== undefined && canLeaveOut(detail?.guest.faults) ? row.seed : undefined,
    replay: failure === undefined ? undefined : replay,
    refusals,
    notStored: row?.verdict === 'violation' && detail?.failure_id !== undefined && asked.status === 'none',
  });
  const hasConfirmation = record !== undefined && checks.data !== undefined;
  const side = (
    <>
      {asked.status === 'loading' && <Loading what="stored failure" />}
      {asked.status === 'error' && <LoadFailed what="the stored failure" message={asked.error} onRetry={asked.retry} isAsking={asked.isAsking} />}
      {again.section}
      {record !== undefined && <FailureConfirmation failureId={record.id} checks={checks} refusal={refusals.confirm} wallSecs={refusals.confirmWallSecs} />}
      <KeepAndShare runId={runId} target={target} trial={row} failure={failure} finding={finding} context={context} path={own ?? window.location.pathname} />
    </>
  );
  const shared = { action: again.action, side, hasNoChecks, isRepeated, isFramed, hasConfirmation, hasAgain: again.section !== undefined };
  const shownFinding = hasNoChecks ? undefined : finding;

  if (detail !== undefined) {
    return <RecordedTrial {...shared} runId={runId} detail={detail} run={run} context={context} target={target} under={under} record={record} finding={shownFinding} steps={steps} checks={table} />;
  }
  const answer = answerOf({ record, seed: failure?.seed, target, finding, hasNoChecks, isRepeated, isFramed, context });
  const isLooking = trial.status === 'loading';
  return (
    <CaseFrame
      trail={trailOf({ under, runId, target, seed: failure?.seed })}
      answer={answer}
      run={run.data}
      labelNotDeclared={context?.labelNotDeclared}
      facts={<CaseFacts runId={runId} seed={failure?.seed} finding={shownFinding} how={answer.how} recordedAt={record?.created_at} />}
      // What can be done is drawn with the trial, so that nothing a reader has begun there is drawn anew when the trial comes.
      action={isLooking ? undefined : again.action}
      nav={isLooking ? [] : navItems({ steps: hasSteps && isStepwise, end: hasSteps && !isStepwise, checks: table !== undefined, confirmation: hasConfirmation, again: shared.hasAgain })}
      side={isLooking ? undefined : side}
      evidence={
        <>
          {!isLooking && steps}
          {isLooking && <p className="muted" role="status">{w.TRIAL_LOADING}</p>}
          {trial.status === 'error' && <LoadFailed what={w.TRIAL_NOT_LOADED} message={trial.error} onRetry={trial.retry} isAsking={trial.isAsking} />}
          {trial.status === 'other' && !isStepwise && <p className="note">{w.TRIAL_NOT_NAMED}</p>}
          {trial.status === 'none' && !isStepwise && <p className="note">{failure?.seed === undefined ? w.TRIAL_NOT_NAMED : w.TRIAL_NOT_KEPT}</p>}
          {!isLooking && table}
        </>
      }
    />
  );
}
