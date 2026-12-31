// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from 'vitest';
import { ApiError, setToken } from '../api';
import { DONE, record } from './experimentFixtures';
import { endOf, experimentsApi, reached } from './experimentsApi';

const serve = (body: unknown, status = 200) => {
  const fetched = vi.fn(async (_url: string, _init?: RequestInit) => new Response(JSON.stringify(body), { status }));
  vi.stubGlobal('fetch', fetched);
  return fetched;
};

afterEach(() => {
  setToken(null);
  vi.unstubAllGlobals();
});

describe('experimentsApi', () => {
  it('sends the request to the run and gives the record', async () => {
    const fetched = serve({ experiment: record({ state: 'running', end: null, finished_at: null }) }, 202);
    const body = { trial: 16, at: { branches: 1 }, command: ['/bin/ls'], time_ms: 1, output_kib: 1 };
    expect((await experimentsApi.start('run/1', body)).id).toBe('exp_1');
    const [url, init] = fetched.mock.calls[0];
    expect([url, init?.method, JSON.parse(String(init?.body))]).toEqual(['/api/runs/run%2F1/experiments', 'POST', body]);
  });

  it('gives the server’s refusal with its wait', async () => {
    vi.stubGlobal('fetch', async () => new Response('{"error":"another experiment is running"}', { status: 429, headers: { 'Retry-After': '10' } }));
    await expect(experimentsApi.list('r')).rejects.toMatchObject({ status: 429, message: 'another experiment is running', retryAfterMs: 10_000 });
  });

  it.each([
    ['no mark that it is an experiment', { ...record(), experiment: undefined }],
    ['a state it does not know', { ...record(), state: 'paused' }],
    ['neither a command nor a file', { ...record(), request: { at: { branches: 1 } } }],
    ['no moment', { ...record(), request: { command: ['a'] } }],
    ['a command that is not text', { ...record(), request: { at: { branches: 1 }, command: [1] } }],
    ['a time that is not a number', { ...record(), started_at: 'now' }],
  ])('does not take a record with %s', async (_what, bad) => {
    serve({ enabled: true, experiments: [bad, record()] });
    expect(await experimentsApi.list('r')).toEqual({ enabled: true, experiments: [record()], unreadable: 1 });
    serve({ experiment: bad });
    await expect(experimentsApi.get('e')).rejects.toBeInstanceOf(ApiError);
    await expect(experimentsApi.start('r', { trial: 0, at: { branches: 1 }, copy: '/a' })).rejects.toThrow(/cannot read the server's answer/);
  });

  it('does not take an answer with lines of another shape', async () => {
    serve({ experiment: record(), answer: { lines: [{ stream: 'tty', text: 'x' }], file_bytes: 0 } });
    await expect(experimentsApi.get('e')).rejects.toBeInstanceOf(ApiError);
  });

  it('asks for a file with the token, and gives its bytes', async () => {
    setToken('secret-token');
    const fetched = vi.fn(async (_url: string, _init?: RequestInit) => new Response(new Uint8Array([0, 255]), { headers: { 'Content-Type': 'text/html' } }));
    vi.stubGlobal('fetch', fetched);
    const file = await experimentsApi.file('exp_1');
    expect(new Uint8Array(await file.arrayBuffer())).toEqual(new Uint8Array([0, 255]));
    // Whatever the header says, a browser has no reason to open it.
    expect(file.type).toBe('application/octet-stream');
    expect(fetched.mock.calls[0][0]).toBe('/api/experiments/exp_1/file');
    expect(fetched.mock.calls[0][1]?.headers).toMatchObject({ Authorization: 'Bearer secret-token' });
  });
});

describe('endOf', () => {
  it('reads each end, and says when it cannot', () => {
    expect(endOf(DONE)).toEqual({ kind: 'done', code: 7, signal: 0, bytes: 20, cut: false, late: false });
    expect(endOf({ ...DONE, file_sha256: 'ab' })).toMatchObject({ sha256: 'ab' });
    expect(endOf({ branches: 1, not_done: 'exec', errno: 2, why: 'no such program' })).toEqual({ kind: 'not_done', why: 'no such program' });
    expect(endOf({ error: 'no machine' })).toEqual({ kind: 'error', why: 'no machine' });
    expect(endOf({ ...DONE, code: '7' })).toEqual({ kind: 'unknown' });
  });

  it('gives no place when none was reached', () => {
    expect([reached(record()), reached(record({ end: { ...DONE, branches: 0 } })), reached(record({ end: null }))]).toEqual([5001, null, null]);
  });
});
