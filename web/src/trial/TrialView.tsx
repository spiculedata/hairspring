import type { ReactNode } from 'react';
import { answerOf } from '../failure/answer';
import { CaseFacts } from '../failure/CaseFacts';
import { RecordedMessage } from '../failure/RecordedMessage';
import { CaseFrame } from '../failure/CaseFrame';
import { trailOf, type Under } from '../failure/trail';
import { TrialOutput, type TrialOutputProps } from '../failure/TrialOutput';
import { hasHappenings, TimelineSection } from '../timeline/TimelineSection';
import type { FailureSummary, Run } from '../types';
import { Term } from '../glossary/Term';
import { DEGRADED_NOTE } from '../failure/answerWording';
import { CHIP_UNVERIFIED, missingDetailText, NO_FAILING_PROPERTY, PERTURBING_NOTE, RAW_EVENTS_NOTE } from '../wording';
import { failingProperties, laneRows } from './model';
import { navItems } from './navItems';
import { HealthSection, ProcessesSection } from './ProcessesSection';
import type { RunContext } from './runContext';
import { ScheduleSection } from './ScheduleSection';
import { ThreadLanes } from './ThreadLanes';
import type { TrialDetailResponse } from './types';
import { WitnessSection } from './WitnessSection';

export { isApart } from '../failure/TrialOutput';
export type { RunContext };

export interface TrialViewProps extends Omit<TrialOutputProps, 'happened'> {
  /** The target of the run; left out until it has loaded. */
  readonly target?: string;
  readonly run?: Run;
  readonly context: RunContext | undefined;
  /** Which list the address belongs to: the way back leads there. */
  readonly under?: Under;
  /** The failure stored for this trial, and where it stands. */
  readonly record?: FailureSummary;
  readonly finding?: string;
  /** The steps of a simulation or a WebAssembly module: they take the place of the time line. */
  readonly steps?: ReactNode;
  /** The stored checks of its failure. */
  readonly checks?: ReactNode;
  readonly place?: ReactNode;
  /** The one thing to do first. */
  readonly action?: ReactNode;
  readonly side?: ReactNode;
  /** Which sections `side` has, for the links to them. */
  readonly hasAgain?: boolean;
  readonly hasConfirmation?: boolean;
  /** Failures of this target have no checks to run, and none is stored. */
  readonly hasNoChecks?: boolean;
  /** See `AnswerInput`. */
  readonly isRepeated?: boolean;
  readonly isFramed?: boolean;
  /** The section of experiments with this trial, for a caller who may make them. */
  readonly experiments?: ReactNode;
}

/** What few readers need, closed until it is asked for. A link to a heading in it opens it. */
function MoreAboutTrial({ detail, record }: { detail: TrialDetailResponse; record: FailureSummary | undefined }) {
  const { trial } = detail;
  const { reason } = trial.guest;
  const kept = detail.guest.detail;
  const props = kept?.props;
  const failing = props === undefined ? [] : failingProperties(props.properties);
  const hasSchedule = detail.guest.schedule !== null || trial.syscalls > 0 || trial.schedule_fp !== null || trial.behaviour_hash !== null;
  return (
    <section aria-labelledby="more-title">
      <h2 id="more-title" tabIndex={-1}>More about this trial</h2>
      {reason !== '' && reason !== record?.message && <RecordedMessage text={reason} />}
      <details className="case-technical">
        <summary>{props === undefined ? 'Rate and schedule' : 'Threads, processes, event health, rate and schedule'}</summary>
        {trial.rated && (
          <dl className="facts">
            <dt><Term term="rated-trial">Counts in a rate</Term></dt>
            <dd>yes</dd>
          </dl>
        )}
        {props !== undefined ? (
          <>
            {failing.length === 0 && <p className="muted">{NO_FAILING_PROPERTY}</p>}
            <ThreadLanes rows={laneRows(props.procs, failing)} />
            <ProcessesSection procs={props.procs} />
            <HealthSection health={props.health} degraded={trial.degraded} />
          </>
        ) : (
          <p className="muted">{missingDetailText(trial)}</p>
        )}
        {hasSchedule && <ScheduleSection trial={trial} schedule={detail.guest.schedule} />}
        {kept !== null && <p className="muted">{RAW_EVENTS_NOTE}</p>}
      </details>
    </section>
  );
}

/**
 * The page of one trial as a pure function of its data, so it renders the same on the server for tests.
 * Everything from the program under test goes through GuestText in the sections below.
 */
export function TrialView(props: TrialViewProps) {
  const { detail, target, run, context, under = 'runs', record, finding, steps, checks, place, action, side, hasAgain = false, hasConfirmation = false, hasNoChecks = false, isRepeated, isFramed, experiments } = props;
  const { trial } = detail;
  const kept = detail.guest.detail;
  const failing = kept?.props ? failingProperties(kept.props.properties) : undefined;
  const hasFailing = failing !== undefined && failing.length > 0;
  const happenings = { events: detail.guest.events, faults: detail.guest.faults };
  const happened = hasHappenings(happenings);
  const hasOutput = steps === undefined || detail.output_streams.length > 0;
  const answer = answerOf({ trial, record, target, finding, context, hasFailing, hasNoChecks, isRepeated, isFramed, truncated: kept?.truncated === true });
  const sections = {
    witness: hasFailing,
    timeline: happened,
    steps: steps !== undefined,
    output: hasOutput,
    checks: checks !== undefined,
    experiments: experiments !== undefined,
    more: true,
    confirmation: hasConfirmation,
    again: hasAgain,
  };
  return (
    <CaseFrame
      trail={trailOf({ under, runId: detail.run_id, target, seed: trial.seed, seq: trial.seq })}
      answer={answer}
      run={run}
      labelNotDeclared={context?.labelNotDeclared}
      warnings={[...(trial.worker_trusted ? [] : [CHIP_UNVERIFIED]), ...(trial.degraded && !trial.report_missing ? [DEGRADED_NOTE] : []), ...(trial.perturbing ? [PERTURBING_NOTE] : [])]}
      facts={<CaseFacts runId={detail.run_id} trial={trial} seed={trial.seed} finding={finding} how={answer.how} recordedAt={record?.created_at} />}
      action={action}
      place={place}
      nav={navItems(sections)}
      side={side}
      evidence={
        <>
          {hasFailing && kept?.props !== undefined && <WitnessSection failing={failing} procs={kept.props.procs} />}
          <TimelineSection {...happenings} services={(detail.output_services ?? []).map((s) => s.guest.name)} />
          {steps}
          {hasOutput && <TrialOutput {...props} happened={happened} />}
          {checks}
          {experiments}
          <MoreAboutTrial detail={detail} record={record} />
        </>
      }
    />
  );
}
