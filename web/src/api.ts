import { isMe, type Me } from './me';
import { parseSse, type SseEvent } from './sse';
import type { StartRunBody, StartWithoutFaults } from './startRun';
import type { ConfirmStatus, Coverage, FailureChecks, FailureDetail, FailureSummary, PropertyPage, PropertyQuery, ReplayResult, Run, RunDetail, Target, WebhookStatus, Worker, WorkersOverview } from './types';

const TOKEN_KEY = 'hairspring.token';

export class ApiError extends Error {
  constructor(
    public status: number,
    message: string,
    /** How long the server asked callers to wait (429 Retry-After), in milliseconds. */
    public retryAfterMs?: number,
    /** The server's fixed name for this error, when it has one. */
    public code?: string,
  ) {
    super(message);
  }
}

/**
 * An answer this page cannot read. A server that was updated while the page was open is the usual reason, so it says what to
 * do; `what` is in the reader's words.
 */
export const unreadableAnswer = (what: string): ApiError =>
  new ApiError(502, `this page cannot read the server's answer about ${what}. Reload the page: the server may have been updated since it was opened. If that does not help, tell whoever runs the server`);

const MAX_RETRY_AFTER_MS = 300_000;

/** A `Retry-After` header (delta-seconds or an HTTP date) in milliseconds, capped; `undefined` if absent or invalid. */
export function parseRetryAfter(value: string | null, now: number): number | undefined {
  if (value === null) return undefined;
  const text = value.trim();
  const isDelta = /^\d+$/.test(text);
  if (!isDelta && !/[a-z]/i.test(text)) return undefined;
  const ms = isDelta ? Number(text) * 1000 : Date.parse(text) - now;
  if (!Number.isFinite(ms) || ms < 0) return undefined;
  return Math.min(ms, MAX_RETRY_AFTER_MS);
}

const isObject = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);

/** Checks the parts of a properties response the page reads, so a wrong-shaped body is an error and not a crash. */
export function isPropertyPage(v: unknown): v is PropertyPage {
  if (!isObject(v)) return false;
  if (typeof v.headline !== 'string' || !isObject(v.header) || !isObject(v.claim) || !isObject(v.counts_by_status)) return false;
  if (!Array.isArray(v.notes) || typeof v.total !== 'number' || !Array.isArray(v.properties)) return false;
  return v.properties.every((p) => isObject(p) && isObject(p.guest) && isObject(p.rate) && typeof p.status === 'string');
}

const isCount = (v: unknown): v is number => typeof v === 'number' && Number.isFinite(v) && v >= 0;

/** Checks the parts of a coverage response the chart reads, so a wrong-shaped body is an error and not a crash. */
export function isCoverage(v: unknown): v is Coverage {
  if (!isObject(v) || typeof v.run_id !== 'string' || !isCount(v.trials) || typeof v.downsampled !== 'boolean') return false;
  if (!Array.isArray(v.points)) return false;
  return v.points.every((p) => isObject(p) && isCount(p.seq) && isCount(p.ids_hit) && isCount(p.ids_true) && isCount(p.schedules));
}

type Listener = () => void;
const unauthorizedListeners = new Set<Listener>();

/** Called whenever the server answers 401 so the UI can ask for a token. */
export function onUnauthorized(fn: Listener): () => void {
  unauthorizedListeners.add(fn);
  return () => unauthorizedListeners.delete(fn);
}

export function getToken(): string | null {
  try {
    return sessionStorage.getItem(TOKEN_KEY);
  } catch {
    return null;
  }
}

let tokenVersion = 0;
const tokenListeners = new Set<Listener>();

/** Counts the tokens entered so far. A loader that stopped on a 401 depends on it to load again once a token is entered. */
export function getTokenVersion(): number {
  return tokenVersion;
}

