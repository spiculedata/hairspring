// @vitest-environment happy-dom
import axe from 'axe-core';
import { cleanup, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { detail } from '../trial/fixtures';
import { TrialView } from '../trial/TrialView';
import { isTrialDetail } from '../trial/types';
import { events, planned, SHOP_EVENTS, SHOP_PLAN } from './fixtures';
import { TimelineSection } from './TimelineSection';
import { isFaultPlan } from './types';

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

  it('says of a kill that it was for good, and of a planned fault without an event only that', () => {
    const list = events([[0, 'start', 'tests'], [1000, 'stop', 'db', { fault: 1, detail: 'on:1' }], [2000, 'healthy', 'web']]);
    render(<TimelineSection events={list} faults={{ window_ns: 5e9, planned: [planned(1, 'kill', 'db', 1000, 0), planned(2, 'pause', 'web', 3900, 800)] }} services={[]} />);
    expect(text()).toContain('1 of 2 planned faults was carried out. Fault 1 was a kill, so its service stayed away.');
    expect(text()).toContain('No event tells of fault 2, planned for 3.900 s.');
    expect(text()).not.toContain('No event says that fault 1 ended');
  });

  it('does not blame the seed when no faults were planned, as in a run that left them out', () => {
    render(<TimelineSection events={events([[0, 'start', 'tests'], [5, 'over']])} faults={{ window_ns: 5e9, planned: [] }} services={[]} />);
    expect(text()).toContain('No faults were planned for this trial.');
    expect(text()).not.toContain('seed');
  });

  it('says how strong a slowed or lossy network was, where the fault begins', () => {
    const plan = { ...SHOP_PLAN, planned: SHOP_PLAN.planned.map((f) => (f.kind === 'delay' ? { ...f, amount: 12_500 } : f)) };
    render(<TimelineSection events={SHOP_EVENTS} faults={plan} services={[]} />);
    expect(screen.getAllByText(/12\.500 ms late/)).toHaveLength(1);
    cleanup();
    const loss = events([[0, 'go'], [10, 'loss', 'db', { fault: 1, detail: 'on:1' }], [20, 'loss', 'db', { fault: 1, detail: 'off:1' }]]);
    render(<TimelineSection events={loss} faults={{ window_ns: 5e9, planned: [{ ...planned(1, 'loss', 'db', 10, 10), amount: 235 }] }} services={[]} />);
    expect(screen.getAllByText(/23\.5% dropped/)).toHaveLength(1);
  });

  it('reads a planned fault of the whole machine, which names no service, and counts it', () => {
    const { service: _, ...whole } = planned(1, 'clock', '', 10, 0);
    const plan = { window_ns: 5e9, planned: [{ ...whole, amount: -5000 }] };
    expect(isFaultPlan(plan)).toBe(true);
    const { container } = render(<TimelineSection events={events([[0, 'go'], [10, 'clock', undefined, { fault: 1, detail: 'on:1' }]])} faults={plan} services={['db']} />);
    expect(text()).toContain('1 of 1 planned fault was carried out.');
    expect(container.querySelectorAll('.tl-lane')).toHaveLength(1);
    expect(isFaultPlan({ window_ns: 5e9, planned: [{ ...whole, amount: 'x' }] })).toBe(false);
  });

  it('draws nothing when no service has an event, and keeps the table', () => {
    const { container } = render(<TimelineSection events={events([[0, 'go'], [5e9, 'over']])} faults={{ window_ns: 5e9, planned: [] }} services={[]} />);
    expect(container.querySelector('.tl')).toBeNull();
    expect(text()).not.toContain('A gap is a service');
    expect(screen.getAllByRole('row')).toHaveLength(3);
  });

  it('writes a label out only where it ends before the next fault of its service', () => {
    const at = (ms: number) => ms * 1e6;
    const list = events([
      [0, 'go'],
      [at(1581), 'pause', 'db', { fault: 3 }], [at(1583), 'resume', 'db', { fault: 3 }],
      [at(2307), 'pause', 'db', { fault: 5 }], [at(2627), 'resume', 'db', { fault: 5 }],
      [at(5400), 'over'],
    ]);
    const { container } = render(<TimelineSection events={list} faults={{ window_ns: 5e9, planned: [planned(3, 'pause', 'db', at(1581), at(2)), planned(5, 'pause', 'db', at(2307), at(320))] }} services={[]} />);
    expect([...container.querySelectorAll('.tl-label')].map((l) => l.textContent)).toEqual(['3', '5: paused']);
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
    render(<TimelineSection events={events([[0, 'zap', bad, { detail: bad, network: bad }]])} services={[bad]} />);
    expect(document.querySelector('img')).toBeNull();
    expect(text()).not.toContain('\u202e');
    expect(text()).toContain('zap');
  });

  it('is part of the page of a trial, above the output, and a wrong shape is refused', () => {
    const d = detail();
    const one = { ...d, guest: { ...d.guest, events: SHOP_EVENTS, faults: SHOP_PLAN } };
    expect(isTrialDetail(one)).toBe(true);
    expect(isTrialDetail({ ...one, guest: { ...one.guest, events: [] } })).toBe(false);
    render(<TrialView detail={one} context={undefined} tails={{}} onDownload={() => undefined} />);
    expect(screen.getByRole('heading', { name: 'What happened, in guest time' })).toBeTruthy();
    expect(text()).toContain('Output lines have no time of their own');
  });
});
