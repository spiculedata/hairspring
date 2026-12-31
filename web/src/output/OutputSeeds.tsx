import { Link } from '../components/Layout';
import { outputLinePath, trialPath } from '../router';
import { formatCount } from '../wording';
import { trialsWith, type SeedsSoFar } from './model';
import { GROUPS, TEXT_STATES, groupLabel, seedsListed, textLabel, whyText } from './outputWording';
import type { OutputTrial, TextState, TrialGroup } from './types';

/** Seeds listed under one heading; a run can have ten thousand. */
const MAX_LISTED = 200;

function SeedLink({ runId, trial }: { runId: string; trial: OutputTrial }) {
  const to = trial.first === null ? trialPath(runId, trial.seq) : outputLinePath(runId, trial.seq, trial.first.stream, trial.first.line, trial.first.service);
  const label = `Seed ${trial.seed}`;
  return (
    <li>
      {to === undefined ? label : <Link to={to}>{label}</Link>}
      {trial.why !== null && <span className="muted">{` (${whyText(trial.why)})`}</span>}
    </li>
  );
}

function SeedList({ runId, trials, group, text }: { runId: string; trials: readonly OutputTrial[]; group: TrialGroup; text: TextState }) {
  if (trials.length === 0) return null;
  return (
    <details className="output-seed-list" open={group === 'failed' && text !== 'unknown'}>
      <summary>{`${groupLabel(group)}: ${textLabel(text).toLowerCase()} (${formatCount(trials.length)})`}</summary>
      {trials.length > MAX_LISTED && <p className="muted">{seedsListed(MAX_LISTED, trials.length)}</p>}
      <ul>
        {trials.slice(0, MAX_LISTED).map((t) => (
          <SeedLink key={t.seq} runId={runId} trial={t} />
        ))}
      </ul>
    </details>
  );
}

/** Which seeds have the text and which do not, split by how their trials ended. */
export function OutputSeeds({ runId, seeds }: { runId: string; seeds: SeedsSoFar }) {
  const cells = GROUPS.map((group) => ({ group, states: TEXT_STATES.map((text) => ({ text, trials: trialsWith(seeds, group, text) })) }));
  return (
    <section aria-labelledby="output-seeds-title">
      <h3 id="output-seeds-title">Seeds</h3>
      <div className="table-scroll output-seeds-scroll" role="region" aria-label="Trials with and without the text, scrollable" tabIndex={0}>
        <table className="output-seeds">
          <thead>
            <tr>
              <th scope="col">Trials</th>
              {TEXT_STATES.map((t) => (
                <th key={t} scope="col" className="num">
                  {textLabel(t)}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {cells.map(({ group, states }) => (
              <tr key={group}>
                <th scope="row">{groupLabel(group)}</th>
                {states.map(({ text, trials }) => (
                  <td key={text} className="num">
                    {formatCount(trials.length)}
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      {cells.flatMap(({ group, states }) =>
        states.map(({ text, trials }) => <SeedList key={`${group}-${text}`} runId={runId} trials={trials} group={group} text={text} />),
      )}
    </section>
  );
}