/** Called whenever the token is set or cleared. Returns the unsubscribe function. */
export function onTokenChange(fn: Listener): () => void {
  tokenListeners.add(fn);
  return () => tokenListeners.delete(fn);
}

export function setToken(token: string | null): void {
  try {
    if (token) sessionStorage.setItem(TOKEN_KEY, token);
    else sessionStorage.removeItem(TOKEN_KEY);
  } catch {
    // Storage can be unavailable (private mode); the token then lives only until reload.
  }
  tokenVersion += 1;
  tokenListeners.forEach((fn) => fn());
}

function headers(json: boolean): Record<string, string> {
  const h: Record<string, string> = {};
  const token = getToken();
  if (token) h.Authorization = `Bearer ${token}`;
  if (json) h['Content-Type'] = 'application/json';
  return h;
}

async function failure(res: Response): Promise<ApiError> {
  if (res.status === 401) unauthorizedListeners.forEach((fn) => fn());
  let message = res.statusText || `HTTP ${res.status}`;
  let code: string | undefined;
  try {
    const body = await res.json();
    if (typeof body?.error === 'string') message = body.error;
    if (typeof body?.code === 'string') code = body.code;
  } catch {
    // Non-JSON error body: keep the status text.
  }
  return new ApiError(res.status, message, parseRetryAfter(res.headers.get('Retry-After'), Date.now()), code);
}

/** How long the role lookup may take before the UI treats it as unavailable and lets the server decide. */
export const ME_TIMEOUT_MS = 5000;

const NO_ANSWER = 'the server gave no answer. It may be stopped, or the network is down';

/** `fetch`, with a sentence in place of the browser's own when there is no answer. It stays a TypeError: `isNetworkFailure` reads that. */
async function send(path: string, init: RequestInit): Promise<Response> {
  try {
    return await fetch(path, init);
  } catch (e) {
    throw e instanceof TypeError ? new TypeError(NO_ANSWER, { cause: e }) : e;
  }
}

export async function request<T>(path: string, init: RequestInit = {}): Promise<T> {
  const res = await send(path, { ...init, headers: { ...headers(init.body !== undefined), ...(init.headers as Record<string, string>) } });
  if (!res.ok) throw await failure(res);
  return (await res.json()) as T;
}

/** A plain-text response (kept output), with the same token and error handling as `request`. */
export async function requestText(path: string, init: RequestInit = {}): Promise<string> {
  const res = await send(path, { ...init, headers: { ...headers(false), ...(init.headers as Record<string, string>) } });
  if (!res.ok) throw await failure(res);
  return res.text();
}

/** The bytes of a file, with the same token and error handling as `request`. */
export async function requestBlob(path: string): Promise<Blob> {
  const res = await send(path, { headers: headers(false) });
  if (!res.ok) throw await failure(res);
  return res.blob();
}

/** The properties URL for a run: each filter is encoded, so a prefix cannot add or override a parameter. */
export function propertiesUrl(runId: string, query: PropertyQuery): string {
  const params = new URLSearchParams();
  if (query.status) params.set('status', query.status);
  if (query.kind) params.set('kind', query.kind);
  if (query.q) params.set('q', query.q);
  if (query.sort) params.set('sort', query.sort);
  if (query.cursor) params.set('cursor', query.cursor);
  if (query.limit !== undefined) params.set('limit', String(query.limit));
  const qs = params.toString();
  return `/api/runs/${encodeURIComponent(runId)}/properties${qs ? `?${qs}` : ''}`;
}

export function failureChecksUrl(failureId: string): string {
  return `/api/failures/${encodeURIComponent(failureId)}/checks`;
}

export function failureConfirmUrl(failureId: string): string {
  return `/api/failures/${encodeURIComponent(failureId)}/confirm`;
}

