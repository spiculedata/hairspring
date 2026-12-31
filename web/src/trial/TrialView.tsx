import type { ReactNode } from 'react';
import { Link } from '../components/Layout';
import { EMPTY_QUERY, outputSearchPath } from '../output/query';
import type { OutputLine } from '../router';
import { RAW_EVENTS_NOTE } from '../wording';
import { AboutSection } from './AboutSection';
import { rankedCaveats } from './caveats';
import { failingProperties, laneRows } from './model';
import { OutputViewer } from './OutputViewer';
import type { TailState } from './OutputTail';
import { HealthSection, ProcessesSection } from './ProcessesSection';
import { ScheduleSection } from './ScheduleSection';
import { ThreadLanes } from './ThreadLanes';
import { TrialHeader, type RunContext } from './TrialHeader';
import { TrialNav } from './TrialNav';
import { navItems } from './navItems';
import type { StreamName, TrialDetailResponse } from './types';
import { WitnessSection } from './WitnessSection';

export type { RunContext };

export interface TrialViewProps {
  detail: TrialDetailResponse;
  /** The target of the run, for the way back to it; left out until it has loaded. */
  target?: string;
  context: RunContext | undefined;
  tails: Partial<Record<StreamName, TailState>>;
  onDownload: (stream: StreamName) => void;
  /** The output line the address names. */
  line?: OutputLine;
  /** Shown under the header: links and copy buttons, which need the browser and are left out of a plain render. */
  actions?: ReactNode;
}

const STREAMS: readonly StreamName[] = ['stdout', 'stderr'];

/**
 * The failure page for one trial as a pure function of its data, so it renders the same on the server for tests.
 * Everything from the program under test goes through GuestText in the sections below.
 */
export function TrialView({ detail, target, context, tails, onDownload, line, actions }: TrialViewProps) {
  const { trial } = detail;
  const kept = detail.guest.detail;
  const props = kept?.props;
  const failing = props ? failingProperties(props.properties) : [];
  const hasDetail = props !== undefined && kept !== null;
  const [lead, ...rest] = rankedCaveats({
    stoppedAtFirstFailure: context?.stoppedAtFirstFailure === true,
    perturbing: trial.perturbing,
    noDetail: !hasDetail,
    truncated: kept?.truncated === true,
  });
  const streams = STREAMS.filter((s) => detail.output_streams.includes(s) || tails[s] !== undefined || line?.stream === s);
  return (
    <>
      <TrialHeader runId={detail.run_id} target={target} trial={trial} context={context} />
      {actions}
      {lead !== undefined && <p className="note caveat">{lead}</p>}
      <TrialNav items={navItems(hasDetail)} />
      {hasDetail && (
        <>
          <WitnessSection failing={failing} procs={props.procs} />
          <ThreadLanes rows={laneRows(props.procs, failing)} />
          <ProcessesSection procs={props.procs} />
          <HealthSection health={props.health} degraded={trial.degraded} />
        </>
      )}
      <ScheduleSection trial={trial} schedule={detail.guest.schedule} />
      <section aria-labelledby="output-title">
        <h2 id="output-title" tabIndex={-1}>Output</h2>
        {streams.length > 0 ? (
          <OutputViewer streams={streams} tails={tails} omittedBytes={detail.output_omitted_bytes} target={line} onDownload={onDownload} />
        ) : (
          <p className="muted">No output was kept for this trial.</p>
        )}
        <p>
          <Link to={outputSearchPath(detail.run_id, EMPTY_QUERY)}>Search the output of all trials</Link>
        </p>
        <p className="muted">{RAW_EVENTS_NOTE}</p>
      </section>
      <AboutSection caveats={rest} />
    </>
  );
}
