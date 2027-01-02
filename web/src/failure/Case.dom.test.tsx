// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { api } from '../api';
import { resetMeForTests } from '../meStore';
import { FailurePage } from '../pages/FailurePage';
import { SHOP_EVENTS, SHOP_PLAN } from '../timeline/fixtures';
import { detail, trialRow } from '../trial/fixtures';
import { TrialPage } from '../trial/TrialPage';
import type { TrialDetailResponse } from '../trial/types';
import type { FailureDetail, Target } from '../types';

const RUN = 'run_0123456789abcdef', FAIL = 'fail_0123456789abcdef';
const WITHOUT = 'Run again without the faults';
const json = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status });
const shop = (over: Partial<TrialDetailResponse> = {}): TrialDetailResponse => {
  const d = detail();
  return { ...d, run_id: RUN, failure_id: FAIL, trial: trialRow({ seq: 16, seed: '1041' }), guest: { ...d.guest, events: SHOP_EVENTS, faults: SHOP_PLAN }, ...over };
};
const stored = (over: Partial<FailureDetail> = {}): FailureDetail => ({
  record: { id: FAIL, run_id: RUN, target: 'shop', message: 'service web ended', original_len: 0, shrunk_len: 0, bundle_hash: 'cd'.repeat(32), created_at: 1 },
  seed: '1041', steps: [], bundle: 'hairspring-bundle v2\nseed=1041\nbackend=dhyve\n', ...over,
});
const target = (over: Partial<Target> = {}): Target => ({ name: 'shop', kind: 'compose', description: '', faults: ['cut'], ...over });
const me = (run: boolean) => ({ role: run ? 'run' : 'read', open_mode: false, can: { read: true, run, admin: false }, roles: ['read', 'run', 'admin'] }) as Awaited<ReturnType<typeof api.me>>;

interface Served { trial?: TrialDetailResponse; failure?: FailureDetail; checks?: unknown; rows?: unknown[] }
function serve({ trial = shop(), failure = stored(), checks = {}, rows = [trial.trial] }: Served = {}) {
  const asked: string[] = [];
  vi.stubGlobal('fetch', vi.fn(async (input: string) => {
    const url = String(input);
    asked.push(url);
    if (url.endsWith('/checks')) return json({ failure_id: FAIL, finding: 'candidate', confirmation_id: null, environment_pinned: false, checks: [], ...(checks as object) });
    if (url.startsWith('/api/failures/')) return json(failure);
    if (/\/trials\/\d+$/.test(url)) return json(trial);
    if (url.includes('/trials?')) return json({ run_id: RUN, trials: rows, next_cursor: null });
    return json({ error: 'not found' }, 404);
  }));
  return asked;
}
const filled = () => [...document.querySelectorAll('main button, .case button')].filter((b) => !/secondary|linklike|term-button/.test(b.className) && !b.matches('[role="tab"], [aria-pressed]')).map((b) => b.textContent);
const onTrial = () => render(<TrialPage runId={RUN} seq={16} />);
const onFailure = () => render(<FailurePage id={FAIL} />);

beforeEach(() => {
  resetMeForTests();
  vi.spyOn(api, 'me').mockResolvedValue(me(true));
  vi.spyOn(api, 'targets').mockResolvedValue([target()]);
  vi.spyOn(api, 'run').mockResolvedValue({ run: { id: RUN, target: 'shop' }, failures: [] } as unknown as Awaited<ReturnType<typeof api.run>>);
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  window.history.replaceState({}, '', '/');
});

