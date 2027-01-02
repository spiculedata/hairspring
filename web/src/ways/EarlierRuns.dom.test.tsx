// @vitest-environment happy-dom
import axe from 'axe-core';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiError } from '../api';
import * as listApi from '../lists/listApi';
import type { Run } from '../types';
import { waysApi } from './api';
import { earlierApi, isEarlierWays } from './earlierApi';
import { earlierRuns } from './EarlierRuns';
import { alikeText, basisText, firstText, notSeenTitle, nothingMissing, ranHereText, ranText, seenText, unknownHereText } from './earlierWording';
import { comparedRun, earlierWays, notSeen, runWays, wayMark } from './fixtures';
import { WaysOfFailing } from './WaysOfFailing';

const text = (): string => document.body.textContent ?? '';
const run = (id: string, state = 'failed'): Run => ({ id, state, target: 'shop', created_at: 1, trials: 4 }) as unknown as Run;
const show = () => render(<WaysOfFailing runId="run_1" live={false} />);

describe('a run beside the earlier ones', () => {
  beforeEach(() => {
    vi.spyOn(waysApi, 'ways').mockResolvedValue(runWays());
    vi.spyOn(earlierApi, 'earlier').mockResolvedValue(earlierWays());
    vi.spyOn(listApi, 'runsPage').mockResolvedValue({ items: [run('run_2'), run('run_1'), run('run_0'), run('run_b', 'running'), run('run_a')], nextCursor: undefined });
  });
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it('marks a new way, lists what was not seen with both seed counts, and never calls it fixed', async () => {
    const { container } = show();
    expect(await screen.findByText('New')).toBeTruthy();
    expect(text()).toContain('In none of the 4 earlier runs.');
    expect(text()).toContain('1 way of failing of that run was not seen in this run');
    expect(text()).toContain('stock went below zero');
    expect(text()).toContain('2 of the 3 seeds listed ran in this run too and gave a clear result, and all of those passed.');
    expect(text()).toContain('Not seen does not mean fixed.');
    expect(text().match(/400 seeds/g)).toHaveLength(2);
    expect(text()).toContain('Not the same in both runs: the settings (budget, faults).');
    expect(text()).toContain('Not known to be the same: the program.');
    expect(screen.getByRole('link', { name: 'Open its first trial' }).getAttribute('href')).toBe('/runs/run_0/trials/12');
    expect(text()).not.toMatch(/reproduced|was fixed|is fixed/i);
    expect((await axe.run(container, { rules: { 'color-contrast': { enabled: false } } })).violations).toEqual([]);
  });

  it('names the first run a way was seen in, and what was not in the run compared with', async () => {
    const first_seen = { run_id: 'run_a', created_at: 1, whole_way: true };
    vi.mocked(earlierApi.earlier).mockResolvedValue(earlierWays({ ways: [wayMark({ seen: 'before', first_seen, in_compared: 'no' })], not_seen: [] }));
    show();
    expect(await screen.findByText('Seen before')).toBeTruthy();
    expect(screen.getByRole('link', { name: 'run_a' }).getAttribute('href')).toBe('/runs/run_a');
    expect(text()).toContain('The run compared with did not have it.');
    expect(text()).toContain('Each way that run failed was seen in this run too.');
  });

  it('shows what was not seen for a run without a failure', async () => {
    vi.mocked(waysApi.ways).mockResolvedValue(runWays({ groups: [] }));
    vi.mocked(earlierApi.earlier).mockResolvedValue(earlierWays({ ways: [], run: comparedRun({ run_id: 'run_1', state: 'passed', ways: 0 }) }));
    show();
    expect(await screen.findByText('stock went below zero')).toBeTruthy();
  });

  it('says so when there is no earlier run, and gives no mark', async () => {
    vi.mocked(earlierApi.earlier).mockResolvedValue(
      earlierWays({ compared: null, alike: [], not_seen: [], earlier: { runs: 0, not_looked_at: 0, in_part: 0, complete: 0, goes_on: false }, ways: [wayMark({ seen: null, in_compared: null })] }),
    );
    show();
    await waitFor(() => expect(text()).toContain('No earlier finished run of this target is stored.'));
    expect(screen.queryByText('New')).toBeNull();
  });

  it('compares with another run that is chosen, which is finished and earlier', async () => {
    show();
    const select = (await screen.findByLabelText('Compare with')) as HTMLSelectElement;
    await screen.findByText('New');
    expect([...select.options].map((o) => o.value)).toEqual(['', 'run_0', 'run_a']);
    vi.mocked(earlierApi.earlier).mockResolvedValue(earlierWays({ chosen: true, compared: comparedRun({ run_id: 'run_a' }), not_seen: [] }));
    select.focus();
    fireEvent.change(select, { target: { value: 'run_a' } });
    await waitFor(() => expect(earlierApi.earlier).toHaveBeenLastCalledWith('run_1', 'run_a'));
    expect(screen.getByText('New'), 'the marks stay meanwhile').toBeTruthy();
    await waitFor(() => expect(screen.getByRole('link', { name: 'run_a' })).toBeTruthy());
    expect(screen.getByRole('status').textContent).toBe('Compared with run run_a. Nothing of that run is missing here.');
    expect(document.activeElement).toBe(select);
  });

  it('keeps the ways when the earlier runs could not be loaded, and leaves them out for a server without them', async () => {
    vi.mocked(earlierApi.earlier).mockRejectedValue(new ApiError(500, 'the store is locked'));
    show();
    await waitFor(() => expect(text()).toContain('the store is locked'));
    expect(text()).toContain('1 way of failing');
    cleanup();
    vi.mocked(earlierApi.earlier).mockRejectedValue(new ApiError(404, 'not found'));
    show();
    await screen.findByText(/1 way of failing/);
    await waitFor(() => expect(text()).not.toContain('Beside an earlier run'));
  });

  it('shows the text of the program as text', async () => {
    const bad = '<img src=x onerror=alert(1)>\u202e';
    vi.mocked(earlierApi.earlier).mockResolvedValue(
      earlierWays({ ways: [wayMark({ seen: 'part', guest: { not_before: [bad] } })], not_seen: [notSeen({ here: 'part', guest: { failed: [bad], not_here: [bad] } })] }),
    );
    show();
    expect(await screen.findByText('Seen before in part')).toBeTruthy();
    expect(document.querySelector('img')).toBeNull();
    expect(text()).not.toContain('\u202e');
  });
});

