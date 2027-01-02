// @vitest-environment happy-dom
import axe from 'axe-core';
import { cleanup, render, screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { detail } from '../trial/fixtures';
import { TrialView } from '../trial/TrialView';
import { isTrialDetail } from '../trial/types';
import { events, planned, SHOP_EVENTS, SHOP_PLAN } from './fixtures';
import { neverAsked } from './model';
import { TimelineSection } from './TimelineSection';
import { isFaultPlan } from './types';

const text = (): string => document.body.textContent ?? '';
/** The cells of each row of the table with this name. */
const rowsOf = (name: string): string[][] =>
  within(screen.getByRole('table', { name })).getAllByRole('row').map((r) => [...r.children].map((c) => c.textContent ?? ''));

describe('TimelineSection', () => {
  afterEach(cleanup);

  it('says what was carried out and how long before the last event it was over, and holds every event in a table', async () => {
    const { container } = render(<TimelineSection events={SHOP_EVENTS} faults={SHOP_PLAN} services={['web', 'orders', 'queue', 'db']} />);
    expect(text()).toContain('3 of 3 planned faults were carried out. No fault was going on at the last event; the last one had ended 1.610 s before.');
    expect(rowsOf('Events of the trial')).toHaveLength(SHOP_EVENTS.list.length + 1);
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
    expect(rowsOf('Planned faults').slice(1)).toEqual([
      ['1', 'kill a service', 'db', '1.000 s', '–', '–', 'Not started again'],
      ['2', 'pause a service', 'web', '3.900 s', '0.800 s', '–', 'No event of it: the trial is taken to have ended by then'],
    ]);
    expect(text()).not.toContain('No event says that fault 1 ended');
  });

  it('does not blame the seed when no faults were planned, as in a run that left them out', () => {
    render(<TimelineSection events={events([[0, 'start', 'tests'], [5, 'over']])} faults={{ window_ns: 5e9, planned: [] }} services={[]} />);
    expect(text()).toContain('No faults were planned for this trial.');
    expect(text()).not.toContain('seed');
  });

  it('says how strong a slowed or lossy network was planned to be', () => {
    const plan = { ...SHOP_PLAN, planned: SHOP_PLAN.planned.map((f) => (f.kind === 'delay' ? { ...f, amount: 12_500 } : f)) };
    render(<TimelineSection events={SHOP_EVENTS} faults={plan} services={[]} />);
    expect(screen.getAllByText(/12\.500 ms late/)).toHaveLength(1);
    cleanup();
    const loss = events([[0, 'go'], [10, 'loss', 'db', { fault: 1, detail: 'on:1' }], [20, 'loss', 'db', { fault: 1, detail: 'off:1' }]]);
    render(<TimelineSection events={loss} faults={{ window_ns: 5e9, planned: [{ ...planned(1, 'loss', 'db', 10, 10), amount: 235 }] }} services={[]} />);
    expect(screen.getAllByText(/23\.5% dropped/)).toHaveLength(1);
  });

  it('gives a fault of the whole machine, which names no service, a line of its own', () => {
    const { service: _, ...whole } = planned(1, 'clock', '', 10, 0);
    const plan = { window_ns: 5e9, planned: [{ ...whole, amount: -5000 }] };
    expect(isFaultPlan(plan)).toBe(true);
    const { container } = render(<TimelineSection events={events([[0, 'go'], [10, 'clock', undefined, { fault: 1, detail: 'on:1' }]])} faults={plan} services={['db']} />);
    expect(text()).toContain('1 of 1 planned fault was carried out. No event says that fault 1 ended.');
    expect([...container.querySelectorAll('.tl-name')].map((l) => l.textContent)).toEqual(['db', 'whole machine']);
    expect(container.querySelectorAll('.tl-slowed')).toHaveLength(1);
    expect(rowsOf('Planned faults')[1]).toEqual(['1', 'set the clock wrong', 'whole machine', '0.010 s', '0.000 s', '5.000 s back', 'Still on when the trial ended']);
    expect(text()).toContain('Clock set wrong');
    expect(isFaultPlan({ window_ns: 5e9, planned: [{ ...whole, amount: 'x' }] })).toBe(false);
  });

  it('draws a partition on the line of every service in its two groups, and names both groups', () => {
    const { service: _, ...split } = planned(1, 'partition', '', 10, 20);
    const plan = { window_ns: 5e9, planned: [{ ...split, groups: [['db', 'cache'], ['web']] as [string[], string[]] }] };
    expect(isFaultPlan(plan)).toBe(true);
    const list = events([[0, 'go'], [10, 'partition', undefined, { fault: 1, detail: 'on:1' }], [5000, 'healthy', 'other']]);
    const { container } = render(<TimelineSection events={list} faults={plan} services={['db', 'web', 'cache', 'other']} />);
    expect([...container.querySelectorAll('.tl-name')].map((l) => l.textContent)).toEqual(['db', 'web', 'cache', 'other']);
    expect([...container.querySelectorAll('.tl-label')].map((l) => l.textContent)).toEqual(['1: kept apart, group 1', '1: kept apart, group 2', '1: kept apart, group 1']);
    expect(container.querySelectorAll('.tl-slowed')).toHaveLength(3);
    expect(text()).toContain('1 of 1 planned fault was carried out. No event says that fault 1 ended.');
    expect(rowsOf('Planned faults')[1]).toEqual(['1', 'split the services into two groups', 'db, cache from web', '0.010 s', '0.020 s', '–', 'Still on when the trial ended']);
    expect(text()).toContain('Services split into two groups');
    for (const groups of [[['db']], [['db'], []], [['db'], [1]], 'db']) expect(isFaultPlan({ window_ns: 5e9, planned: [{ ...split, groups }] })).toBe(false);
  });

  it('gives a partition a line of its own where its groups are not known', () => {
    const list = events([[0, 'go'], [10, 'partition', undefined, { fault: 1, detail: 'on:1' }], [20, 'partition', undefined, { fault: 1, detail: 'off:1' }]]);
    const { container } = render(<TimelineSection events={list} services={['db']} />);
    expect([...container.querySelectorAll('.tl-name')].map((l) => l.textContent)).toEqual(['db', 'whole machine']);
    expect(text()).toContain('Services together again');
  });

  it('draws nothing when no service has an event, and keeps the table', () => {
    const { container } = render(<TimelineSection events={events([[0, 'go'], [5e9, 'over']])} faults={{ window_ns: 5e9, planned: [] }} services={[]} />);
    expect(container.querySelector('.tl')).toBeNull();
    expect(text()).not.toContain('A gap is a service');
    expect(rowsOf('Events of the trial')).toHaveLength(3);
    expect(screen.queryByRole('table', { name: 'Planned faults' })).toBeNull();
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

  it('lists the plan with the time in which faults can happen, and what became of each', () => {
    render(<TimelineSection events={SHOP_EVENTS} faults={SHOP_PLAN} services={[]} />);
    expect(text()).toContain('Faults can happen in the first 5.000 s of the test.');
    expect(rowsOf('Planned faults')[1]).toEqual(['1', 'cut a network link', 'queue on back', '1.200 s', '0.850 s', '–', 'Over at 2.050 s']);
  });

  it('says whose faults a trial had that went on from a point of another', () => {
    const shown = (...taken: { seed: string; at: string }[]): string => {
      cleanup();
      render(<TimelineSection events={SHOP_EVENTS} faults={{ ...SHOP_PLAN, seeds: { first: '102', taken } }} services={[]} />);
      return text();
    };
    const one = shown({ seed: '201', at: '1540000000' });
    expect(one).toContain('which started with seed 102. Seed 201 took over at 1.540 s: what had begun went on to its end, and every later fault is its own.');
    expect(one).not.toContain('The same seed always plans');
    expect(shown({ seed: '7', at: '-' }, { seed: '8', at: 'end' })).toContain(
      'Seed 7 took over before that time began, so all faults are its own from there. Seed 8 took over after the test had ended, so none of its faults came.',
    );
    const plan = { ...SHOP_PLAN, seeds: { first: '102', taken: [{ seed: '201', at: '-' }] } };
    expect(isFaultPlan(plan)).toBe(true);
    for (const seeds of [{ first: '102' }, { first: 102, taken: [] }, { first: '102', taken: [{ seed: '201', at: 'soon' }] }]) {
      expect(isFaultPlan({ ...SHOP_PLAN, seeds })).toBe(false);
    }
  });

  it('says that a trial had no faults when the test never asked for them', () => {
    const asked = { ...SHOP_PLAN, start: 'asked' };
    const never = events([[0, 'start', 'tests']]);
    render(<TimelineSection events={never} faults={asked} services={[]} />);
    expect(text()).toContain('This trial had no faults. They wait until the test asks for them, and it never did.');
    expect(text()).toContain('from the moment the test asks for them');
    expect(rowsOf('Planned faults')[1]?.at(-1)).toBe('Never came: the test did not ask for faults');
    // It asked, faults began with the test, or nobody knows.
    expect(neverAsked(asked, SHOP_EVENTS) || neverAsked(SHOP_PLAN, never) || neverAsked(asked, { ...never, lost: 1 }) || neverAsked(asked, undefined)).toBe(false);
    expect(isFaultPlan({ ...SHOP_PLAN, start: 7 })).toBe(false);
  });

  it('shows the times without faults, and the fault that such a time ended', () => {
    const at = (ms: number) => ms * 1e6;
    const list = events([
      [0, 'go'], [7, 'cut', 'web', { fault: 1, detail: 'on:1' }], [9, 'quiet'], [9.000001, 'heal', 'web', { fault: 1, detail: 'off:1' }],
      [2500, 'go'], [3000, 'quiet'],
    ]);
    render(<TimelineSection events={list} faults={{ window_ns: 5e9, planned: [planned(1, 'cut', 'web', at(7), at(1204))] }} services={[]} />);
    expect(text()).toContain('The test asked for a time without faults: 0.009 s to 2.500 s, 3.000 s to the end of the trial. Planned times do not count that time');
    expect(rowsOf('Planned faults')[1]?.at(-1)).toBe('Ended early at 0.009 s: the test asked for quiet');
  });

  it('says so when a trial had faults and its events were not kept, and still lists the plan', () => {
    render(<TimelineSection faults={SHOP_PLAN} services={[]} />);
    expect(text()).toContain('its events were not kept');
    expect(rowsOf('Planned faults')[1]?.at(-1)).toBe('Not known: no events were kept');
    expect(document.querySelector('.tl')).toBeNull();
  });

  it('shows the text of the program as text, an unknown kind too', () => {
    const bad = '<img src=x>\u202e';
    const plan = { window_ns: 5e9, planned: [planned(1, 'cut', bad, 1, 2)] };
    render(<TimelineSection events={events([[0, 'zap', bad, { detail: bad, network: bad }]])} faults={plan} services={[bad]} />);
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
