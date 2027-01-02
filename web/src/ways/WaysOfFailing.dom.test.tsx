// @vitest-environment happy-dom
import axe from 'axe-core';
import { cleanup, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiError } from '../api';
import { isRunWays, waysApi } from './api';
import * as listApi from '../lists/listApi';
import { earlierApi } from './earlierApi';
import { runWays, way, wayLine } from './fixtures';
import { WaysOfFailing, WaysView } from './WaysOfFailing';
import { comparedWith, leftOut, seedsOf, waysTitle } from './waysWording';

const text = (): string => document.body.textContent ?? '';

describe('WaysOfFailing', () => {
  beforeEach(() => {
    vi.spyOn(earlierApi, 'earlier').mockRejectedValue(new ApiError(404, 'not found'));
    vi.spyOn(listApi, 'runsPage').mockResolvedValue({ items: [], nextCursor: undefined });
  });
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it('shows each way once with its count, seeds, first trial and the place of a line', async () => {
    vi.spyOn(waysApi, 'ways').mockResolvedValue(runWays());
    const { container } = render(<WaysOfFailing runId="run_1" live={false} />);
    expect(await screen.findByRole('heading', { level: 2, name: '1 way of failing in 23 failed trials' })).toBeTruthy();
    expect(text()).toContain('23 trials. Seeds 1003, 1041, 1077 and 20 more.');
    expect(text()).toContain('not proof of one bug');
    expect(screen.getByRole('link', { name: 'Open the first trial' }).getAttribute('href')).toBe('/runs/run_1/trials/3');
    expect(screen.getByRole('link', { name: 'See it in trial 3' }).getAttribute('href')).toBe('/runs/run_1/trials/3?stream=stderr&line=32');
    expect((await axe.run(container, { rules: { 'color-contrast': { enabled: false } } })).violations).toEqual([]);
  });

  it('leaves the section out when no trial is in a group, and for a server without this answer', async () => {
    const { container } = render(<WaysView runId="run_1" ways={runWays({ groups: [] })} />);
    expect(container.innerHTML).toBe('');
    vi.spyOn(waysApi, 'ways').mockRejectedValue(new ApiError(404, 'not found'));
    const other = render(<WaysOfFailing runId="run_1" live={false} />);
    await waitFor(() => expect(other.container.innerHTML).toBe(''));
  });

  it('says that it could not load them, and never that there are none', async () => {
    vi.spyOn(waysApi, 'ways').mockRejectedValue(new ApiError(500, 'the store is locked'));
    render(<WaysOfFailing runId="run_1" live={false} />);
    await waitFor(() => expect(text()).toContain('the store is locked'));
  });

  it('shows the text of the program as text, and names the service of a line', () => {
    const bad = '<img src=x onerror=alert(1)>\u202e';
    const ways = runWays({ groups: [way({ guest: { failed: [bad], example: bad, new_lines: [wayLine({ service: 'db', service_number: 2, text: `db: ${bad}` })] } })] });
    render(<WaysView runId="run_1" ways={ways} />);
    expect(document.querySelector('img')).toBeNull();
    expect(text()).not.toContain('\u202e');
    expect(text()).toContain('db: <img');
    expect(text()).not.toContain('db: db:');
    expect(screen.getByRole('link', { name: 'See it in trial 3' }).getAttribute('href')).toContain('service=2');
  });

  it('says what a # stands for, only where there is one', () => {
    const named = (title: string) => runWays({ groups: [way({ guest: { failed: [title], example: 'took 64 ms' } })] });
    const { rerender } = render(<WaysView runId="run_1" ways={named('took # ms')} />);
    expect(text()).toContain('# stands for a number');
    rerender(<WaysView runId="run_1" ways={named('took long')} />);
    expect(text()).not.toContain('# stands for');
  });

  it('says once for the page why no line can be called new, with no empty list under a group', () => {
    const none = way({ guest: { new_lines: [] } });
    render(<WaysView runId="run_1" ways={runWays({ can_compare: false, passing: { trials: 9, outputs_read: 0, outputs_incomplete: 0 }, groups: [none, { ...none, first_seq: 9 }] })} />);
    expect(text().match(/No output of a passing trial could be read/g)).toHaveLength(1);
    expect(text()).not.toContain('Lines that no passing trial printed');
  });

  it('shows the command that the server gives, and why there is none', () => {
    const asked = 'hairspring test shop --seed 1003 --without-faults';
    render(<WaysView runId="run_1" ways={runWays({ groups: [way({ run_again: asked })] })} />);
    expect([...document.querySelectorAll('pre')].map((p) => p.textContent)).toEqual([asked]);
    cleanup();
    const why = 'No command is given for a seed: this run went on from a point of another trial.';
    render(<WaysView runId="run_1" ways={runWays({ groups: [way({ run_again: null })], no_command: why })} />);
    expect(text()).toContain(why);
    expect(document.querySelector('pre')).toBeNull();
    expect(text()).not.toContain('--sweep');
  });
});

describe('the words', () => {
  it('counts one and many', () => {
    expect(waysTitle(runWays({ groups: [way({ trials: 1, seeds: ['7'] })] }))).toBe('1 way of failing in 1 failed trial');
    expect(seedsOf(way({ trials: 1, seeds: ['7'] }))).toBe('1 trial. Seed 7.');
  });

  it('says what is left out, also for a limit it does not know', () => {
    expect(leftOut(runWays({ no_answer: 4, limits: ['trials', 'newer'], ways: 80 }))).toEqual([
      '4 trials had no clear result and are not listed.',
      'Not every trial was looked at.',
      'Something was not looked at.',
      'The 1 with the most trials are listed, of 80.',
    ]);
  });

  it('names why passing output cannot be compared with', () => {
    expect(comparedWith(runWays({ can_compare: false, passing: { trials: 9, outputs_read: 5, outputs_incomplete: 1 } }))).toMatch(/lost part of its output/);
  });
});

describe('isRunWays', () => {
  it('takes the answer and refuses one with a part missing', () => {
    expect(isRunWays(runWays())).toBe(true);
    for (const key of Object.keys(runWays())) expect(isRunWays({ ...runWays(), [key]: undefined })).toBe(false);
    expect(isRunWays(runWays({ groups: [way({ guest: { failed: [] } })] }))).toBe(false);
  });
});
