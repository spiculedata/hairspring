// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { FailuresPage } from '../pages/FailuresPage';
import { lookedAt, problem, problemRun } from './fixtures';
import type { LookedAt, Problem } from './problemsApi';
import { emptyText, missingTexts, runsText, withoutTrialsText } from './problemsWording';

const json = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status });
const page = (problems: readonly Problem[], over: { looked_at?: LookedAt; can_keep?: boolean; next_cursor?: string } = {}) => ({
  problems,
  can_keep: true,
  looked_at: lookedAt(),
  guest_note: 'untrusted',
  ...over,
});

/** Answers the list with `list`, and the runs of a problem with `runs`. */
function serve(list: unknown, runs: unknown = { runs: [problemRun()] }) {
  const fetchMock = vi.fn(async (url: string) => json(url.startsWith('/api/problems/') ? runs : list));
  vi.stubGlobal('fetch', fetchMock);
  return () => fetchMock.mock.calls.map((c) => String(c[0]));
}

const bodyText = () => document.body.textContent ?? '';

describe('the list of problems', () => {
  beforeEach(() => window.history.replaceState({}, '', '/failures'));
  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
    window.history.replaceState({}, '', '/');
  });

  it('is what the Failures page opens with, and says that a row is not proof of one bug', async () => {
    const asked = serve(page([problem()]));
    render(<FailuresPage />);
    await screen.findByText('order # was paid twice');
    expect(asked()[0]).toBe('/api/problems');
    expect(bodyText()).toContain('That is not proof of one bug');
    expect(document.querySelector('ul')).toBeNull();
    expect(bodyText()).toContain('A trial in which several things failed counts in the row of each, and so does its stored failure.');
    const row = screen.getByText('order # was paid twice').closest('tr') as HTMLElement;
    expect(row.textContent).toContain('shop');
    expect(row.textContent).toContain('Confirmed');
    expect(within(row).getByRole('link', { name: 'run_first' }).getAttribute('href')).toBe('/runs/run_first');
    expect(within(row).getByRole('link', { name: 'run_last' }).getAttribute('href')).toBe('/runs/run_last');
  });

  it('opens a row on its runs, which are asked for only then', async () => {
    const branch = { run_id: 'run_parent', trial: 5 };
    const older = problemRun({ run_id: 'run_older', trials: 0, first_seq: null, failures: [], branch });
    const asked = serve(page([problem()]), { runs: [problemRun(), older] });
    render(<FailuresPage />);
    const button = await screen.findByRole('button', { name: 'Its runs order # was paid twice' });
    expect(button.getAttribute('aria-expanded')).toBe('false');
    expect(asked().some((u) => u.startsWith('/api/problems/'))).toBe(false);
    fireEvent.click(button);
    const runs = await screen.findByRole('region', { name: 'Runs of shop with this problem' });
    await within(runs).findByText('run_older');
    expect(asked()).toContain(`/api/problems/${'a'.repeat(32)}?target=shop`);
    expect(button.getAttribute('aria-expanded')).toBe('true');
    expect(within(runs).getByRole('link', { name: 'Open the first trial' }).getAttribute('href')).toBe('/runs/run_last/trials/2');
    expect(within(runs).getByRole('link', { name: 'fail_1' }).getAttribute('href')).toBe('/failures/fail_1');
    expect(runs.textContent).toContain('No trial of it is stored.');
    expect(within(runs).getByRole('link', { name: 'trial 5 of run_parent' }).getAttribute('href')).toBe('/runs/run_parent/trials/5');
    fireEvent.click(button);
    expect(screen.queryByRole('region', { name: 'Runs of shop with this problem' })).toBeNull();
  });

  it('says what cannot be told apart and what has no stored failure', async () => {
    serve(page([problem({ told_apart: false, best_state: null, failures: 0, guest: { failed: 'exit code 1' } })]));
    render(<FailuresPage />);
    await screen.findByText('exit code 1');
    expect(bodyText()).toContain('An exit status says how a trial ended, not why, so different failures can be in this row.');
    expect(bodyText()).toContain('No stored failure');
  });

  it('filters by target, in the address too, and does not go to the stored failures', async () => {
    const asked = serve(page([]));
    render(<FailuresPage />);
    const box = await screen.findByLabelText('Target');
    fireEvent.change(box, { target: { value: 'shop' } });
    fireEvent.keyDown(box, { key: 'Enter' });
    await waitFor(() => expect(asked()).toContain('/api/problems?target=shop'));
    expect(window.location.search).toBe('?target=shop');
    await screen.findByText('No problem of a target with this name is listed.');
    expect(screen.getByRole('link', { name: 'Problems' }).getAttribute('aria-current')).toBe('page');
  });

  it('goes to the stored failures by a link, and a link with one of their filters opens them', async () => {
    const asked = serve({ failures: [], ...page([]) });
    render(<FailuresPage />);
    fireEvent.click(await screen.findByRole('link', { name: 'Stored failures' }));
    await waitFor(() => expect(asked()).toContain('/api/failures?limit=50'));
    expect(window.location.search).toBe('?view=records');
    expect(screen.getByRole('link', { name: 'Stored failures' }).getAttribute('aria-current')).toBe('page');
    fireEvent.click(screen.getByRole('link', { name: 'Problems' }));
    await screen.findByText(/^Each row is one thing that failed/);
    expect(window.location.search).toBe('');
  });

  it('says so when the database cannot keep what the list is made from, and not that nothing failed', async () => {
    serve(page([], { can_keep: false, looked_at: lookedAt({ runs: 0 }) }));
    render(<FailuresPage />);
    await screen.findByText(/^This database cannot keep what this list is made from/);
    expect(bodyText()).not.toContain('No failures reported yet.');
  });

  it('keeps a row that a newer problem pushes off the first page, and keeps it open', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const named = (name: string) => problem({ problem: name.repeat(32), guest: { failed: `thing ${name}` } });
      let first = page([named('a'), named('b')], { next_cursor: '2' });
      vi.stubGlobal(
        'fetch',
        vi.fn(async (url: string) => {
          if (url.startsWith('/api/problems/')) return json({ runs: [problemRun()] });
          return json(url.includes('cursor=') ? page([named('c')]) : first);
        }),
      );
      render(<FailuresPage />);
      fireEvent.click(await screen.findByRole('button', { name: /thing b/ }));
      await screen.findByText('Open the first trial');
      fireEvent.click(screen.getByRole('button', { name: /Show more problems/ }));
      await screen.findByText('thing c');
      first = page([named('d'), named('a')], { next_cursor: '2' });
      await vi.advanceTimersByTimeAsync(16_000);
      await screen.findByText('thing d');
      expect(screen.getAllByText(/^thing /).map((e) => e.textContent)).toEqual(['thing d', 'thing a', 'thing b', 'thing c']);
      expect(screen.getByRole('button', { name: /thing b/ }).getAttribute('aria-expanded')).toBe('true');
      expect(screen.getByText('Open the first trial')).toBeTruthy();
    } finally {
      vi.useRealTimers();
    }
  });

  it('leaves the filters of the stored failures behind when it is opened from there', async () => {
    window.history.replaceState({}, '', '/failures?status=confirmed');
    serve({ failures: [], ...page([]) });
    render(<FailuresPage />);
    fireEvent.click(await screen.findByRole('link', { name: 'Problems' }));
    await screen.findByText(/^Each row is one thing that failed/);
    expect(window.location.pathname + window.location.search).toBe('/failures');
  });

  it('offers a first run when no run failed', async () => {
    serve(page([], { looked_at: lookedAt({ runs: 0 }) }));
    render(<FailuresPage />);
    await screen.findByRole('link', { name: 'Start a run' });
    expect(bodyText()).toContain('No finished run has failed yet.');
  });

  it('shows an answer of another shape as one it cannot read', async () => {
    serve({ problems: [{ target: 1 }] });
    render(<FailuresPage />);
    await screen.findByRole('alert');
    expect(bodyText()).toContain("this page cannot read the server's answer about the list of problems");
  });
});

