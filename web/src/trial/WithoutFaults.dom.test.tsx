// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { api } from '../api';
import { resetMeForTests } from '../meStore';
import type { Target } from '../types';
import { trialRow } from './fixtures';
import { TrialActions } from './TrialActions';

const target = (faults?: readonly string[]): Target => ({ name: 'shop', kind: 'compose', description: '', faults });
const NAME = 'Run again without the faults';
const SHORTEST = 'Shortest failing steps for this run';
const me = (run: boolean) => ({ role: run ? 'run' : 'read', open_mode: false, can: { read: true, run, admin: false }, roles: ['read', 'run', 'admin'] }) as Awaited<ReturnType<typeof api.me>>;
const mount = (over: Parameters<typeof trialRow>[0] = {}, hadFaults = true) =>
  render(<TrialActions runId="run_1" trial={trialRow({ seed: '1041', ...over })} context={undefined} target="shop" hadFaults={hadFaults} />);

beforeEach(() => {
  resetMeForTests();
  vi.spyOn(api, 'me').mockResolvedValue(me(true));
  vi.spyOn(api, 'targets').mockResolvedValue([target(['cut'])]);
  vi.spyOn(api, 'run').mockResolvedValue({ run: { id: 'run_1' }, failures: [{ id: 'f_abc' }] } as unknown as Awaited<ReturnType<typeof api.run>>);
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe('Run again without the faults', () => {
  it('is the main button of a failed trial that had faults, before the shortest steps, and is there once', async () => {
    mount();
    const button = await screen.findByRole<HTMLButtonElement>('button', { name: NAME });
    await waitFor(() => expect(button.className).not.toContain('secondary'));
    const link = await screen.findByRole('link', { name: SHORTEST });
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

  it.each([
    ['a trial that did not fail', { verdict: 'pass' as const, class: 'pass' as const }, true],
    ['a person who may not start runs', {}, false],
  ])('leaves the shortest steps as the main button for %s', async (_, over, run) => {
    vi.spyOn(api, 'me').mockResolvedValue(me(run));
    mount(over);
    const button = await screen.findByRole('button', { name: NAME });
    const link = await screen.findByRole('link', { name: SHORTEST });
    expect(button.className).toContain('secondary');
    expect(link.className).not.toContain('secondary');
  });

  it.each([
    ['a target that has no faults', target(), '1', true],
    ['a seed the browser cannot send exactly', target(['cut']), '18446744073709551615', true],
    ['a trial that had none', target(['cut']), '1', false],
  ])('is not offered for %s', async (_, t, seed, hadFaults) => {
    vi.spyOn(api, 'targets').mockResolvedValue([t]);
    mount({ seed }, hadFaults);
    const link = await screen.findByRole('link', { name: SHORTEST });
    await waitFor(() => expect(api.targets).toHaveBeenCalled());
    expect(screen.queryByRole('button', { name: NAME })).toBeNull();
    expect(link.className).not.toContain('secondary');
  });
});
