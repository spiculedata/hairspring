// @vitest-environment happy-dom
import { cleanup, render, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { detail } from '../trial/fixtures';
import type { FailureSummary } from '../types';
import { FailureActions } from './FailureActions';

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const json = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status });
const record: FailureSummary = { id: 'f_abc', run_id: 'run_0123456789abcdef', target: 'seats', message: 'm', original_len: 3, shrunk_len: 1, bundle_hash: 'cd'.repeat(32), created_at: 1 };

function stubTrials(trials: unknown[], status = 200) {
  vi.stubGlobal('fetch', vi.fn(async () => (status === 200 ? json({ run_id: record.run_id, trials, next_cursor: null }) : json({ error: 'x' }, status))));
}

const mount = () => render(<FailureActions record={record} seed="205" />);

describe('FailureActions', () => {
  it('asks for the trial that ran the seed of this failure, and nothing else', async () => {
    stubTrials([]);
    mount();
    await waitFor(() => expect(vi.mocked(fetch)).toHaveBeenCalled());
    expect(vi.mocked(fetch).mock.calls[0][0]).toBe('/api/runs/run_0123456789abcdef/trials?seed=205&limit=1');
  });

  it('links to the trial page for that trial', async () => {
    stubTrials([detail().trial]);
    const { container } = mount();
    await waitFor(() => expect(container.querySelector('a[href="/runs/run_0123456789abcdef/trials/16"]')).not.toBeNull());
    expect(container.querySelector('a')?.textContent).toBe('Open trial 16');
  });

  it('shows no link when the run kept no trial of the seed, and no error when the lookup fails', async () => {
    stubTrials([]);
    const first = mount();
    await waitFor(() => expect(vi.mocked(fetch)).toHaveBeenCalled());
    expect(first.container.querySelector('a')).toBeNull();
    cleanup();
    stubTrials([], 503);
    const second = mount();
    await waitFor(() => expect(vi.mocked(fetch)).toHaveBeenCalled());
    expect(second.container.querySelector('a')).toBeNull();
    expect(second.container.querySelector('[role="alert"]')).toBeNull();
  });

  it('looks for no trial when the seed is not known', () => {
    stubTrials([detail().trial]);
    const { container } = render(<FailureActions record={record} />);
    expect(vi.mocked(fetch)).not.toHaveBeenCalled();
    expect(container.querySelector('a')).toBeNull();
  });

  it('offers copy link and copy summary', () => {
    stubTrials([]);
    const { container } = mount();
    expect([...container.querySelectorAll('button')].map((b) => b.textContent)).toEqual(['Copy link', 'Copy summary']);
  });

  it('offers copy bundle too when the bundle is given, and only then', () => {
    stubTrials([]);
    const { container } = render(<FailureActions record={record} bundle="bundle text" />);
    expect([...container.querySelectorAll('button')].map((b) => b.textContent)).toEqual(['Copy link', 'Copy summary', 'Copy bundle']);
  });

  describe('when the run changes', () => {
    const other: FailureSummary = { ...record, id: 'f_def', run_id: 'run_fedcba9876543210' };

    function deferredFetch() {
      const waiting: Array<(r: Response) => void> = [];
      vi.stubGlobal('fetch', vi.fn(() => new Promise<Response>((resolve) => waiting.push(resolve))));
      return waiting;
    }
    const trialsBody = (run: string, trials: unknown[]) => json({ run_id: run, trials, next_cursor: null });

    it('drops the previous run link at once and shows none if the new run has no failing trial', async () => {
      const waiting = deferredFetch();
      const view = render(<FailureActions record={record} seed="3" />);
      waiting[0](trialsBody(record.run_id, [detail().trial]));
      await waitFor(() => expect(view.container.querySelector('a')).not.toBeNull());
      view.rerender(<FailureActions record={other} seed="3" />);
      expect(view.container.querySelector('a')).toBeNull();
      waiting[1](trialsBody(other.run_id, []));
      await waitFor(() => expect(vi.mocked(fetch)).toHaveBeenCalledTimes(2));
      expect(view.container.querySelector('a')).toBeNull();
    });

    it('ignores a lookup for the earlier run that answers after the run changed or the page went away', async () => {
      const waiting = deferredFetch();
      const view = render(<FailureActions record={record} seed="3" />);
      view.rerender(<FailureActions record={other} seed="3" />);
      waiting[0](trialsBody(record.run_id, [detail().trial]));
      await new Promise((r) => setTimeout(r, 20));
      expect(view.container.querySelector('a')).toBeNull();
    });
  });
});
