// @vitest-environment happy-dom
import axe from 'axe-core';
import { cleanup, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { api } from '../api';
import { historyApi } from '../history/api';
import * as listApi from '../lists/listApi';
import { matchRoute, targetPath } from '../router';
import { seedsApi } from '../seeds/api';
import { SHOP_EVENTS, SHOP_PLAN } from '../timeline/fixtures';
import { trialApi } from '../trial/api';
import { detail, trialRow } from '../trial/fixtures';
import type { Run, Target } from '../types';
import { TargetPage } from './TargetPage';

const shop: Target = { name: 'shop', kind: 'compose', description: 'A small shop', backend: 'dhyve', capabilities: null, budget: { max_steps: 1, max_trials: 400, wall_secs: 600 }, faults: ['cut', 'pause'] };
const run = { id: 'run_1', target: 'shop', backend: 'dhyve', state: 'failed', seed: 1, created_at: 1, trials: 3, steps: 0 } as unknown as Run;
const text = (): string => document.body.textContent ?? '';

describe('TargetPage', () => {
  beforeEach(() => {
    vi.spyOn(api, 'targets').mockResolvedValue([shop, { ...shop, name: 'plain', kind: 'process', faults: undefined }]);
    vi.spyOn(historyApi, 'history').mockResolvedValue({ target: 'shop', runs: [], more_runs: false, total: 0, properties: [] });
    vi.spyOn(listApi, 'runsPage').mockResolvedValue({ items: [run], nextCursor: undefined });
    vi.spyOn(seedsApi, 'trials').mockResolvedValue({ run_id: 'run_1', trials: [trialRow({ seq: 2, verdict: 'pass' }), trialRow({ seq: 7 })], next_cursor: null, scanned_trials: 2 });
    const d = detail();
    vi.spyOn(trialApi, 'detail').mockResolvedValue({ ...d, trial: trialRow({ seq: 7 }), guest: { ...d.guest, events: { ...SHOP_EVENTS, list: [...SHOP_EVENTS.list, { seq: 11, at_ns: 7e9, kind: 'end', service: 'db', detail: '1' }] }, faults: SHOP_PLAN } });
  });
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it('shows the services of a target that has several, as its failed trial left them', async () => {
    const { container } = render(<TargetPage name="shop" />);
    const link = await screen.findByRole('link', { name: 'trial 7' });
    expect(link.getAttribute('href')).toBe('/runs/run_1/trials/7');
    expect(trialApi.detail).toHaveBeenCalledWith('run_1', 7);
    expect(screen.getByText('queue').closest('tr')?.textContent).toBe('queuecut off, pausedno end of its own seen');
    expect(screen.getByText('db').closest('tr')?.textContent).toContain('exit code 1');
    expect(screen.getByText('tests').closest('tr')?.textContent).toContain('runs the test');
    expect(text()).toContain('cut a network link, pause a service');
    expect(screen.getByRole('link', { name: 'All runs of this target' }).getAttribute('href')).toBe('/runs?target=shop');
    expect((await axe.run(container, { rules: { 'color-contrast': { enabled: false }, region: { enabled: false } } })).violations).toEqual([]);
  });

  it('asks for no trial and shows no such section for a target of one program', async () => {
    render(<TargetPage name="plain" />);
    await screen.findByRole('heading', { name: 'Newest runs' });
    expect(screen.queryByRole('heading', { name: 'Services' })).toBeNull();
    expect(screen.getByText('Faults').nextElementSibling?.textContent).toBe('not known: this server does not have the backend');
    expect(text()).toContain('Start from a moment');
    expect(seedsApi.trials).not.toHaveBeenCalled();
  });

  it('does not say how a service ended when later events were lost', async () => {
    const d = detail();
    vi.mocked(trialApi.detail).mockResolvedValue({ ...d, trial: trialRow({ seq: 7 }), guest: { ...d.guest, events: { ...SHOP_EVENTS, lost: 3 }, faults: SHOP_PLAN } });
    render(<TargetPage name="shop" />);
    expect((await screen.findByText('queue')).closest('tr')?.textContent).toContain('not known: not all events were kept');
  });

  it('says when nothing was kept, and when there is no such target', async () => {
    vi.mocked(seedsApi.trials).mockResolvedValue({ run_id: 'run_1', trials: [], next_cursor: null, scanned_trials: 0 });
    render(<TargetPage name="shop" />);
    await waitFor(() => expect(text()).toContain('kept nothing of its services'));
    cleanup();
    render(<TargetPage name="gone" />);
    await waitFor(() => expect(text()).toContain('No such target'));
  });

  it('has an address for any name', () => {
    expect(matchRoute(targetPath('a/b c?'))).toEqual({ name: 'target', target: 'a/b c?' });
    expect(matchRoute('/targets/%zz')).toEqual({ name: 'notfound' });
  });
});
