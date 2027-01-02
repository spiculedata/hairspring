import type { ReactNode } from 'react';
import { ErrorLine } from '../components/ErrorLine';
import { GuestText } from '../components/GuestText';
import { Link } from '../components/Layout';
import { EMPTY_QUERY, outputSearchPath } from '../output/query';
import type { OutputLine } from '../router';
import type { Run } from '../types';
import { missingDetailText, OUTPUT_LOST, RAW_EVENTS_NOTE } from '../wording';
import { AboutSection } from './AboutSection';
import { rankedCaveats } from './caveats';
import { CutLogs } from './CutLogs';
import { failingProperties, laneRows } from './model';
import { OutputViewer } from './OutputViewer';
import type { TailState } from './OutputTail';
import { outputPart } from './outputPart';
import { HealthSection, ProcessesSection } from './ProcessesSection';
import { ServicePicker } from './ServicePicker';
import { ScheduleSection } from './ScheduleSection';
import { ThreadLanes } from './ThreadLanes';
import { TrialHeader, type RunContext } from './TrialHeader';
import { TrialNav } from './TrialNav';
import { navItems } from './navItems';
import type { StreamName, TrialDetailResponse } from './types';
import { hasHappenings, TimelineSection } from '../timeline/TimelineSection';
import { OUTPUT_HAS_NO_TIME } from '../timeline/timelineWording';
import { TogetherView } from '../together/TogetherView';
import * as t from '../together/togetherWording';
import type { Together } from '../together/useTogether';
import { WitnessSection } from './WitnessSection';

export type { RunContext };

const NAME_CHARS = 128;

export interface TrialViewProps {
  detail: TrialDetailResponse;
  /** The target of the run, for the way back to it; left out until it has loaded. */
  target?: string;
  /** The run, once it has loaded: a branch says that it is one. */
  run?: Run;
  context: RunContext | undefined;
  tails: Partial<Record<StreamName, TailState>>;
  onDownload: (stream: StreamName, service?: number) => void;
  /** The output of all services in one order, in a guest that runs several. */
  together?: Together;
  /** The output line the address names. */
  line?: OutputLine;
  /** Whose output is shown, in a guest that runs several services; 0 is the test service. */
  service?: number;
  onService?: (service: number) => void;
  /** Shown under the header: links and copy buttons, which need the browser and are left out of a plain render. */
  actions?: ReactNode;
  /** The section of experiments with this trial, for a caller who may make them. */
  experiments?: ReactNode;
}

const STREAMS: readonly StreamName[] = ['stdout', 'stderr'];

/** Whether the services are shown one at a time. */
export const isApart = (together: Together | undefined): boolean => together?.status !== 'ready' && together?.status !== 'loading';

function WhyApart({ together }: { together: Together | undefined }) {
  if (together?.status === 'error') {
    return (
      <>
        <p>{t.NOT_LOADED}</p>
        <ErrorLine message={together.error} />
      </>
    );
  }
  return <p className="muted">{together?.status === 'wrong' ? t.ORDER_WRONG : t.ORDER_UNKNOWN}</p>;
}

/** Whose output was or may have been lost. */
function LostOutput({ services }: { services: readonly { readonly number: number; readonly name: string; readonly incomplete?: boolean }[] }) {
  return services.map(
    (s) =>
      s.incomplete === true && (
        <p key={s.number} className="note">
          <GuestText text={s.name} max={NAME_CHARS} expandable={false} />: {OUTPUT_LOST}
        </p>
      ),
  );
}

/**
 * The failure page for one trial as a pure function of its data, so it renders the same on the server for tests.
 * Everything from the program under test goes through GuestText in the sections below.
 */
export function TrialView({ detail, target, run, context, tails, onDownload, line, service = 0, onService, together, actions, experiments }: TrialViewProps) {
  const { trial } = detail;
  const kept = detail.guest.detail;
  const props = kept?.props;
  const failing = props ? failingProperties(props.properties) : [];
  const hasDetail = props !== undefined && kept !== null;
  const services = detail.output_services ?? [];
  const happenings = { events: detail.guest.events, faults: detail.guest.faults };
  const happened = hasHappenings(happenings);
  const [lead, ...rest] = rankedCaveats({
    stoppedAtFirstFailure: context?.stoppedAtFirstFailure === true,
    perturbing: trial.perturbing,
    truncated: kept?.truncated === true,
  });
  const part = outputPart(detail, service);
  const shownLine = (line?.service ?? 0) === service ? line : undefined;
  const streams = STREAMS.filter((s) => part.output_streams.includes(s) || tails[s] !== undefined || shownLine?.stream === s);
  return (
    <>
      <TrialHeader runId={detail.run_id} target={target} run={run} trial={trial} context={context} />
      {actions}
      {lead !== undefined && <p className="note caveat">{lead}</p>}
      <TrialNav items={navItems(hasDetail, happened, experiments !== undefined)} />
      <TimelineSection {...happenings} services={services.map((s) => s.guest.name)} />
      {hasDetail ? (
        <>
          <WitnessSection failing={failing} procs={props.procs} />
          <ThreadLanes rows={laneRows(props.procs, failing)} />
          <ProcessesSection procs={props.procs} />
          <HealthSection health={props.health} degraded={trial.degraded} />
        </>
      ) : (
        <p className="muted">{missingDetailText(trial)}</p>
      )}
      <ScheduleSection trial={trial} schedule={detail.guest.schedule} />
      <section aria-labelledby="output-title">
        <h2 id="output-title" tabIndex={-1}>Output</h2>
        <CutLogs detail={detail} />
        {together?.status === 'loading' && <p className="muted">{t.LOADING}</p>}
        {together?.status === 'ready' && (
          <>
            <LostOutput services={together.services} />
            <TogetherView together={together} line={line} exitCode={trial.exit_code} signal={trial.signal} onDownload={onDownload} />
          </>
        )}
        {isApart(together) && (
          <>
            {services.length > 0 && <WhyApart together={together} />}
            {services.length > 0 && onService !== undefined && <ServicePicker services={services} service={service} onService={onService} />}
            {happened && <p className="muted">{OUTPUT_HAS_NO_TIME}</p>}
            {part.output_incomplete === true && <p className="note">{OUTPUT_LOST}</p>}
            {streams.length > 0 ? (
              <OutputViewer key={service} streams={streams} tails={tails} omittedBytes={part.output_omitted_bytes} target={shownLine} onDownload={onDownload} />
            ) : (
              <p className="muted">
                {trial.kept === 'dropped_cap'
                  ? 'The output of this trial was dropped: its run had used its allowance for kept output.'
                  : 'No output was kept for this trial.'}
              </p>
            )}
          </>
        )}
        <p>
          <Link to={outputSearchPath(detail.run_id, EMPTY_QUERY)}>Search the output of all trials</Link>
        </p>
        <p className="muted">{RAW_EVENTS_NOTE}</p>
      </section>
      {experiments}
      <AboutSection caveats={rest} labelNotDeclared={context?.labelNotDeclared} />
    </>
  );
}
