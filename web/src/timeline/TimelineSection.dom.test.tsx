// @vitest-environment happy-dom
import axe from 'axe-core';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { api } from '../api';
import { resetMeForTests } from '../meStore';
import { detail } from '../trial/fixtures';
import { TrialView } from '../trial/TrialView';
import { isTrialDetail } from '../trial/types';
import type { Target } from '../types';
import { events, SHOP_EVENTS, SHOP_PLAN } from './fixtures';
import { RunWithoutFaults } from './RunWithoutFaults';
import { TimelineSection } from './TimelineSection';

const text = (): string => document.body.textContent ?? '';

describe('TimelineSection', () => {
  afterEach(cleanup);

  it('says what was carried out and how long before the last event it was over, and holds every event in a table', async () => {
    const { container } = render(<TimelineSection events={SHOP_EVENTS} faults={SHOP_PLAN} services={['web', 'orders', 'queue', 'db']} />);
    expect(text()).toContain('3 of 3 planned faults were carried out. No fault was going on at the last event; the last one had ended 1.610 s before.');
    expect(screen.getAllByRole('row')).toHaveLength(SHOP_EVENTS.list.length + 1);
    expect(screen.getByText('Fault 1 begins')).toBeTruthy();
    expect(container.querySelectorAll('.tl-lane')).toHaveLength(5);
    expect([...container.querySelectorAll('.tl-label')].map((l) => l.textContent)).toContain('1: cut off on back');
    expect(container.querySelectorAll('.tl-slowed')).toHaveLength(1);
    expect((await axe.run(container, { rules: { 'color-contrast': { enabled: false }, region: { enabled: false } } })).violations).toEqual([]);
  });

  it('is not there for a trial with one program', () => {
    const { container } = render(<TimelineSection services={[]} />);
    expect(container.innerHTML).toBe('');
  });

  it('says that events are missing and then nothing about the end', () => {
    render(<TimelineSection events={{ ...SHOP_EVENTS, lost: 88 }} faults={SHOP_PLAN} services={[]} />);
    expect(text()).toContain('88 later events were not kept');
    expect(text()).not.toContain('No fault was going on');
    expect(text()).not.toMatch(/All \d+ events/);
  });

  it('says so when a trial had faults and its events were not kept', () => {
    render(<TimelineSection faults={SHOP_PLAN} services={[]} />);
    expect(text()).toContain('its events were not kept');
    expect(document.querySelector('.tl')).toBeNull();
  });

  it('shows the text of the program as text, an unknown kind too', () => {
    const bad = '<img src=x>\u202e';
    render(<TimelineSection events={events([[0, 'zap', bad, { detail: bad, network: bad }]])} ends={[{ name: bad, signal: 9 }]} services={[bad]} />);
    expect(document.querySelector('img')).toBeNull();
    expect(text()).not.toContain('\u202e');
    expect(text()).toContain('zap');
    expect(text()).toContain('(signal 9)');
  });

  it('is part of the page of a trial, above the output, and a wrong shape is refused', () => {
    const d = detail();
    const one = { ...d, guest: { ...d.guest, events: SHOP_EVENTS, faults: SHOP_PLAN } };
    expect(isTrialDetail(one)).toBe(true);
    expect(isTrialDetail({ ...one, guest: { ...one.guest, events: [] } })).toBe(false);
    render(<TrialView detail={one} context={undefined} tails={{}} onDownload={() => undefined} />);
    expect(screen.getByRole('heading', { name: 'What happened, in guest time' })).toBeTruthy();
    expect(text()).toContain('Output lines have no time of their own');
    render(<TrialView detail={{ ...one, guest: { ...one.guest, detail: null } }} context={undefined} tails={{}} onDownload={() => undefined} />);
    expect(text()).not.toContain('only its row is shown');
  });
});

describe('RunWithoutFaults', () => {
  const target = (faults?: readonly string[]): Target => ({ name: 'shop', kind: 'compose', description: '', faults });
  beforeEach(() => {
    resetMeForTests();
    vi.spyOn(api, 'me').mockResolvedValue({ role: 'run', open_mode: false, can: { read: true, run: true, admin: false }, roles: ['read', 'run', 'admin'] });
  });
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it('starts the same seed without faults and opens the run', async () => {
    vi.spyOn(api, 'targets').mockResolvedValue([target(['cut'])]);
    const start = vi.spyOn(api, 'startRun').mockResolvedValue({ run: { id: 'run_2' } } as Awaited<ReturnType<typeof api.startRun>>);
    render(<RunWithoutFaults target="shop" seed="1041" />);
    const button = await screen.findByRole<HTMLButtonElement>('button', { name: 'Run again without the faults' });
    await waitFor(() => expect(button.disabled).toBe(false));
    fireEvent.click(button);
    await waitFor(() => expect(window.location.pathname).toBe('/runs/run_2'));
    expect(start).toHaveBeenCalledWith({ target: 'shop', seed: 1041, without_faults: true });
  });

  it.each([
    ['a target that has no faults', target(), '1'],
    ['a seed the browser cannot send exactly', target(['cut']), '18446744073709551615'],
  ])('is not offered for %s', async (_, t, seed) => {
    vi.spyOn(api, 'targets').mockResolvedValue([t]);
    const { container } = render(<RunWithoutFaults target="shop" seed={seed} />);
    await waitFor(() => expect(api.targets).toHaveBeenCalled());
    expect(container.innerHTML).toBe('');
  });
});
