import { useEffect, useState } from 'react';
import { Link } from '../components/Layout';
import { failurePath, trialPath } from '../router';
import { CopyButtons, type CopyItem } from '../share/CopyButton';
import { failureSummary } from '../share/summary';
import { trialApi } from '../trial/api';
import type { FailureSummary } from '../types';

/**
 * The sequence number of the trial that ran this failure's seed. A failed lookup, or a run with no such trial (a simulation
 * target has no trials), shows no link and no error: the failure page is complete without it.
 */
function useTrialOf(runId: string, seed: string | undefined): number | undefined {
  const [seq, setSeq] = useState<number>();
  useEffect(() => {
    setSeq(undefined);
    if (seed === undefined) return;
    const ctl = new AbortController();
    trialApi
      .seqOfSeed(runId, seed, ctl.signal)
      .then((of) => {
        if (!ctl.signal.aborted) setSeq(of);
      })
      .catch(() => undefined);
    return () => ctl.abort();
  }, [runId, seed]);
  return seq;
}

/**
 * What a reader can do from a bundle failure: open the trial that failed, copy the link, copy a summary with no program
 * output and, when the bundle is given, copy the bundle. The copy buttons share one live region.
 */
export function FailureActions({ record, seed, finding, bundle }: { record: FailureSummary; seed?: string; finding?: string; bundle?: string }) {
  const seq = useTrialOf(record.run_id, seed);
  const trialHref = seq === undefined ? undefined : trialPath(record.run_id, seq);
  const link = (): string => new URL(failurePath(record.id) ?? window.location.pathname, window.location.href).href;
  const items: CopyItem[] = [
    { label: 'Copy link', text: link },
    { label: 'Copy summary', text: () => failureSummary({ record, seed, finding, link: link() }) },
    ...(bundle === undefined ? [] : [{ label: 'Copy bundle', text: () => bundle }]),
  ];
  return (
    <div className="row failure-actions">
      {trialHref !== undefined && seq !== undefined && <Link to={trialHref}>{`Open trial ${seq}`}</Link>}
      <CopyButtons items={items} />
    </div>
  );
}
