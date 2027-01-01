import { useEffect, useState } from 'react';

const NAV_EVENT = 'hairspring:navigate';

/** The page an address is on. A run and its seeds are one page with tabs. */
const pageOf = (pathname: string): string => pathname.replace(/^(\/runs\/[^/]+)\/seeds$/, '$1');

/** Follows a link in the page. Another page starts at its top; another tab of the same one stays where the reader is. */
export function navigate(path: string): void {
  const before = pageOf(window.location.pathname);
  if (window.location.pathname + window.location.search !== path) window.history.pushState({}, '', path);
  if (pageOf(window.location.pathname) !== before) window.scrollTo?.(0, 0);
  window.dispatchEvent(new Event(NAV_EVENT));
}

/** Rewrites the address without adding a history entry or remounting the page: for state the address mirrors, like filters. */
export function replaceAddress(path: string): void {
  if (window.location.pathname + window.location.search !== path) window.history.replaceState({}, '', path);
}

/** Calls `fn` whenever the address changes by a link followed in the page (`navigate`) or by Back and Forward. Returns the unsubscribe function. */
export function onAddressChange(fn: () => void): () => void {
  window.addEventListener('popstate', fn);
  window.addEventListener(NAV_EVENT, fn);
  return () => {
    window.removeEventListener('popstate', fn);
    window.removeEventListener(NAV_EVENT, fn);
  };
}

function useLocationPart(read: () => string): string {
  const [value, setValue] = useState(read);
  useEffect(() => {
    const update = () => setValue(read());
    window.addEventListener('popstate', update);
    window.addEventListener(NAV_EVENT, update);
    return () => {
      window.removeEventListener('popstate', update);
      window.removeEventListener(NAV_EVENT, update);
    };
    // `read` only reads `window.location`, so it is the same for every render.
  }, []);
  return value;
}

export function usePath(): string {
  return useLocationPart(() => window.location.pathname);
}

/** The address's query string (with its leading `?`), which changes when the reader follows a link or goes back. */
export function useSearch(): string {
  return useLocationPart(() => window.location.search);
}

/** The address's fragment (with its leading `#`), which changes when the reader follows a link to another entry. */
export function useHash(): string {
  return useLocationPart(() => window.location.hash);
}

/** The seeds page of a run with the form for a branch open on one of its trials. */
export function branchFormPath(runId: string, seq: number): string | undefined {
  return RUN_ID.test(runId) && Number.isSafeInteger(seq) && seq >= 0 ? `/runs/${runId}/seeds#from-trial-${seq}` : undefined;
}

export const trialFromHash = (hash: string): string | undefined => /^#from-trial-(\d{1,16})$/.exec(hash)?.[1];

const MAX_SEED_DIGITS = 20;
const MAX_SEQ_DIGITS = 19;
const MAX_LINE_DIGITS = 9;
const RUN_ID = /^[A-Za-z0-9_-]{1,64}$/;

const isDigits = (s: string, max: number): boolean => s.length > 0 && s.length <= max && /^\d+$/.test(s);

/**
 * A run's page. An invalid id falls back to '/', which is the Overview page, not the run list (that is '/runs'). The
 * fallback is kept because `seedsPath` reads '/' as "no valid run"; do not use this as a link to the run list.
 */
export function runPath(runId: string): string {
  return RUN_ID.test(runId) ? `/runs/${runId}` : '/';
}

/** A failure's page, or undefined if the id is not plain (letters, digits, underscore, hyphen), so no other path can be reached. */
export function failurePath(failureId: string): string | undefined {
  return RUN_ID.test(failureId) ? `/failures/${failureId}` : undefined;
}

/** The failure page of a run's trial that ran a seed (a decimal string). Undefined if either piece is not valid. */
export function seedPath(runId: string, seed: string): string | undefined {
  return RUN_ID.test(runId) && isDigits(seed, MAX_SEED_DIGITS) ? `/runs/${runId}/seeds/${seed}` : undefined;
}

/** The failure page of a run's trial by its sequence number. */
export function trialPath(runId: string, seq: number): string | undefined {
  return RUN_ID.test(runId) && Number.isSafeInteger(seq) && seq >= 0 ? `/runs/${runId}/trials/${seq}` : undefined;
}

const STREAM_NAMES = ['stdout', 'stderr'] as const;
type OutputStream = (typeof STREAM_NAMES)[number];

/** A line of a trial's kept output, by its number in its stream (from 1). */
export interface OutputLine {
  readonly stream: OutputStream;
  readonly line: number;
  /** The number of the service that printed it, in a guest that runs several; left out for the test service. */
  readonly service?: number;
}

/** The most services a trial's record can name, as in the server. */
const MAX_SERVICES = 32;
const isServiceNumber = (n: number): boolean => Number.isInteger(n) && n >= 1 && n <= MAX_SERVICES;

