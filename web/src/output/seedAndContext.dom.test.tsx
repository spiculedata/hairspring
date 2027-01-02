// @vitest-environment happy-dom
import axe from 'axe-core';
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { hitsPage, read, runFacts, seedsPage, trial } from './fixtures';
import { OutputSearchPanel } from './OutputSearchPanel';
import { answerSentence } from './outputWording';
import { outputApiUrl, outputSearchPath, queryFromSearch } from './query';
import { addSeeds } from './model';

const LARGE = '18446744073709551615';

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  window.history.replaceState({}, '', '/');
});

function mount(search: string, seeds = seedsPage()) {
  const calls: string[] = [];
  vi.stubGlobal('fetch', vi.fn(async (url: string) => {
    calls.push(String(url));
    return new Response(JSON.stringify(String(url).includes('/output/seeds') ? seeds : hitsPage()));
  }));
  window.history.replaceState({}, '', `/runs/run_1${search}`);
  return { calls, ...render(<OutputSearchPanel runId="run_1" />) };
}
const type = (label: string, value: string) => fireEvent.change(screen.getByLabelText(label), { target: { value } });

describe('one seed and the lines around a match', () => {
  it('are kept in the address and sent to the server; the lines only where lines are asked for', () => {
    const q = queryFromSearch(`?tab=output&q=lost&seed=${LARGE}&around=4`);
    expect(q).toMatchObject({ seed: LARGE, around: 4 });
    expect(outputSearchPath('run_1', q)).toBe(`/runs/run_1?tab=output&q=lost&seed=${LARGE}&around=4`);
    expect(outputApiUrl('run_1', 'search', q, { limit: 5 })).toBe(`/api/runs/run_1/output/search?q=lost&limit=5&seed=${LARGE}&context=4`);
    expect(outputApiUrl('run_1', 'seeds', q, { limit: 5 })).toBe(`/api/runs/run_1/output/seeds?q=lost&limit=5&seed=${LARGE}`);
  });

  it('leaves out a value the server would refuse', () => {
    for (const bad of ['seed=-1', 'seed=18446744073709551616', 'seed=1x', 'around=6', 'around=x', 'around=']) {
      const q = queryFromSearch(`?q=lost&${bad}`);
      expect([q.seed, q.around], bad).toEqual([undefined, undefined]);
    }
    expect(queryFromSearch('?q=lost&around=0').around).toBe(0);
  });

  it('searches one seed from the form', async () => {
    const { calls, container } = mount('?tab=output');
    type('Text in a line', 'lost');
    type('Seed (optional)', ' 11 ');
    type('Lines around', '0');
    screen.getByLabelText('Seed (optional)').focus();
    fireEvent.submit(screen.getByRole('search'));
    expect(window.location.search).toBe('?tab=output&q=lost&seed=11&around=0');
    expect(document.activeElement).toBe(screen.getByLabelText('Seed (optional)'));
    await screen.findByText('1 matching line');
    expect(calls.every((c) => c.includes('seed=11'))).toBe(true);
    expect(calls.filter((c) => c.includes('context=0'))).toHaveLength(1);
    const { violations } = await axe.run(container, { rules: { 'color-contrast': { enabled: false }, region: { enabled: false } } });
    expect(violations.map((v) => v.id)).toEqual([]);
  });

  it('says what is wrong with a seed at its field, keeps it, and searches nothing', () => {
    const { calls } = mount('?tab=output');
    type('Text in a line', 'lost');
    type('Seed (optional)', 'eleven');
    fireEvent.submit(screen.getByRole('search'));
    const field = screen.getByLabelText<HTMLInputElement>('Seed (optional)');
    expect(screen.getByRole('alert').textContent).toBe('A seed is a whole number from 0 to 18446744073709551615');
    expect(field.getAttribute('aria-describedby')).toBe(screen.getByRole('alert').id);
    expect(document.activeElement).toBe(field);
    expect(field.value).toBe('eleven');
    expect(calls).toEqual([]);
    expect(window.location.search).toBe('?tab=output');
  });
});

describe('the answer for one seed', () => {
  const q = { text: 'lost', ignoreCase: false, seed: '12' };
  const answer = (r: Partial<Parameters<typeof read>[0]>, trials = [trial({ seed: '12' })], run = runFacts()) =>
    answerSentence(addSeeds(undefined, seedsPage({ run, read: read({ trials: 0, searched: 0, searched_in_part: 0, not_kept: 0, ...r }), trials, unread: null })), q);

  it('tells a seed that did not run from one without output and one without the text', () => {
    expect(answer({}, [])).toBe('The stored trials have none with seed 12, so nothing was searched.');
    expect(answer({ trials: 1, not_kept: 1 }, [trial({ seed: '12', text: 'unknown', why: 'not_kept' })])).toBe('No output was kept for seed 12, so nothing was searched.');
    expect(answer({ trials: 1, unreadable: 1 }, [trial({ seed: '12', text: 'unknown', why: 'unreadable' })])).toBe('None of the output of seed 12 could be read, so nothing was searched.');
    expect(answer({ trials: 1, searched: 1 })).toBe('The output of seed 12 does not have the text. Nothing else was searched.');
    expect(answer({ trials: 1, searched: 1 }, [trial({ seed: '12', text: 'present' })])).toBe('The output of seed 12 has the text.');
    expect(answer({ trials: 1, searched_in_part: 1 }, [trial({ seed: '12', text: 'unknown', why: 'cut' })])).toBe('No line of seed 12 that was read has the text, but not all of its output could be read.');
  });

  it('names the other filters, so that it is not read as an answer for all of the seed', () => {
    const s = addSeeds(undefined, seedsPage({ read: read({ trials: 1, searched: 1, not_kept: 0 }), trials: [trial({ seed: '12' })], unread: null }));
    expect(answerSentence(s, { ...q, stream: 'stderr' })).toBe('The output of seed 12 does not have the text in stderr. Nothing else was searched.');
    const none = addSeeds(undefined, seedsPage({ read: read({ trials: 0, searched: 0, not_kept: 0 }), trials: [], unread: null }));
    expect(answerSentence(none, { ...q, verdict: 'violation' })).toBe('The stored trials have none with seed 12 and the verdict failed, so nothing was searched.');
  });
});
