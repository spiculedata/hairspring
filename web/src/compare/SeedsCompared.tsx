import { useMemo, useState } from 'react';
import { GuestText } from '../components/GuestText';
import { Link } from '../components/Layout';
import { ScrollRegion } from '../components/ScrollRegion';
import { trialPath } from '../router';
import type { TrialRow } from '../trial/types';
import { classMark, formatCount, moreFailing } from '../wording';
import { pairSeeds, seedResult, type Match, type SeedPair, type Side } from './compareModel';
import * as w from './compareWording';

/** Rows added to the table at a time. */
const STEP = 100;
const MAX_HEIGHT = 560;
const IDS_SHOWN = 2;
const TEXT_CHARS = 80;
const DIGITS = /^\d{1,20}$/;

type Shown = Match | 'all';
const MARKS = { failed: classMark('violation'), did_not_fail: classMark('pass'), not_counted: classMark('excluded'), no_result: classMark('inconclusive') } as const;
const CLASSES = { failed: 'class-violation', did_not_fail: 'class-pass', not_counted: 'class-excluded', no_result: 'class-inconclusive' } as const;

/** What the trial said about its failure: the properties it failed, or its own text when it names none. */
function Detail({ trial }: { trial: TrialRow }) {
  if (seedResult(trial) === 'did_not_fail') return null;
  const ids = trial.guest.failing_ids.slice(0, IDS_SHOWN);
  const extra = trial.failing_count - ids.length;
  return (
    <div className="compare-detail">
      {ids.length === 0 && trial.guest.reason !== '' && <GuestText text={trial.guest.reason} max={TEXT_CHARS} expandable={false} />}
      {ids.map((id) => (
        <div key={id}>
          <GuestText text={id} max={TEXT_CHARS} expandable={false} />
        </div>
      ))}
      {ids.length > 0 && extra > 0 && moreFailing(extra)}
    </div>
  );
}

function ResultCell({ runId, trial }: { runId: string; trial: TrialRow | undefined }) {
  if (trial === undefined) return <td className="muted">{w.NO_ROW}</td>;
  const result = seedResult(trial);
  const look = result === 'did_not_fail' && trial.class === 'excluded' ? 'not_counted' : result;
  const to = trialPath(runId, trial.seq);
  return (
    <td>
      <span aria-hidden="true" className={CLASSES[look]}>{`${MARKS[look]} `}</span>
      {to === undefined ? w.resultLabel[result] : <Link to={to}>{w.resultLabel[result]}</Link>}
      <Detail trial={trial} />
    </td>
  );
}

function SeedRow({ pair, runA, runB }: { pair: SeedPair; runA: string; runB: string }) {
  return (
    <tr>
      <th scope="row" className="mono">
        {DIGITS.test(pair.seed) ? pair.seed : <GuestText text={pair.seed} max={TEXT_CHARS} expandable={false} />}
      </th>
      <ResultCell runId={runA} trial={pair.a} />
      <ResultCell runId={runB} trial={pair.b} />
      <td>
        {w.matchLabel[pair.match]}
        {pair.why !== undefined && <div className="compare-detail muted">{w.whyText[pair.why]}</div>}
      </td>
    </tr>
  );
}

interface Props {
  readonly runA: string;
  readonly runB: string;
  readonly a: Side<TrialRow>;
  readonly b: Side<TrialRow>;
}

/** The seeds of both runs with both results. It opens on the seeds whose results differ, when there are any. */
export function SeedsCompared({ runA, runB, a, b }: Props) {
  const pairs = useMemo(() => pairSeeds(a, b), [a, b]);
  const of = (m: Match): readonly SeedPair[] => pairs.filter((p) => p.match === m);
  const [chosen, setChosen] = useState<Shown>();
  const [limit, setLimit] = useState(STEP);
  const empty = (['A', 'B'] as const).filter((_, i) => [a, b][i].rows.length === 0);
  if (empty.length > 0) return <>{empty.map((side) => <p key={side}>{w.noStoredTrials(side)}</p>)}</>;

  if (a.complete && b.complete && pairs.every((p) => p.a === undefined || p.b === undefined)) return <p>{w.NO_COMMON_SEEDS}</p>;

  const shown: Shown = chosen ?? (of('different').length > 0 ? 'different' : 'all');
  const rows = shown === 'all' ? pairs : of(shown);
  return (
    <>
      <p className="muted">{w.SEEDS_NOTE}</p>
      {!a.complete && <p>{w.capped('A', a.rows.length)}</p>}
      {!b.complete && <p>{w.capped('B', b.rows.length)}</p>}
      <label className="compare-show">
        {w.SHOW_LABEL}
        <select
          value={shown}
          onChange={(e) => {
            setChosen(e.target.value as Shown);
            setLimit(STEP);
          }}
        >
          <option value="all">{`${w.ALL_SEEDS} (${formatCount(pairs.length)})`}</option>
          {w.MATCHES.map((m) => (
            <option key={m} value={m}>{`${w.matchLabel[m]} (${formatCount(of(m).length)})`}</option>
          ))}
        </select>
      </label>
      {rows.length === 0 ? (
        <p className="muted">{w.NONE_SHOWN}</p>
      ) : (
        <ScrollRegion key={shown} label={w.SEEDS_TITLE} hint={w.SCROLL_HINT} maxHeight={MAX_HEIGHT}>
          <table className="compare compare-seeds" aria-label={w.SEEDS_TABLE}>
            <thead>
              <tr>
                <th scope="col">Seed</th>
                <th scope="col">Run A</th>
                <th scope="col">Run B</th>
                <th scope="col">Compared</th>
              </tr>
            </thead>
            <tbody>
              {rows.slice(0, limit).map((p) => (
                <SeedRow key={p.seed} pair={p} runA={runA} runB={runB} />
              ))}
            </tbody>
          </table>
        </ScrollRegion>
      )}
      {rows.length > limit && (
        <p>
          <button type="button" className="secondary" onClick={() => setLimit(limit + STEP)}>
            {w.showMore(limit, rows.length)}
          </button>
        </p>
      )}
    </>
  );
}
