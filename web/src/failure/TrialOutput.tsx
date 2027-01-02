import { ErrorLine } from '../components/ErrorLine';
import { GuestText } from '../components/GuestText';
import { Link } from '../components/Layout';
import { EMPTY_QUERY, outputSearchPath } from '../output/query';
import type { OutputLine } from '../router';
import { OUTPUT_HAS_NO_TIME } from '../timeline/timelineWording';
import { TogetherView } from '../together/TogetherView';
import * as t from '../together/togetherWording';
import type { Together } from '../together/useTogether';
import { CutLogs } from '../trial/CutLogs';
import { outputPart } from '../trial/outputPart';
import type { TailState } from '../trial/OutputTail';
import { OutputViewer } from '../trial/OutputViewer';
import { ServicePicker } from '../trial/ServicePicker';
import type { StreamName, TrialDetailResponse } from '../trial/types';
import { OUTPUT_LOST } from '../wording';

const NAME_CHARS = 128;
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

export interface TrialOutputProps {
  readonly detail: TrialDetailResponse;
  readonly tails: Partial<Record<StreamName, TailState>>;
  readonly onDownload: (stream: StreamName, service?: number) => void;
  /** The output of all services in one order, in a guest that runs several. */
  readonly together?: Together;
  /** The output line the address names. */
  readonly line?: OutputLine;
  /** Whose output is shown, in a guest that runs several services; 0 is the test service. */
  readonly service?: number;
  readonly onService?: (service: number) => void;
  /** The trial has events, which the output of services shown one at a time is not placed among. */
  readonly happened: boolean;
}

/** The services one at a time, or the one program. */
function Apart({ detail, tails, onDownload, together, line, service = 0, onService, happened }: TrialOutputProps) {
  const services = detail.output_services ?? [];
  const part = outputPart(detail, service);
  const shownLine = (line?.service ?? 0) === service ? line : undefined;
  const streams = STREAMS.filter((s) => part.output_streams.includes(s) || tails[s] !== undefined || shownLine?.stream === s);
  const failed = detail.trial.verdict === 'violation';
  return (
    <>
      {services.length > 0 && <WhyApart together={together} />}
      {services.length > 0 && onService !== undefined && <ServicePicker services={services} service={service} onService={onService} />}
      {happened && <p className="muted">{OUTPUT_HAS_NO_TIME}</p>}
      {part.output_incomplete === true && <p className="note">{OUTPUT_LOST}</p>}
      {streams.length > 0 ? (
        <OutputViewer key={service} streams={streams} tails={tails} omittedBytes={part.output_omitted_bytes} target={shownLine} onDownload={onDownload} atEnd={failed} message={failed ? detail.trial.guest.reason : undefined} />
      ) : (
        <p className="muted">
          {detail.trial.kept === 'dropped_cap'
            ? 'The output of this trial was dropped: its run had used its allowance for kept output.'
            : 'No output was kept for this trial.'}
        </p>
      )}
    </>
  );
}

export function TrialOutput(props: TrialOutputProps) {
  const { detail, onDownload, together, line } = props;
  const { trial } = detail;
  return (
    <section aria-labelledby="output-title">
      <h2 id="output-title" tabIndex={-1}>Output</h2>
      <CutLogs detail={detail} />
      {together?.status === 'loading' && <p className="muted">{t.LOADING}</p>}
      {together?.status === 'ready' && (
        <>
          <LostOutput services={together.services} />
          <TogetherView
            together={together}
            line={line}
            exitCode={trial.exit_code}
            signal={trial.signal}
            onDownload={onDownload}
            message={trial.verdict === 'violation' ? trial.guest.reason : undefined}
          />
        </>
      )}
      {isApart(together) && <Apart {...props} />}
      <p>
        <Link to={outputSearchPath(detail.run_id, EMPTY_QUERY)}>Search the output of all trials</Link>
      </p>
    </section>
  );
}
