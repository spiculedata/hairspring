import type { PropertyPage, RateCellData, RunDetail } from '../types';
import './runPanel.css';
import { runPanelModel, type RunPanelInput } from './runPanelModel';
import { ALSO_NOT_LEAD, DOES_NOT_SHOW_HEADING, DOES_NOT_SHOW_LEAD, MORE_SUMMARY, PANEL_LABEL, SHOWS_HEADING, UNVERIFIED_NOT } from './runPanelWording';

/** The rate cells of the failed properties on the loaded page. Property ids and messages are not read: they are guest text. */
function failedRates(page: PropertyPage | undefined): RateCellData[] {
  // The loaded rows are the first page under the reader's filters, so a rate is named only when the server counts one
  // failed property in all and the page holds it in full.
  if (!page || page.counts_by_status.violation !== 1 || page.next_cursor !== null) return [];
  return page.properties.filter((p) => p.status === 'violation' && p.rate.kind === 'rate' && p.rate.n > 0).map((p) => p.rate);
}

export function panelInput(detail: RunDetail, page: PropertyPage | undefined): RunPanelInput {
  const { run } = detail;
  return {
    state: run.state,
    trials: run.trials,
    completion: page?.header.completion,
    completionLabel: page?.header.completion_label,
    sweep: detail.sweep,
    sweepPartial: detail.sweep_partial === true,
    failureCount: detail.failures.length,
    firstFailingSeed: detail.properties?.first_failing_seed,
    storedSeed: detail.failures[0]?.seed,
    failedRates: failedRates(page),
    failedPropertyCount: page?.counts_by_status.violation,
    findings: detail.failures.map((f) => f.finding?.status),
    excluded: page?.header.excluded,
    ingestIncomplete: page?.header.ingest_incomplete,
    unverifiedWorkerData: page?.header.unverified_worker_data,
  };
}

function Sentences({ heading, lines }: { heading: string; lines: readonly string[] }) {
  if (lines.length === 0) return null;
  return (
    <div>
      <h3>{heading}</h3>
      <ul>
        {lines.map((line) => (
          <li key={line}>{line}</li>
        ))}
      </ul>
    </div>
  );
}

/**
 * The answer first: a failure with its seed when there is one, what the counts say, and the most important thing they do not show. What
 * is only more detail is behind the line that opens. They are built only from the server's run detail and property page (runPanelModel.ts puts them in order of
 * weight; the words are in runPanelWording.ts). A warning, and that the data is not to be trusted, always stand in the open.
 */
export function RunPanel({ detail, page }: { detail: RunDetail; page: PropertyPage | undefined }) {
  const { answer, limits, shows, doesNotShow } = runPanelModel(panelInput(detail, page));
  return (
    <section className="run-panel" aria-label={PANEL_LABEL}>
      <p className="run-panel-answer">{answer.join(' ')}</p>
      {limits.map((l, i) => (
        <p key={l} className={l === UNVERIFIED_NOT ? 'note' : undefined}>
          <span className="run-panel-not">{i === 0 ? DOES_NOT_SHOW_LEAD : ALSO_NOT_LEAD}</span> {l}
        </p>
      ))}
      {(detail.warnings ?? []).map((w) => (
        <p key={w} className="note run-panel-warning" role="note">
          <strong>Warning: </strong>
          {w}
        </p>
      ))}
      {shows.length + doesNotShow.length > 0 && (
        <details>
          <summary>{MORE_SUMMARY}</summary>
          <div className="run-panel-columns">
            <Sentences heading={SHOWS_HEADING} lines={shows} />
            <Sentences heading={DOES_NOT_SHOW_HEADING} lines={doesNotShow} />
          </div>
        </details>
      )}
    </section>
  );
}
