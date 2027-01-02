// @vitest-environment happy-dom
import { cleanup, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { api } from '../api';
import { resetMeForTests } from '../meStore';
import type { Capabilities, FailureDetail, Target } from '../types';
import { FailurePage } from './FailurePage';

beforeEach(() => {
  resetMeForTests();
  vi.spyOn(api, 'failure').mockResolvedValue(failure);
  vi.stubGlobal('fetch', vi.fn(async (url: string) =>
    url.endsWith('/checks')
      ? new Response(JSON.stringify({ failure_id: 'f_abc', finding: 'candidate', confirmation_id: null, environment_pinned: false, checks: [] }))
      : new Response('{}', { status: 404 })));
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

const failure: FailureDetail = {
  record: { id: 'f_abc', run_id: 'run_1', target: 'seats', message: 'm', original_len: 3, shrunk_len: 1, bundle_hash: 'cd'.repeat(32), created_at: 1 },
  steps: [],
  bundle: 'the bundle text',
};
const can = (over: Partial<Capabilities>): Capabilities => ({
  replay: false, confirm: false, shrink: false, strict_verify: false, snapshot_branch: false, fault_injection: false, multi_process: false, ...over,
});
const target = (capabilities: Capabilities | null | undefined): Target => ({ name: 'seats', kind: 'process', description: '', backend: 'dhyve', capabilities });

describe('FailurePage and what the backend can do', () => {
  it('offers no Replay where the backend cannot replay, and says what to do instead', async () => {
    vi.spyOn(api, 'targets').mockResolvedValue([target(can({}))]);
    render(<FailurePage id="f_abc" />);
    expect(await screen.findByText(/dhyve backend cannot replay a recorded failure/)).toBeTruthy();
    expect(screen.queryByRole('button', { name: 'Replay' })).toBeNull();
    expect(screen.getByRole('button', { name: 'Download bundle' })).toBeTruthy();
  });

  it('does not tell the reader to install Hermit where the backend has no confirmation', async () => {
    vi.spyOn(api, 'targets').mockResolvedValue([target(can({ replay: true }))]);
    render(<FailurePage id="f_abc" />);
    expect(await screen.findByText(/dhyve backend has no confirmation checks/)).toBeTruthy();
    expect(document.querySelector('.ladder')).toBeNull();
    expect(document.body.textContent).not.toContain('Not reached');
    expect(document.body.textContent).not.toContain('It needs Hermit');
    expect(document.body.textContent).not.toContain('hairspring confirm');
    expect(screen.getByRole('button', { name: 'Replay' })).toBeTruthy();
  });

  it('offers both for a finding of a branch whose bundle holds the way to its moment', async () => {
    const bundle = 'hairspring-bundle v2\nparam.branch_of=run_a/1\nparam.branch_way=[]\nseed=5\n';
    vi.spyOn(api, 'failure').mockResolvedValue({ ...failure, bundle });
    vi.spyOn(api, 'targets').mockResolvedValue([target(can({ replay: true, confirm: true }))]);
    render(<FailurePage id="f_abc" />);
    expect(await screen.findByRole('button', { name: 'Replay' })).toBeTruthy();
    await waitFor(() => expect(document.body.textContent).toContain('hairspring confirm'));
    expect(document.body.textContent).not.toContain('older version');
  });

  it('offers neither for an older finding of a branch, whatever the backend can do, and says what to do', async () => {
    vi.spyOn(api, 'failure').mockResolvedValue({ ...failure, bundle: 'hairspring-bundle v2\nparam.branch_of=run_a/1\nseed=5\n' });
    vi.spyOn(api, 'targets').mockResolvedValue([target(can({ replay: true, confirm: true }))]);
    render(<FailurePage id="f_abc" />);
    expect(await screen.findByText(/Run the branch again and use the new finding: this one cannot be replayed/)).toBeTruthy();
    expect(await screen.findByText(/this one cannot be confirmed/)).toBeTruthy();
    expect(screen.queryByRole('button', { name: 'Replay' })).toBeNull();
    expect(document.body.textContent).not.toContain('hairspring confirm');
  });

  it('says a slow confirmation takes minutes, and does not name Hermit, where the backend states its own limit', async () => {
    vi.spyOn(api, 'targets').mockResolvedValue([{ ...target(can({ replay: true, confirm: true })), confirm_wall_secs: 1800 }]);
    render(<FailurePage id="f_abc" />);
    expect(await screen.findByText(/It takes minutes/)).toBeTruthy();
    expect(document.body.textContent).toContain('hairspring confirm');
    expect(document.body.textContent).not.toContain('It needs Hermit');
  });

  it.each([
    ['the backend can do both', [target(can({ replay: true, confirm: true }))]],
    ['the server does not know', [target(null)]],
    ['an old server says nothing', [target(undefined)]],
    ['the target is gone', []],
  ])('offers both when %s', async (_name, targets) => {
    vi.spyOn(api, 'targets').mockResolvedValue(targets);
    render(<FailurePage id="f_abc" />);
    expect(await screen.findByRole('button', { name: 'Replay' })).toBeTruthy();
    await waitFor(() => expect(document.body.textContent).toContain('hairspring confirm'));
  });

  it('keeps the page and offers both when the targets do not load', async () => {
    vi.spyOn(api, 'targets').mockRejectedValue(new Error('no'));
    render(<FailurePage id="f_abc" />);
    expect(await screen.findByRole('button', { name: 'Replay' })).toBeTruthy();
    await waitFor(() => expect(document.body.textContent).toContain('hairspring confirm'));
  });
});
