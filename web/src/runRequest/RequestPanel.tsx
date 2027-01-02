import type { ReactNode } from 'react';
import { GuestText } from '../components/GuestText';
import { Link } from '../components/Layout';
import { trialPath } from '../router';
import { INSTRUCTIONS_LABEL } from '../startRunWording';
import type { Run } from '../types';
import { formatCount, plural } from '../wording';
import { readRequest, seedsText, type Moment, type RunRequest } from './request';
import * as w from './requestWording';
import './runRequest.css';

/** What the limit of steps bounds, by backend (docs/architecture.md); the others never read it. */
const STEPS_NAME: Readonly<Record<string, string>> = { sim: 'Steps', wasm: INSTRUCTIONS_LABEL };

function MomentText({ moment }: { moment: Moment }) {
  const to = trialPath(moment.runId, moment.trial);
  const name = `Trial ${moment.trial} of run ${moment.runId}`;
  return (
    <>
      {to === undefined ? name : <Link to={to}>{name}</Link>}
      {', '}
      {'after_line' in moment.at ? (
        <>
          right after the line <code><GuestText text={moment.at.after_line.text} /></code>
          {moment.at.after_line.occurrence > 1 && ` (match ${formatCount(moment.at.after_line.occurrence)})`}
        </>
      ) : (
        `${formatCount(moment.at.branches)} processor branches after the save`
      )}
    </>
  );
}

function rowsOf(run: Run, r: RunRequest): readonly (readonly [string, ReactNode])[] {
  const stepsName = STEPS_NAME[run.backend];
  const limits: readonly (readonly [string, ReactNode])[] =
    r.budget === undefined
      ? [['Limits', w.LIMITS_NOT_STORED]]
      : [
          ['Trials', `${formatCount(r.budget.max_trials)} at most`],
          ['Time limit', plural(r.budget.wall_secs, 'second', 'seconds')],
          ...(stepsName === undefined ? [] : [[stepsName, `${formatCount(r.budget.max_steps)} at most`] as const]),
        ];
  // The facts above the panel already say when the faults were left out.
  const faults = r.kind === 'without-faults' ? undefined : r.faults;
  return [
    ['Run type', w.KIND_TEXT[r.kind]],
    ...(r.kind === 'from-a-moment' ? [['Began from', r.from === undefined ? w.MOMENT_NOT_READ : <MomentText moment={r.from} />] as const] : []),
    ['Seeds', seedsText(r)],
    ...limits,
    ...(faults === undefined ? [] : [['Faults', <GuestText text={w.storedFaultsText(faults)} />] as const]),
  ];
}

/** What a run was asked for, closed until the reader opens it: the page's own subject is what came of it. */
export function RequestPanel({ run }: { run: Run }) {
  const request = readRequest(run);
  return (
    <details className="run-request">
      <summary>{w.REQUEST_TITLE}</summary>
      {request === undefined ? (
        <p className="muted">{w.NOT_STORED}</p>
      ) : (
        <>
          <dl className="facts">
            {rowsOf(run, request).map(([name, value]) => (
              <div key={name} className="facts-pair">
                <dt>{name}</dt>
                <dd>{value}</dd>
              </div>
            ))}
          </dl>
          <p className="muted">{w.LIMITS_NOTE}</p>
        </>
      )}
    </details>
  );
}