describe('one page for a failure', () => {
  it.each([['its trial', onTrial, ['Runs', 'shop']], ['its failure', onFailure, ['Failures', 'Run of shop']]])('has the same parts at the address of %s, with its own way back', async (_, mount, trail) => {
    serve();
    mount();
    expect(await screen.findByRole('heading', { level: 1, name: 'shop: seed 1041 failed' })).toBeTruthy();
    for (const name of ['What happened, in guest time', 'Output', 'Confirmation', 'Keep and share']) expect(await screen.findByRole('heading', { name })).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Replay' })).toBeTruthy();
    expect([...screen.getByRole('navigation', { name: 'Breadcrumb' }).querySelectorAll('a')].map((a) => a.textContent)).toEqual(trail);
  });

  it('looks the trial up by the seed of the failure', async () => {
    const asked = serve();
    onFailure();
    await screen.findByRole('heading', { name: 'Output' });
    expect(asked).toContain(`/api/runs/${RUN}/trials?seed=1041&limit=1`);
  });

  it('does not pair a stored failure with a trial that did not fail', async () => {
    serve({ trial: shop({ trial: trialRow({ seq: 16, seed: '1041', verdict: 'pass', class: 'pass' }) }) });
    onFailure();
    expect(await screen.findByText(/does not say which trial/)).toBeTruthy();
    expect(screen.getByRole('heading', { level: 1 }).textContent).toBe('shop: seed 1041 failed');
  });

  it('tells a trial that is not stored from one that the server does not name', async () => {
    serve({ rows: [] });
    onFailure();
    expect(await screen.findByText(/No record of this trial is stored/)).toBeTruthy();
    cleanup();
    serve({ failure: stored({ seed: undefined }) });
    onFailure();
    expect(await screen.findByText(/does not say which trial/)).toBeTruthy();
    expect(screen.queryByText(/No record of this trial/)).toBeNull();
  });

  it('says that none is stored only where the server says so', async () => {
    serve({ trial: shop({ failure_id: null }) });
    onTrial();
    expect(await screen.findByText(/The server names no stored failure for this trial/)).toBeTruthy();
    expect(screen.queryByRole('button', { name: 'Replay' })).toBeNull();
    cleanup();
    serve({ trial: shop({ failure_id: undefined }) });
    onTrial();
    await screen.findByRole('heading', { name: 'Output' });
    expect(screen.queryByText(/The server names no stored failure/)).toBeNull();
  });
});

describe('steps', () => {
  const steps = [{ index: 0, action_id: 'a', label: 'command', state: '/srv/orders' }];
  const record = { ...stored().record, original_len: 3, shrunk_len: 3 };

  it('take the place of the time line for a simulation', async () => {
    serve({ rows: [], failure: stored({ steps, record: { ...record, original_len: 41 }, bundle: 'hairspring-bundle v2\nbackend=sim\n' }) });
    onFailure();
    expect(await screen.findByRole('heading', { name: 'Steps' })).toBeTruthy();
    expect(screen.getByText('The 3 steps that still fail, shortened from 41.')).toBeTruthy();
    expect(screen.queryByText(/No record of this trial/)).toBeNull();
  });

  it('are not claimed for a program, whose record counts the lines of its end', async () => {
    const failure = stored({ steps, record, bundle: 'hairspring-bundle v2\nbackend=hermit\n' });
    serve({ failure });
    onFailure();
    await screen.findByRole('heading', { name: 'Output' });
    expect(document.getElementById('steps-heading')).toBeNull();
    cleanup();
    serve({ failure, rows: [] });
    onFailure();
    expect(await screen.findByRole('heading', { name: 'The end of the trial, from its bundle' })).toBeTruthy();
    expect(document.body.textContent).not.toMatch(/still fail/);
  });
});

describe('what to do first', () => {
  it('is to run without the faults, under the answer, and is the one filled button', async () => {
    serve();
    onTrial();
    await waitFor(() => expect(filled()).toEqual([WITHOUT]));
    expect(screen.getByRole('button', { name: WITHOUT }).closest('header')).not.toBeNull();
    expect(screen.getByRole('button', { name: 'Replay' }).className).toContain('secondary');
  });

  it('starts the same seed without faults and opens the run', async () => {
    serve();
    const start = vi.spyOn(api, 'startRun').mockResolvedValue({ run: { id: 'run_2' } } as Awaited<ReturnType<typeof api.startRun>>);
    onTrial();
    const button = await screen.findByRole<HTMLButtonElement>('button', { name: WITHOUT });
    await waitFor(() => expect(button.disabled).toBe(false));
    fireEvent.click(button);
    await waitFor(() => expect(window.location.pathname).toBe('/runs/run_2'));
    expect(start).toHaveBeenCalledWith({ target: 'shop', seed: 1041, without_faults: true });
  });

  it.each([
    ['the target has no faults', {}, target({ faults: undefined })],
    ['the trial had none', { guest: { ...detail().guest, events: SHOP_EVENTS } }, target()],
    ['the browser cannot send the seed exactly', { trial: trialRow({ seq: 16, seed: '18446744073709551615' }) }, target()],
    ['the trial went on from a point, as its seed alone is another trial', { guest: { ...detail().guest, events: SHOP_EVENTS, faults: { ...SHOP_PLAN, seeds: { first: '102', taken: [{ seed: '1041', at: '1540000000' }] } } } }, target()],
  ])('is the replay when %s', async (_, over, t) => {
    vi.spyOn(api, 'targets').mockResolvedValue([t]);
    serve({ trial: shop(over as Partial<TrialDetailResponse>) });
    onTrial();
    await waitFor(() => expect(filled()).toEqual(['Replay']));
    expect(screen.queryByRole('button', { name: WITHOUT })).toBeNull();
  });

  it('is nothing for a person who may not run anything, who is told so once', async () => {
    vi.spyOn(api, 'me').mockResolvedValue(me(false));
    serve();
    onTrial();
    expect(await screen.findByText(/Your role \(read\) can read this page/)).toBeTruthy();
    expect(screen.queryByRole('button', { name: 'Replay' })).toBeNull();
    expect(screen.queryByRole('button', { name: WITHOUT })).toBeNull();
    expect(await screen.findByRole('button', { name: 'Download bundle' })).toBeTruthy();
  });

  it('speaks of no failure for a trial that did not fail', async () => {
    serve({ trial: shop({ failure_id: null, trial: trialRow({ seq: 16, seed: '1041', verdict: 'pass', class: 'pass' }) }) });
    onTrial();
    expect((await screen.findByRole('button', { name: WITHOUT })).className).toContain('secondary');
    expect(screen.queryByText(/the failure does not need a fault/)).toBeNull();
    expect(screen.queryByRole('heading', { name: 'Confirmation' })).toBeNull();
  });
});