describe('the words of the list', () => {
  it('says how many of the runs are branches, and which stored no trial', () => {
    expect(runsText(problem())).toBe('3');
    expect(runsText(problem({ runs_from_branch: 1 }))).toBe('3, 1 of them a branch');
    expect(runsText(problem({ runs_from_branch: 2 }))).toBe('3, 2 of them branches');
    expect(runsText(problem({ runs: 1, runs_from_branch: 1 }))).toBe('1, a branch');
    expect(runsText(problem({ runs_from_branch: 3 }))).toBe('3, all branches');
    expect(withoutTrialsText(problem())).toBe('');
    expect(withoutTrialsText(problem({ runs_without_trials: 1 }))).toBe('1 run stored no trial of it');
    expect(withoutTrialsText(problem({ runs_without_trials: 3 }))).toBe('No trial of it is stored');
  });

  it('says what may be missing', () => {
    expect(missingTexts(lookedAt())).toEqual([]);
    const [left, part, more] = missingTexts(lookedAt({ runs: 9, not_looked_at: 2, in_part: 1, with_more: 1, goes_on: true }));
    expect(left).toBe('2 runs that did not pass have not been looked at yet, so rows and counts can still change. This page goes on with them.');
    expect(part).toBe('Not everything of 1 run was stored or could be read, so some of what failed there may be missing here.');
    expect(more).toBe('In 1 run more failed than is kept of one run. What failed in the fewest trials is missing here.');
    expect(missingTexts(lookedAt({ not_looked_at: 1 }))[0]).toContain('What was seen of them could not be saved in this database, so they may stay out of this list.');
  });

  it('does not say that nothing failed when runs are left to look at', () => {
    expect(emptyText(lookedAt({ runs: 2, not_looked_at: 2 }), undefined)).toBe('No problem is listed yet.');
    expect(emptyText(lookedAt({ runs: 1 }), undefined)).toBe('1 finished run that did not pass was looked at, and no failure of it is stored.');
  });
});