describe('a choice that fails, and marks that are not certain', () => {
  beforeEach(() => {
    vi.spyOn(waysApi, 'ways').mockResolvedValue(runWays());
    vi.spyOn(listApi, 'runsPage').mockResolvedValue({ items: [run('run_1'), run('run_0'), run('run_a')], nextCursor: undefined });
  });
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });
  const choose = async (id: string) => fireEvent.change(await screen.findByLabelText('Compare with'), { target: { value: id } });

  it('asks once for a run that was removed, and says to choose another', async () => {
    const asked = vi.spyOn(earlierApi, 'earlier').mockResolvedValue(earlierWays());
    show();
    await screen.findByText('New');
    asked.mockRejectedValue(new ApiError(400, '`with` must name a finished run'));
    await choose('run_a');
    await waitFor(() => expect(screen.getByRole('status').textContent).toMatch(/^That run cannot be compared with/));
    expect(screen.getAllByText(/^That run cannot be compared with/)).toHaveLength(2);
    expect(text()).not.toContain('tries again');
    expect(screen.getByText('New')).toBeTruthy();
    expect(asked).toHaveBeenCalledTimes(2);
  });

  it('asks only for the run that a quick choice ends at, and drops the error of the one before', async () => {
    const asked = vi.spyOn(earlierApi, 'earlier').mockRejectedValue(new ApiError(500, 'the store is locked'));
    show();
    await waitFor(() => expect(text()).toContain('the store is locked'));
    asked.mockResolvedValue(earlierWays({ chosen: true, compared: comparedRun({ run_id: 'run_a' }) }));
    await choose('run_0');
    await choose('run_a');
    expect(text()).not.toContain('the store is locked');
    await screen.findByRole('link', { name: 'run_a' });
    expect(asked.mock.calls.map((c) => c[1])).not.toContain('run_0');
  });

  it('does not ask on when the server says that the rest will not come', async () => {
    const earlier = { runs: 9, not_looked_at: 5, in_part: 1, complete: 3, goes_on: false };
    const asked = vi.spyOn(earlierApi, 'earlier').mockResolvedValue(earlierWays({ earlier, ways: [wayMark({ seen: 'not_before', complete: 3 })] }));
    show();
    expect(await screen.findByText('Not seen before')).toBeTruthy();
    expect(text()).toContain('In none of 3 complete earlier runs; 1 more is incomplete, 5 more have not been looked at.');
    expect(text()).toContain('This page has stopped looking at the remaining earlier runs');
    expect(text()).not.toContain('This page goes on');
    await new Promise((r) => setTimeout(r, 3_300));
    expect(asked).toHaveBeenCalledTimes(1);
  });

  it('claims the first run only of what it had', () => {
    const first_seen = { run_id: 'run_a', created_at: 1, whole_way: false };
    const e = earlierWays();
    expect(firstText(wayMark({ seen: 'part', first_seen }), e).join('')).toBe('Part of it was first seen in run.');
    expect(firstText(wayMark({ seen: 'before', first_seen }), e)[0]).toBe('Each part of it was seen before, the earliest in run');
    const left = earlierWays({ earlier: { runs: 9, not_looked_at: 5, in_part: 0, complete: 4, goes_on: true } });
    expect(firstText(wayMark({ seen: 'before', first_seen: { ...first_seen, whole_way: true } }), left).join('')).toBe('First seen in run, as far as is known: older runs have not all been looked at.');
  });

  it('does not say that nothing is missing of a run that was not compared whole', () => {
    for (const compared of [comparedRun({ whole: false }), comparedRun({ ways: 60, ways_compared: 50 })]) {
      expect(notSeenTitle(earlierWays({ compared, not_seen: [] }))).toBe('Nothing that was compared is missing here');
      expect(nothingMissing(compared)).toBe('Each way that was compared was seen in this run too.');
    }
  });

  it('gives a reason for each thing that is not known', () => {
    const e = earlierWays({ earlier: { runs: 3, not_looked_at: 0, in_part: 1, complete: 0, goes_on: false } });
    const why = (w: string) => seenText(wayMark({ seen: 'not_known', why: w }), e);
    const all = ['cannot_tell', 'reports_missing', 'runs_left', 'in_part', 'no_answer', 'too_many', 'another'].map(why);
    expect(new Set(all).size).toBe(all.length);
    expect(why('in_part')).toBe('No earlier run is complete.');
    const twelve = earlierWays({ earlier: { runs: 14, not_looked_at: 0, in_part: 1, complete: 12, goes_on: false } });
    expect(basisText(wayMark({ complete: 11 }), twelve)).toContain('In none of 11 complete earlier runs; 1 more is incomplete, 1 more lost a report of its properties,');
    expect(basisText(wayMark({ complete: 12 }), twelve)).toBe('In none of 12 complete earlier runs; 1 more is incomplete, 1 more gave no clear result.');
    const here = ['cannot_tell', 'reports_missing', 'going_on', 'in_part', 'no_answer', 'too_many'].map((w) => unknownHereText(notSeen({ here: 'not_known', why: w })));
    expect(new Set(here).size).toBe(here.length);
  });
});