describe('the stored checks and the sentence under the message', () => {
  const check = (kind: string, status: string, passed: number, failed = 0) => ({ id: kind, confirmation_id: 'conf_a', ordinal: 0, kind, status, counts: { passed, failed, inconclusive: 0 }, artefacts: [], environment: {}, started_at: 1, finished_at: 2, runner_trusted: true, created_at: 2, guest: { command: '', detail: {} } });
  const limit = () => document.querySelector('.case-limit')?.textContent;

  it.each([
    ['the rerun gave no answer and the replay repeated it', [check('same_seed_rerun', 'inconclusive', 0), check('bundle_replay', 'pass', 1)], true],
    ['the rerun failed in another way and the replay repeated it', [check('same_seed_rerun', 'fail', 0, 3), check('bundle_replay', 'pass', 1)], true],
    ['some of the reruns repeated it', [check('same_seed_rerun', 'inconclusive', 2)], true],
    ['only the fixed build was clean', [check('same_seed_rerun', 'inconclusive', 0), check('fixed_control', 'pass', 1)], false],
  ])('agree when %s', async (_, checks, isRepeated) => {
    serve({ checks: { finding: 'candidate', confirmation_id: 'conf_a', checks } });
    onFailure();
    await waitFor(() => expect(limit()).toContain(isRepeated ? 'A stored check repeated it, but the checks together do not confirm it.' : 'no stored check has repeated it'));
  });

  it('say that there are none to run only when that is known', async () => {
    vi.spyOn(api, 'targets').mockResolvedValue([target({ backend: 'sim', capabilities: { replay: true, confirm: false } as never })]);
    serve();
    vi.spyOn(api, 'failureChecks').mockRejectedValue(new Error('the store is away'));
    onFailure();
    await screen.findByText(/the store is away/);
    expect(limit()).not.toContain('there are no confirmation checks');
  });
});

describe('a trial that could not be loaded', () => {
  it('is asked for again only when the reader says so, and takes nothing away before', async () => {
    serve();
    const load = globalThis.fetch;
    let isAway = true;
    vi.stubGlobal('fetch', vi.fn(async (url: string) => (isAway && /\/trials\/\d+$/.test(String(url)) ? json({ error: 'the store is away' }, 500) : load(url))));
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      onFailure();
      const replay = await screen.findByRole('button', { name: 'Replay' });
      await screen.findByText(/the store is away/);
      replay.focus();
      isAway = false;
      await vi.advanceTimersByTimeAsync(120_000);
      expect(document.activeElement).toBe(replay);
      fireEvent.click(screen.getByRole('button', { name: 'Try again' }));
      expect(await screen.findByRole('heading', { name: 'Output' })).toBeTruthy();
    } finally {
      vi.useRealTimers();
    }
  });

  it('does not take the reader back to the section of the address when it comes', async () => {
    window.history.replaceState({}, '', `/failures/${FAIL}#confirmation-heading`);
    serve();
    const load = globalThis.fetch;
    let isAway = true;
    vi.stubGlobal('fetch', vi.fn(async (url: string) => (isAway && /\/trials\/\d+$/.test(String(url)) ? json({ error: 'the store is away' }, 500) : load(url))));
    onFailure();
    await waitFor(() => expect(document.activeElement?.id).toBe('confirmation-heading'));
    isAway = false;
    const again = await screen.findByRole('button', { name: 'Try again' });
    again.focus();
    fireEvent.click(again);
    expect(again.textContent).toBe('Trying again…');
    expect(again.getAttribute('aria-disabled')).toBe('true');
    await screen.findByRole('heading', { name: 'Output' });
    await waitFor(() => expect(document.activeElement?.tagName).toBe('H1'));
    expect(document.activeElement?.id).not.toBe('confirmation-heading');
  });
});

