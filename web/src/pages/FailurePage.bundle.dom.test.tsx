// @vitest-environment happy-dom
import { cleanup, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { api } from '../api';
import type { FailureDetail } from '../types';
import { FailurePage } from './FailurePage';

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

describe('FailurePage bundle', () => {
  it('shows the bundle in a box a keyboard reader can scroll, with a name', async () => {
    vi.spyOn(api, 'failure').mockResolvedValue(failure);
    vi.stubGlobal('fetch', vi.fn(async () => new Response('{}', { status: 404 })));
    render(<FailurePage id="f_abc" />);
    const bundle = await screen.findByLabelText('Bundle text');
    expect(bundle.tagName).toBe('PRE');
    expect(bundle.getAttribute('tabindex')).toBe('0');
    expect(bundle.textContent).toBe('the bundle text');
  });

  it('speaks of no steps for a failure of one seed, which has none', async () => {
    vi.spyOn(api, 'failure').mockResolvedValue({ ...failure, record: { ...failure.record, original_len: 0, shrunk_len: 0 } });
    vi.stubGlobal('fetch', vi.fn(async () => new Response('{}', { status: 404 })));
    render(<FailurePage id="f_abc" />);
    await screen.findByLabelText('Bundle text');
    expect(screen.getByRole('heading', { level: 1 }).textContent).toBe('seats: a stored failure');
    expect(screen.queryByRole('heading', { name: 'Steps' })).toBeNull();
  });

  it('offers Copy bundle next to the other copy buttons', async () => {
    vi.spyOn(api, 'failure').mockResolvedValue(failure);
    vi.stubGlobal('fetch', vi.fn(async () => new Response('{}', { status: 404 })));
    render(<FailurePage id="f_abc" />);
    expect(await screen.findByRole('button', { name: 'Copy bundle' })).toBeTruthy();
  });

  it('leads back to the run it came from, by the name of its target', async () => {
    vi.spyOn(api, 'failure').mockResolvedValue(failure);
    vi.stubGlobal('fetch', vi.fn(async () => new Response('{}', { status: 404 })));
    render(<FailurePage id="f_abc" />);
    const trail = await screen.findByRole('navigation', { name: 'Breadcrumb' });
    const back = trail.querySelectorAll('a')[1];
    expect(back.textContent).toBe(`Run of ${failure.record.target}`);
    expect(back.getAttribute('href')).toBe('/runs/run_1');
  });
});