/** The page of a trial, opened at a line of its output. */
export function outputLinePath(runId: string, seq: number, stream: OutputStream, line: number, service?: number): string | undefined {
  const trial = trialPath(runId, seq);
  const isPlace = Number.isSafeInteger(line) && line > 0 && (service === undefined || isServiceNumber(service));
  if (trial === undefined || !isPlace) return undefined;
  return `${trial}?stream=${stream}&line=${line}${service === undefined ? '' : `&service=${service}`}`;
}

/** The output line a trial page's query string names, or undefined if it does not name one. */
export function outputLineFromSearch(search: string): OutputLine | undefined {
  const p = new URLSearchParams(search);
  const stream = STREAM_NAMES.find((s) => s === p.get('stream'));
  const line = p.get('line') ?? '';
  if (stream === undefined || !isDigits(line, MAX_LINE_DIGITS) || Number(line) === 0) return undefined;
  const service = p.get('service');
  if (service === null) return { stream, line: Number(line) };
  return isDigits(service, MAX_LINE_DIGITS) && isServiceNumber(Number(service)) ? { stream, line: Number(line), service: Number(service) } : undefined;
}

export const isRunId = (s: string): boolean => RUN_ID.test(s);

/** The page that puts two runs side by side. A run that is missing or not a valid id is left out, and the page asks for it. */
export function comparePath(a?: string, b?: string): string {
  const p = new URLSearchParams();
  if (a !== undefined && isRunId(a)) p.set('a', a);
  if (b !== undefined && isRunId(b)) p.set('b', b);
  const text = p.toString();
  return text === '' ? '/compare' : `/compare?${text}`;
}

/** The page with the form that starts a run. */
export const START_PATH = '/start';

/** The start page with a target already chosen. The name is only ever text for the form to look up in the server's list. */
export function startPath(target?: string): string {
  return target === undefined || target === '' ? START_PATH : `${START_PATH}?${new URLSearchParams({ target }).toString()}`;
}

export const TARGETS_PATH = '/targets';

/** A target's page. Its name can hold any character, so it is encoded. */
export const targetPath = (name: string): string => `${TARGETS_PATH}/${encodeURIComponent(name)}`;

function decoded(part: string): string | undefined {
  try {
    return decodeURIComponent(part);
  } catch {
    return undefined;
  }
}

export type Route =
  | { name: 'overview' }
  | { name: 'runs' }
  | { name: 'start' }
  | { name: 'run'; id: string }
  | { name: 'seeds'; id: string }
  | { name: 'trial'; id: string; seq: string }
  | { name: 'seed'; id: string; seed: string }
  | { name: 'failures' }
  | { name: 'failure'; id: string }
  | { name: 'targets' }
  | { name: 'target'; target: string }
  | { name: 'workers' }
  | { name: 'glossary' }
  | { name: 'compare' }
  | { name: 'notfound' };

export function matchRoute(path: string): Route {
  const parts = path.split('/').filter(Boolean);
  if (parts.length === 0) return { name: 'overview' };
  if (parts.length === 1 && parts[0] === 'runs') return { name: 'runs' };
  if (parts.length === 1 && parts[0] === 'start') return { name: 'start' };
  if (parts.length === 2 && parts[0] === 'runs') return { name: 'run', id: parts[1] };
  if (parts.length === 3 && parts[0] === 'runs' && parts[2] === 'seeds' && RUN_ID.test(parts[1])) return { name: 'seeds', id: parts[1] };
  if (parts.length === 4 && parts[0] === 'runs' && !RUN_ID.test(parts[1])) return { name: 'notfound' };
  if (parts.length === 4 && parts[0] === 'runs' && parts[2] === 'trials' && isDigits(parts[3], MAX_SEQ_DIGITS)) {
    return { name: 'trial', id: parts[1], seq: parts[3] };
  }
  if (parts.length === 4 && parts[0] === 'runs' && parts[2] === 'seeds' && isDigits(parts[3], MAX_SEED_DIGITS)) {
    return { name: 'seed', id: parts[1], seed: parts[3] };
  }
  if (parts.length === 1 && parts[0] === 'failures') return { name: 'failures' };
  if (parts.length === 2 && parts[0] === 'failures') return { name: 'failure', id: parts[1] };
  if (parts.length === 1 && parts[0] === 'targets') return { name: 'targets' };
  if (parts.length === 2 && parts[0] === 'targets') {
    const target = decoded(parts[1]);
    return target === undefined ? { name: 'notfound' } : { name: 'target', target };
  }
  if (parts.length === 1 && parts[0] === 'workers') return { name: 'workers' };
  if (parts.length === 1 && parts[0] === 'glossary') return { name: 'glossary' };
  if (parts.length === 1 && parts[0] === 'compare') return { name: 'compare' };
  return { name: 'notfound' };
}
