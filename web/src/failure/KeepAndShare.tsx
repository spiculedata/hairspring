import { GuestText } from '../components/GuestText';
import { Term } from '../glossary/Term';
import { saveBlob } from '../saveBlob';
import { CopyButtons, type CopyItem } from '../share/CopyButton';
import { failureSummary, trialSummary } from '../share/summary';
import type { RunContext } from '../trial/runContext';
import type { TrialRow } from '../trial/types';
import type { FailureDetail } from '../types';
import { RecordedMessage } from './RecordedMessage';
import * as w from './sideWording';
import { hasFrame, hasSteps } from './steps';

const BUNDLE_CHARS = 16 * 1024;

interface Props {
  readonly runId: string;
  readonly target?: string;
  readonly trial?: TrialRow;
  readonly failure?: FailureDetail;
  readonly finding?: string;
  readonly context?: RunContext;
  /** The address of this page without what it was opened at. */
  readonly path: string;
}

/** The link, a summary, and the bundle when a failure is stored. */
export function KeepAndShare({ runId, target, trial, failure, finding, context, path }: Props) {
  const link = (): string => new URL(path, window.location.href).href;
  const summary = (): string => {
    if (failure !== undefined) return failureSummary({ record: failure.record, seed: failure.seed ?? trial?.seed, finding, seq: trial?.seq, hasSteps: hasSteps(failure.bundle), isFramed: hasFrame(failure.bundle), link: link() });
    return trial === undefined ? link() : trialSummary({ runId, target, trial, link: link(), completionLabel: context?.completionLabel, stoppedAtFirstFailure: context?.stoppedAtFirstFailure === true });
  };
  const items: CopyItem[] = [
    { label: 'Copy link', text: link },
    { label: 'Copy summary', text: summary },
    ...(failure === undefined ? [] : [{ label: 'Copy bundle', text: () => failure.bundle }]),
  ];
  return (
    <section aria-labelledby="keep-title">
      <h2 id="keep-title" tabIndex={-1}>{w.KEEP_TITLE}</h2>
      <div className="case-buttons">
        {failure !== undefined && (
          <button
            type="button"
            className="secondary"
            onClick={() => saveBlob(new Blob([failure.bundle], { type: 'text/plain' }), `${failure.record.target}-${failure.record.bundle_hash.slice(0, 8)}.hairspring`)}
          >
            Download bundle
          </button>
        )}
        <CopyButtons items={items} />
      </div>
      {failure !== undefined && <RecordedMessage text={failure.record.message} />}
      {failure !== undefined && (
        <details>
          <summary>{w.BUNDLE_SUMMARY}</summary>
          <p className="muted">
            <Term term="bundle">Bundle</Term>: {w.BUNDLE_NOTE}
          </p>
          <pre className="log log-wrap" tabIndex={0} role="group" aria-label="Bundle text"><GuestText text={failure.bundle} max={BUNDLE_CHARS} /></pre>
        </details>
      )}
    </section>
  );
}