export const api = {
  failureChecks: (failureId: string) => request<FailureChecks>(failureChecksUrl(failureId)),
  /** Whether a confirmation of the failure is running on the server. */
  confirmStatus: (failureId: string) => request<ConfirmStatus>(failureConfirmUrl(failureId)),
  /** Asks the server to run a confirmation of the failure on its own engine. Answers at once; the work goes on there. */
  startConfirmation: (failureId: string) => request<{ accepted: boolean }>(failureConfirmUrl(failureId), { method: 'POST' }),
  properties: async (runId: string, query: PropertyQuery = {}, signal?: AbortSignal): Promise<PropertyPage> => {
    const body = await request<unknown>(propertiesUrl(runId, query), { signal });
    if (!isPropertyPage(body)) throw unreadableAnswer('the properties');
    return body;
  },
  coverage: async (runId: string, signal?: AbortSignal): Promise<Coverage> => {
    const body = await request<unknown>(`/api/runs/${encodeURIComponent(runId)}/coverage`, { signal });
    if (!isCoverage(body)) throw unreadableAnswer('the coverage');
    return body;
  },
  me: async (): Promise<Me> => {
    const controller = new AbortController();
    const timer = setTimeout(() => controller.abort(), ME_TIMEOUT_MS);
    let body: unknown;
    try {
      body = await request<unknown>('/api/me', { signal: controller.signal });
    } finally {
      clearTimeout(timer);
    }
    if (!isMe(body)) throw unreadableAnswer('your access');
    return body;
  },
  /** `{ status, version }`, and `organisation` when the server has a name and this caller has a valid token. Read with `organisationName`. */
  health: () => request<unknown>('/api/health'),
  targets: async () => (await request<{ targets: Target[] }>('/api/targets')).targets,
  runs: async (limit = 50) => (await request<{ runs: Run[] }>(`/api/runs?limit=${limit}`)).runs,
  run: (id: string) => request<RunDetail>(`/api/runs/${encodeURIComponent(id)}`),
  startRun: (body: StartRunBody | StartWithoutFaults) => request<{ run: Run }>('/api/runs', { method: 'POST', body: JSON.stringify(body) }),
  cancel: (id: string) => request<{ cancelled: boolean }>(`/api/runs/${encodeURIComponent(id)}/cancel`, { method: 'POST', body: '{}' }),
  failures: async (limit = 50) => (await request<{ failures: FailureSummary[] }>(`/api/failures?limit=${limit}`)).failures,
  failure: (id: string) => request<FailureDetail>(`/api/failures/${encodeURIComponent(id)}`),
  replay: (bundle: string) => request<ReplayResult>('/api/replay', { method: 'POST', body: JSON.stringify({ bundle }) }),
  workers: async () => (await request<{ workers: Worker[] }>('/api/workers')).workers,
  /** The workers and, from a server that reports it, the queue behind them. */
  workersOverview: async () => {
    const body = await request<WorkersOverview>('/api/workers');
    if (!Array.isArray(body?.workers)) throw new Error('The server answered, but not with a list of workers.');
    return body;
  },
  /** Whether a message is sent when a run ends, and how the last ones went. For an admin. */
  webhook: () => request<WebhookStatus>('/api/webhook'),
};

/** Streams run events with fetch (EventSource cannot send an Authorization header), those after the event `after` when it is given. */
export async function streamRunEvents(runId: string, onEvent: (e: SseEvent) => void, signal: AbortSignal, after = ''): Promise<void> {
  const query = after === '' ? '' : `?after=${encodeURIComponent(after)}`;
  const res = await send(`/api/runs/${encodeURIComponent(runId)}/events${query}`, { headers: headers(false), signal });
  if (!res.ok || !res.body) throw await failure(res);
  const reader = res.body.getReader();
  const decoder = new TextDecoder();
  let buffer = '';
  for (;;) {
    const { done, value } = await reader.read();
    if (done) return;
    buffer += decoder.decode(value, { stream: true });
    const { events, rest } = parseSse(buffer);
    buffer = rest;
    events.forEach(onEvent);
  }
}
