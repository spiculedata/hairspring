import { useEffect, useState, type ReactNode } from 'react';
import { ErrorLine } from '../components/ErrorLine';
import { EarlierExperiments, useEarlierExperiments } from '../experiments/EarlierExperiments';
import { ExperimentsPanel } from '../experiments/ExperimentsPanel';
import { execAccess } from '../me';
import { useMe } from '../meStore';
import { outputLineFromSearch, useSearch } from '../router';
import { Trace } from '../seeds/Trace';
import { useStrip } from '../seeds/useStrip';
import { namedService } from '../together/named';
import { useTogether } from '../together/useTogether';
import { FailingNeighbours } from '../trial/FailingNeighbours';
import { outputPart } from '../trial/outputPart';
import type { RunContext } from '../trial/runContext';
import { isApart, TrialView } from '../trial/TrialView';
import type { StreamName, TrialDetailResponse } from '../trial/types';
import { downloadOutput, useOutputTails } from '../trial/useTrial';
import type { FailureSummary, Run } from '../types';
import type { Polled } from '../usePolling';
import type { Under } from './trail';

interface Props {
  /** The run that the address names. */
  readonly runId: string;
  readonly detail: TrialDetailResponse;
  readonly run: Polled<Run>;
  readonly context: RunContext | undefined;
  readonly target?: string;
  readonly under: Under;
  readonly record?: FailureSummary;
  readonly finding?: string;
  readonly steps?: ReactNode;
  readonly checks?: ReactNode;
  readonly action?: ReactNode;
  readonly side: ReactNode;
  readonly hasAgain: boolean;
  readonly hasConfirmation: boolean;
  readonly hasNoChecks: boolean;
  readonly isRepeated: boolean | undefined;
  readonly isFramed: boolean | undefined;
}

/** A trial whose record is here: loads its output, its place in the run and its experiments, and draws the page. */
export function RecordedTrial({ runId, detail, run, ...rest }: Props) {
  const { seq } = detail.trial;
  const strip = useStrip(runId, false);
  const search = useSearch();
  const line = outputLineFromSearch(search);
  // Without a line to go to, a failed trial opens at the service that its message names.
  const first = (at: typeof line): number => at?.service ?? (at === undefined ? namedService(detail) : undefined) ?? 0;
  const [service, setService] = useState(first(line));
  // A link to a line of another service shows that service.
  useEffect(() => setService(first(outputLineFromSearch(search))), [search]);
  const together = useTogether(runId, seq, detail);
  const tails = useOutputTails(runId, seq, isApart(together) ? outputPart(detail, service).output_streams : [], service);
  const limits = execAccess(useMe());
  const earlier = useEarlierExperiments(runId, seq);
  const [downloadError, setDownloadError] = useState<string>();
  const onDownload = (stream: StreamName, of = service) => {
    setDownloadError(undefined);
    downloadOutput(runId, seq, stream, of).catch((e: unknown) => setDownloadError(e instanceof Error ? e.message : String(e)));
  };
  const experiments =
    limits !== undefined ? (
      <ExperimentsPanel key={`${runId}:${seq}`} runId={runId} trial={seq} limits={limits} target={{ ...run, data: run.data?.target }} hasServices={detail.output_services !== undefined} guest={detail.guest} />
    ) : (
      earlier && <EarlierExperiments {...earlier} />
    );
  return (
    <>
      <TrialView
        {...rest}
        detail={detail}
        run={run.data}
        tails={tails}
        onDownload={onDownload}
        line={line}
        service={service}
        onService={setService}
        together={together}
        experiments={experiments}
        place={
          <div className="case-place">
            <Trace runId={runId} model={strip} here={seq} />
            <FailingNeighbours runId={runId} codes={strip.strip.codes} seq={seq} />
          </div>
        }
      />
      {downloadError !== undefined && <ErrorLine message={downloadError} />}
    </>
  );
}
