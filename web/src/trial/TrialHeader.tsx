import { Crumbs } from '../components/Crumbs';
import { GuestText } from '../components/GuestText';
import { Term } from '../glossary/Term';
import { runPath } from '../router';
import { CHIP_UNVERIFIED, trialTitle } from '../wording';
import type { TrialRow } from './types';

/** What the run this trial belongs to says about how it ended, when the page could load it. */
export interface RunContext {
  readonly stoppedAtFirstFailure: boolean;
  readonly completionLabel: string;
  /** The run says that no label was declared for it. Not known counts as no. */
  readonly labelNotDeclared?: boolean;
}

const REASON_CHARS = 300;

function exitText(t: TrialRow): string {
  if (t.signal !== null) return `signal ${t.signal}`;
  if (t.timed_out) return 'timed out';
  return t.exit_code === null ? 'no exit status' : `exit code ${t.exit_code}`;
}

/** The title, a warning about the worker and how the trial ended. The caveats that apply are in the ranked caveat and About sections. */
export function TrialHeader({ runId, target, trial, context }: { runId: string; target?: string; trial: TrialRow; context: RunContext | undefined }) {
  return (
    <header className="trial-header">
      <Crumbs trail={[{ label: 'Runs', to: '/runs' }, { label: target ?? 'Run', to: runPath(runId) }, { label: `Trial ${trial.seq}` }]} />
      <h1>{trialTitle(trial.verdict, trial.seed)}</h1>
      {!trial.worker_trusted && (
        <ul className="chips" aria-label="Warnings">
          <li className="chip chip-warn">{CHIP_UNVERIFIED}</li>
        </ul>
      )}
      {trial.guest.reason !== '' && (
        <p>
          <GuestText text={trial.guest.reason} max={REASON_CHARS} />
        </p>
      )}
      <p className="muted">
        Trial {trial.seq} · {exitText(trial)} · <Term term="rated-trial">{trial.rated ? 'rated' : 'not rated'}</Term>
        {trial.degraded && ' · degraded: part of its property report is missing or does not fit'}
        {context !== undefined && ` · run: ${context.completionLabel}`}
      </p>
    </header>
  );
}
