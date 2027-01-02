import { afterEach, describe, expect, it, vi } from 'vitest';
import { ApiError, request } from './api';
import { isNetworkFailure } from './pollPolicy';

describe('isNetworkFailure', () => {
  it('is true for the TypeError fetch throws when no response arrived', () => {
    expect(isNetworkFailure(new TypeError('Failed to fetch'))).toBe(true);
  });

  it('is false for any answer from the server, including a 500', () => {
    expect(isNetworkFailure(new ApiError(500, 'HTTP 500'))).toBe(false);
    expect(isNetworkFailure(new ApiError(502, 'bad shape'))).toBe(false);
  });

  it('is false for other errors, such as a body that is not JSON', () => {
    expect(isNetworkFailure(new SyntaxError('Unexpected token'))).toBe(false);
    expect(isNetworkFailure('Failed to fetch')).toBe(false);
  });
});

describe('a request without an answer', () => {
  afterEach(() => vi.unstubAllGlobals());

  it('says so in words of ours, and still counts as a failure of the network', async () => {
    vi.stubGlobal('fetch', vi.fn(() => Promise.reject(new TypeError('Failed to fetch'))));
    const error = await request('/api/runs').catch((e: unknown) => e);
    expect((error as Error).message).toBe('the server gave no answer. It may be stopped, or the network is down');
    expect(isNetworkFailure(error)).toBe(true);
  });

  it('leaves a request that was given up as it is', async () => {
    const gone = new DOMException('gone', 'AbortError');
    vi.stubGlobal('fetch', vi.fn(() => Promise.reject(gone)));
    await expect(request('/api/runs')).rejects.toBe(gone);
  });
});