it('draws no Replay before it is known whether the target can replay', async () => {
  let answer: (targets: Awaited<ReturnType<typeof api.targets>>) => void = () => undefined;
  vi.spyOn(api, 'targets').mockReturnValue(new Promise((resolve) => (answer = resolve)));
  serve();
  onFailure();
  await screen.findByRole('heading', { name: 'Output' });
  expect(screen.queryByRole('button', { name: 'Replay' })).toBeNull();
  answer([target()]);
  expect(await screen.findByRole('button', { name: 'Replay' })).toBeTruthy();
});

describe('links to the sections', () => {
  it('lead only to what is on the page', async () => {
    vi.spyOn(api, 'targets').mockResolvedValue([target({ faults: undefined })]);
    serve({ trial: shop({ failure_id: null, trial: trialRow({ seq: 16, seed: '1041', verdict: 'pass', class: 'pass' }) }) });
    onTrial();
    const nav = await screen.findByRole('navigation', { name: 'On this page' });
    for (const a of nav.querySelectorAll('a')) expect(document.getElementById(a.hash.slice(1)), a.hash).not.toBeNull();
    expect(nav.textContent).not.toContain('Run it again');
  });

  it('lead to headings that can take the keyboard', async () => {
    serve({ checks: { checks: [] } });
    onTrial();
    await screen.findByRole('heading', { name: 'Confirmation' });
    const nav = screen.getByRole('navigation', { name: 'On this page' });
    expect(nav.textContent).toContain('Confirmation');
    for (const a of nav.querySelectorAll('a')) expect(document.getElementById(a.hash.slice(1))?.getAttribute('tabindex'), a.hash).toBe('-1');
  });

  it('reach the confirmation although it comes after the trial', async () => {
    window.history.replaceState({}, '', `/runs/${RUN}/trials/16#confirmation-heading`);
    serve();
    onTrial();
    await waitFor(() => expect(document.activeElement?.id).toBe('confirmation-heading'));
  });
});

describe('the message as recorded', () => {
  const message = "always 'orders.paid_once' was false 1 time(s) (proc main, thread writer#1, ordinal 2301): an order is paid once";
  const texts = () => screen.queryAllByLabelText('The message as recorded').map((e) => e.textContent);
  const failure = stored({ record: { ...stored().record, message } });
  const trial = (over: Partial<TrialDetailResponse> = {}) => shop({ trial: trialRow({ seq: 16, seed: '1041', guest: { reason: message, failing_ids: [] } }), ...over });

  it.each([['kept', undefined], ['not kept', []]])('is whole on the page, once, when its trial is %s', async (_, rows) => {
    serve({ failure, trial: trial(), rows });
    onFailure();
    await waitFor(() => expect(texts()).toEqual([message]));
    expect(document.querySelector('.case-message')?.textContent).toBe('orders.paid_once did not hold: an order is paid once');
  });

  it('is on the page of a trial without a stored failure', async () => {
    serve({ trial: trial({ failure_id: null }) });
    onTrial();
    await waitFor(() => expect(texts()).toEqual([message]));
  });
});

describe('text of the program', () => {
  it('is shown as text in the steps and the bundle, with hidden characters made visible', async () => {
    const evil = '<img src=x>\u202e';
    serve({ rows: [], failure: stored({ steps: [{ index: 0, action_id: 'a', label: evil, state: evil }], bundle: `backend=sim\n${evil}` }) });
    onFailure();
    await screen.findByRole('heading', { name: 'Steps' });
    fireEvent.click(screen.getByRole('button', { name: 'Show every state' }));
    expect(document.querySelector('.case img')).toBeNull();
    expect(document.querySelector('.case')?.textContent).not.toContain('\u202e');
  });
});
