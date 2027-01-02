import { describe, expect, it } from 'vitest';
import { hit, hitsPage, read, runFacts, seedsPage, trial } from './fixtures';
import { addSeeds, readEverything, trialsWith } from './model';
import { answerSentence, gapSentences, NOT_FINISHED, whyText } from './outputWording';
import { EMPTY_QUERY, outputApiUrl, outputSearchPath, queryFromSearch } from './query';
import { isHitsPage, isSeedsPage } from './types';

const nothing = (over: Parameters<typeof seedsPage>[0] = {}) =>
  addSeeds(undefined, seedsPage({ trials: [trial(), trial({ seq: 1 })], read: read({ trials: 2, searched: 2, not_kept: 0 }), run: runFacts({ trials_run: 2, trials_stored: 2 }), unread: null, ...over }));
const ALL = EMPTY_QUERY;

describe('the search in the address', () => {
  it('reads back as it was written, with text that has its own meaning in an address', () => {
    const q = { text: 'a&b=c #%+<x>', ignoreCase: true, verdict: 'violation', stream: 'stderr' as const };
    const path = outputSearchPath('run_1', q);
    expect(path.startsWith('/runs/run_1?tab=output&')).toBe(true);
    expect(queryFromSearch(path.slice(path.indexOf('?')))).toEqual(q);
  });

  it('leaves out a filter it does not know', () => {
    expect(queryFromSearch('?q=a&verdict=zzz&stream=..%2Fx&case=1')).toEqual({ text: 'a', ignoreCase: false, verdict: undefined, stream: undefined });
  });

  it('is sent with every piece encoded', () => {
    expect(outputApiUrl('a/b', 'seeds', { text: 'x&limit=9', ignoreCase: true }, { limit: 5, cursor: '3-0-1' })).toBe(
      '/api/runs/a%2Fb/output/seeds?q=x%26limit%3D9&limit=5&ignore_case=true&cursor=3-0-1',
    );
  });
});

describe('adding pages up', () => {
  it('keeps every trial and adds what each page read', () => {
    const first = addSeeds(undefined, seedsPage({ next_cursor: '2' }));
    const both = addSeeds(first, seedsPage({ trials: [trial({ seq: 3, group: 'failed' })], read: read({ trials: 1, searched: 1, not_kept: 0 }) }));
    expect(first.cursor).toBe('2');
    expect(both.cursor).toBeUndefined();
    expect(both.read).toEqual(read({ trials: 4, searched: 3 }));
    expect(both.trials).toHaveLength(4);
    expect(trialsWith(both, 'failed', 'absent').map((t) => t.seq)).toEqual([3]);
    const last = seedsPage({ unread: null });
    expect(addSeeds(addSeeds(undefined, seedsPage({ next_cursor: '2', unread: 'output_not_read' })), last).unread).toBe('output_not_read');
    expect(addSeeds(addSeeds(undefined, seedsPage({ next_cursor: '2', unread: null })), last).unread).toBeNull();
  });
});

describe('what an answer says', () => {
  it('says no trial has the text only when all of a finished run was read', () => {
    expect(readEverything(nothing())).toBe(true);
    expect(answerSentence(nothing(), ALL)).toBe('No trial has the text. All output of 2 trials was read.');
    const unread = [
      nothing({ read: read({ trials: 2, searched: 1, not_kept: 1 }), unread: 'output_not_read' }),
      nothing({ run: runFacts({ state: 'error', trials_run: 0, incomplete: 'ended_in_error' }), unread: 'ended_in_error' }),
      nothing({ unread: 'something_new' }),
      nothing({ next_cursor: '1' }),
    ];
    for (const s of unread) {
      expect(readEverything(s)).toBe(false);
      expect(answerSentence(s, ALL)).not.toMatch(/No trial has/);
      expect(answerSentence(s, ALL)).toMatch(/not everything could be read|stopped/);
    }
    expect(answerSentence(nothing({ trials: [], read: read({ trials: 0, searched: 0, not_kept: 0 }) }), ALL)).toMatch(/nothing was searched/);
  });

  it('says that nothing was searched when no trial kept output', () => {
    const s = nothing({ read: read({ trials: 2, searched: 0, not_kept: 2 }) });
    expect(answerSentence(s, ALL)).toBe('None of the output of 2 trials could be read, so nothing was searched.');
  });

  it('names each thing that was not read', () => {
    const all = nothing({
      read: read({ trials: 9, searched: 1, searched_in_part: 2, not_kept: 1, over_allowance: 3, unreadable: 2 }),
      run: runFacts({ finished: false, incomplete: 'not_finished' }),
    });
    const said = gapSentences(all);
    expect(said).toHaveLength(5);
    expect(said[0]).toBe('1 trial: kept no output.');
    expect(said[4]).toBe(NOT_FINISHED);
    expect(gapSentences(nothing())).toEqual([]);
    const why = (incomplete: string) => gapSentences(nothing({ run: runFacts({ trials_run: 12, trials_stored: 9, incomplete }) })).join();
    expect(why('not_stored')).toBe('3 trials: ran but not stored.');
    expect(why('ended_in_error')).toMatch(/ended in an error/);
    expect(why('cancelled')).toMatch(/was cancelled/);
    expect(why('something_new')).toMatch(/some may be missing/);
  });

  it('names the filters, so that the answer does not speak for every trial', () => {
    expect(answerSentence(nothing(), { ...ALL, verdict: 'violation', stream: 'stderr' })).toBe('No failed trial has the text in stderr. 2 failed trials were searched, and nothing else.');
    expect(answerSentence(nothing(), { ...ALL, verdict: 'pass' })).toBe('None of the trials that did not fail has the text. 2 trials that did not fail were searched, and nothing else.');
    expect(answerSentence(nothing({ trials: [trial({ text: 'present' }), trial()] }), { ...ALL, stream: 'stdout' })).toBe('1 of 2 trials have the text in stdout.');
  });

  it('does not pass over a reason it does not know', () => {
    expect(whyText('lost')).toBe('part of the output was lost before it was recorded');
    expect(whyText('something_new')).toBe('not all of its output was read');
  });
});

describe('the shape of an answer', () => {
  it('is checked before it is used', () => {
    expect(isHitsPage(hitsPage())).toBe(true);
    expect(isSeedsPage(seedsPage())).toBe(true);
    expect(isHitsPage(seedsPage())).toBe(false);
    expect(isHitsPage(hitsPage({ hits: [hit({ service: 1 }, { service: 'db' })] }))).toBe(true);
    expect(isHitsPage({ ...hitsPage(), hits: [{ ...hit(), service: 'db' }] })).toBe(false);
    expect(isHitsPage({ ...hitsPage(), hits: [{ seq: 1 }] })).toBe(false);
    expect(isSeedsPage({ ...seedsPage(), trials: [{ ...trial(), text: 'maybe' }] })).toBe(false);
    expect(isSeedsPage({ ...seedsPage(), read: {} })).toBe(false);
    for (const v of [null, [], 'x', {}]) expect(isSeedsPage(v)).toBe(false);
  });
});
