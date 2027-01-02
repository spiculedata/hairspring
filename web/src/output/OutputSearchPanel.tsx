import { useEffect, useRef, useState, type FormEvent } from 'react';
import { ErrorLine } from '../components/ErrorLine';
import { Loading } from '../components/Notices';
import { navigate, useSearch } from '../router';
import { OutputHits } from './OutputHits';
import { OutputSeeds } from './OutputSeeds';
import { answerSentence, filterLabel, gapSentences, LINES_NOT_REACHED, OUTPUT_INTRO } from './outputWording';
import { MAX_TEXT_CHARS, outputSearchPath, queryFromSearch, STREAMS, VERDICTS, type OutputQuery } from './query';
import { AroundSelect, SeedField, type SeedFieldHandle } from './SeedAndAround';
import './output.css';
import { useOutputSearch } from './useOutputSearch';

function SearchForm({ search, onSearch }: { search: string; onSearch: (q: OutputQuery) => void }) {
  const [draft, setDraft] = useState(() => queryFromSearch(search));
  // Another address fills the form in again, but keeps its elements: a rebuilt form would lose the keyboard's place.
  useEffect(() => setDraft(queryFromSearch(search)), [search]);
  const seed = useRef<SeedFieldHandle>(null);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (draft.text === '') return;
    const read = seed.current?.read() ?? { ok: true };
    if (read.ok) onSearch({ ...draft, seed: read.seed });
  };
  return (
    <form className="row filters output-search" role="search" aria-label="Search the output of this run" onSubmit={submit}>
      <label>
        Text in a line
        <input type="search" value={draft.text} maxLength={MAX_TEXT_CHARS} onChange={(e) => setDraft({ ...draft, text: e.target.value })} />
      </label>
      <label>
        Trials
        <select value={draft.verdict ?? ''} onChange={(e) => setDraft({ ...draft, verdict: VERDICTS.find((v) => v === e.target.value) })}>
          <option value="">All</option>
          {VERDICTS.map((v) => (
            <option key={v} value={v}>
              {filterLabel(v)}
            </option>
          ))}
        </select>
      </label>
      <label>
        Stream
        <select value={draft.stream ?? ''} onChange={(e) => setDraft({ ...draft, stream: STREAMS.find((s) => s === e.target.value) })}>
          <option value="">Both</option>
          {STREAMS.map((s) => (
            <option key={s} value={s}>
              {s}
            </option>
          ))}
        </select>
      </label>
      <SeedField ref={seed} search={search} />
      <AroundSelect value={draft.around} onChange={(around) => setDraft({ ...draft, around })} />
      <label className="inline-check">
        <input type="checkbox" checked={draft.ignoreCase} onChange={(e) => setDraft({ ...draft, ignoreCase: e.target.checked })} />
        Ignore case
      </label>
      <button type="submit" className="secondary" disabled={draft.text === ''}>
        Search
      </button>
    </form>
  );
}

function Results({ runId, query, turn }: { runId: string; query: OutputQuery; turn: number }) {
  const { seeds, hits, busy, error, more } = useOutputSearch(runId, query, turn);
  const areLinesMissing = !busy && hits !== undefined && hits.hits.length === 0 && hits.cursor !== undefined;
  return (
    <>
      <div role="status">
        {seeds !== undefined && <p className="lead">{busy && seeds.cursor !== undefined ? `Searching… ${seeds.read.trials.toLocaleString()} trials so far.` : answerSentence(seeds, query)}</p>}
      </div>
      {seeds === undefined && busy && <Loading what="the kept output" />}
      {error !== undefined && <ErrorLine message={error} />}
      {seeds !== undefined && (
        <>
          <ul className="notes">
            {gapSentences(seeds).map((s) => (
              <li key={s}>{s}</li>
            ))}
          </ul>
          {areLinesMissing && <p>{LINES_NOT_REACHED}</p>}
          {!busy && (seeds.cursor !== undefined || error !== undefined || areLinesMissing) && (
            <p>
              <button type="button" className="secondary" onClick={more}>
                Search the rest
              </button>
            </p>
          )}
          <OutputSeeds runId={runId} seeds={seeds} />
        </>
      )}
      {hits !== undefined && hits.hits.length > 0 && <OutputHits runId={runId} hits={hits} busy={busy} onMore={more} />}
    </>
  );
}

/**
 * The Output tab of a run: a search of what its trials wrote. The search is in the address, so it can be shared, and
 * Back leads to the one before. It needs only the run's id, so a page can put it wherever it likes.
 */
export function OutputSearchPanel({ runId }: { runId: string }) {
  const search = useSearch();
  const query = queryFromSearch(search);
  const [turn, setTurn] = useState(0);
  const onSearch = (q: OutputQuery) => {
    navigate(outputSearchPath(runId, q));
    setTurn((n) => n + 1);
  };
  return (
    <section aria-labelledby="output-search-title">
      <h2 id="output-search-title">Output</h2>
      <p className="muted">{OUTPUT_INTRO}</p>
      <SearchForm search={search} onSearch={onSearch} />
      {query.text !== '' && <Results key={search} runId={runId} query={query} turn={turn} />}
    </section>
  );
}