describe('the earlier runs to choose from', () => {
  afterEach(() => vi.restoreAllMocks());
  it('reads on until the run is found, and has none when it is not', async () => {
    const page = vi.spyOn(listApi, 'runsPage').mockResolvedValueOnce({ items: [run('run_9')], nextCursor: 'c' }).mockResolvedValueOnce({ items: [run('run_1'), run('run_0')], nextCursor: undefined });
    expect((await earlierRuns('run_1', 'shop')).map((r) => r.id)).toEqual(['run_0']);
    page.mockResolvedValue({ items: [run('run_9')], nextCursor: 'c' });
    expect(await earlierRuns('run_1', 'shop')).toEqual([]);
    expect(page).toHaveBeenCalledTimes(7);
  });
});

describe('the words about earlier runs', () => {
  it('tells none, some, all and not known apart', () => {
    expect(ranHereText(notSeen({ seeds_ran_here: null }))).toMatch(/not known/);
    expect(ranHereText(notSeen({ seeds_ran_here: 0 }))).toMatch(/^None of these seeds ran/);
    expect(ranHereText(notSeen({ seeds_ran_here: 3 }))).toBe('All 3 of the seeds listed ran in this run too, and all of those passed.');
    expect(ranHereText(notSeen({ seeds_ran_here: 3, seeds_failed_here: 2 }))).toContain('; 2 of them failed in another way.');
    expect(ranHereText(notSeen({ seeds_ran_here: 3, seeds_failed_here: 3 }))).toContain(', and all of those failed in another way.');
    expect(ranHereText(notSeen({ seeds_ran_here: 3, seeds_failed_here: null }))).toContain('whatever came of it');
    expect(ranHereText(notSeen({ seeds_ran_here: 0 }), false)).toContain('so far');
    expect(ranHereText(notSeen({ seeds: ['1'], trials: 1, seeds_ran_here: 1 }))).toBe('This seed ran in this run too and passed.');
    expect(ranText(comparedRun({ trials: 9, trials_stored: 0, ways: 0 }))).toBe('9 seeds, none of them stored, 0 ways of failing');
    expect(nothingMissing(comparedRun({ ways: 0 }))).toBe('That run had no way of failing.');
    expect(alikeText(earlierWays({ alike: [] }))).toEqual([]);
  });

  it('says that a seed failed in another way only when this way was not seen here at all', () => {
    for (const here of ['part', 'not_known'] as const) {
      const words = (failed: number, over = {}) => ranHereText(notSeen({ here, seeds_ran_here: 3, seeds_failed_here: failed, ...over }));
      expect(words(3)).toBe('All 3 of the seeds listed ran in this run too, and all of those failed here.');
      expect(words(2)).toContain('; 2 of them failed here.');
      expect(words(1, { seeds: ['1'], seeds_ran_here: 1 })).toBe('This seed ran in this run too and failed here.');
    }
  });

  it('says what the unseen part rests on, and when an older run may have had a property', () => {
    const e = earlierWays();
    const first_seen = { run_id: 'run_a', created_at: 1, whole_way: true };
const named = { guest: { not_before: ['a'] } };
    const some = 'Some of what failed together was seen before.';
    expect(seenText(wayMark({ seen: 'part', complete: 3, ...named }), e)).toBe(`${some} What is named as not seen before was in none of 3 complete earlier runs; 1 more lost a report of its properties.`);
    expect(seenText(wayMark({ seen: 'part', complete: 3, guest: { not_before: [] } }), e)).toBe(some);
    expect(firstText(wayMark({ seen: 'before', complete: 3, first_seen }), e)[1]).toContain('some earlier runs lost a report of their properties');
    expect(nothingMissing(comparedRun({ ways: 0, no_answer: 2 }))).toBe('That run has no stored way of failing.');
  });

  it('takes the answer and refuses one with a part missing', () => {
    const e = earlierWays();
    expect(isEarlierWays(e)).toBe(true);
    for (const key of Object.keys(e)) expect(isEarlierWays({ ...e, [key]: undefined }), key).toBe(false);
    expect(isEarlierWays(earlierWays({ ways: [{ ...wayMark(), seen: 'fixed' as never }] }))).toBe(false);
  });
});
