// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { api } from '../api';
import { resetMeForTests } from '../meStore';
import type { Target } from '../types';
import { SHOP_EVENTS, SHOP_PLAN } from '../timeline/fixtures';
import { detail, trialRow } from './fixtures';
import { TrialActions } from './TrialActions';
import { TrialPage } from './TrialPage';

const target = (faults?: readonly string[]): Target => ({ name: 'shop', kind: 'compose', description: '', faults });
const NAME = 'Run again without the faults';
const STORED = 'Open its stored failure';
const me = (run: boolean) => ({ role: run ? 'run' : 'read', open_mode: false, can: { read: true, run, admin: false }, roles: ['read', 'run', 'admin'] }) as Awaited<ReturnType<typeof api.me>>;
const mount = (over: Parameters<typeof trialRow>[0] = {}, hadFaults = true) =>
  render(<TrialActions runId="run_1" trial={trialRow({ seed: '1041', ...over })} failureId="f_abc" context={undefined} target="shop" hadFaults={hadFaults} />);

beforeEach(() => {
  resetMeForTests();
  vi.spyOn(api, 'me').mockResolvedValue(me(true));
  vi.spyOn(api, 'targets').mockResolvedValue([target(['cut'])]);
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

describe('Run again without the faults', () => {
  it('is the main button of a failed trial that had faults, before its stored failure, and is there once', async () => {
    mount();
    const button = await screen.findByRole<HTMLButtonElement>('button', { name: NAME });
    await waitFor(() => expect(button.className).not.toContain('secondary'));
    const link = await screen.findByRole('link', { name: STORED });
    expect(link.className).toContain('secondary');
    expect(button.compareDocumentPosition(link) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(screen.getByText(/that is one seed, and no proof of the cause/)).toBeTruthy();
  });

  it('starts the same seed without faults and opens the run', async () => {
    const start = vi.spyOn(api, 'startRun').mockResolvedValue({ run: { id: 'run_2' } } as Awaited<ReturnType<typeof api.startRun>>);
    mount();
    const button = await screen.findByRole<HTMLButtonElement>('button', { name: NAME });
    await waitFor(() => expect(button.disabled).toBe(false));
    fireEvent.click(button);
    await waitFor(() => expect(window.location.pathname).toBe('/runs/run_2'));
    expect(start).toHaveBeenCalledWith({ target: 'shop', seed: 1041, without_faults: true });
  });

  it('leaves the stored failure as the main button for a person who may not start runs', async () => {
    vi.spyOn(api, 'me').mockResolvedValue(me(false));
    mount();
    const button = await screen.findByRole('button', { name: NAME });
    const link = await screen.findByRole('link', { name: STORED });
    expect(button.className).toContain('secondary');
    expect(link.className).not.toContain('secondary');
  });

  it('is no main button for a trial that did not fail', async () => {
    mount({ verdict: 'pass', class: 'pass' });
    const button = await screen.findByRole<HTMLButtonElement>('button', { name: NAME });
    await waitFor(() => expect(button.disabled).toBe(false));
    expect(button.className).toContain('secondary');
  });

  it.each([
    ['a target that has no faults', target(), '1', true],
    ['a seed the browser cannot send exactly', target(['cut']), '18446744073709551615', true],
    ['a trial that had none', target(['cut']), '1', false],
  ])('is not offered for %s', async (_, t, seed, hadFaults) => {
    vi.spyOn(api, 'targets').mockResolvedValue([t]);
    mount({ seed }, hadFaults);
    const link = await screen.findByRole('link', { name: STORED });
    await waitFor(() => expect(api.targets).toHaveBeenCalled());
    expect(screen.queryByRole('button', { name: NAME })).toBeNull();
    expect(link.className).not.toContain('secondary');
  });

  it.each([
    ['is offered on the page of a trial that started where all do', undefined, true],
    ['is not offered when the trial went on from a point, as its seed alone is another trial', { first: '102', taken: [{ seed: '1041', at: '1540000000' }] }, false],
  ])('%s', async (_, seeds, offered) => {
    const run = { run: { id: 'run_0123', target: 'shop' }, failures: [{ id: 'f_abc' }] };
    vi.spyOn(api, 'run').mockResolvedValue(run as unknown as Awaited<ReturnType<typeof api.run>>);
    const plain = detail();
    const trial = { ...plain, failure_id: 'f_abc', guest: { ...plain.guest, events: SHOP_EVENTS, faults: { ...SHOP_PLAN, seeds } } };
    vi.stubGlobal('fetch', vi.fn(async (input: string) =>
      /\/trials\/\d+$/.test(String(input)) ? new Response(JSON.stringify(trial)) : new Response('{"error":"not found"}', { status: 404 })));
    render(<TrialPage runId="run_0123" seq={16} />);
    await screen.findByRole('link', { name: STORED });
    await screen.findByText(offered ? /The same seed always plans the same faults/ : /This trial went on from a point of another/);
    if (offered) await screen.findByRole('button', { name: NAME });
    else expect(screen.queryByRole('button', { name: NAME })).toBeNull();
  });
});
