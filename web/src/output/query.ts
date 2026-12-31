/** What the reader asked for, as the page's address keeps it and as the server takes it. */
import type { StreamName } from '../trial/types';
import { runPath } from '../router';

/** The longest text the server looks for. */
export const MAX_TEXT_CHARS = 200;
export const VERDICTS = ['violation', 'pass', 'inconclusive', 'cut', 'unusable', 'infra'] as const;
export const STREAMS: readonly StreamName[] = ['stdout', 'stderr'];

export interface OutputQuery {
  readonly text: string;
  readonly ignoreCase: boolean;
  readonly verdict?: string;
  readonly stream?: StreamName;
}

export const EMPTY_QUERY: OutputQuery = { text: '', ignoreCase: false };

/** The search an address names. A filter it does not know is left out; the text is taken as it is. */
export function queryFromSearch(search: string): OutputQuery {
  const p = new URLSearchParams(search);
  return {
    text: p.get('q') ?? '',
    ignoreCase: p.get('case') === 'ignore',
    verdict: VERDICTS.find((v) => v === p.get('verdict')),
    stream: STREAMS.find((s) => s === p.get('stream')),
  };
}

/** The address of a run's Output tab with this search. */
export function outputSearchPath(runId: string, q: OutputQuery): string {
  const p = new URLSearchParams({ tab: 'output' });
  if (q.text !== '') p.set('q', q.text);
  if (q.ignoreCase) p.set('case', 'ignore');
  if (q.verdict !== undefined) p.set('verdict', q.verdict);
  if (q.stream !== undefined) p.set('stream', q.stream);
  return `${runPath(runId)}?${p.toString()}`;
}

/** The address of an endpoint for this search: `search` for the lines, `seeds` for which trials have the text. */
export function outputApiUrl(runId: string, end: 'search' | 'seeds', q: OutputQuery, page: { cursor?: string; limit: number }): string {
  const p = new URLSearchParams({ q: q.text, limit: String(page.limit) });
  if (q.ignoreCase) p.set('ignore_case', 'true');
  if (q.verdict !== undefined) p.set('verdict', q.verdict);
  if (q.stream !== undefined) p.set('stream', q.stream);
  if (page.cursor !== undefined) p.set('cursor', page.cursor);
  return `/api/runs/${encodeURIComponent(runId)}/output/${end}?${p.toString()}`;
}
