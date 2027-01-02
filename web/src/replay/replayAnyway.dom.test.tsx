// @vitest-environment happy-dom
import axe from 'axe-core';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { FailurePage } from '../pages/FailurePage';

const failure = {
  record: { id: 'f_abc', run_id: 'run_1', target: 'seats', message: 'm', original_len: 3, shrunk_len: 1, bundle_hash: 'cd'.repeat(32), created_at: 1 },
  steps: [{ index: 0, action_id: 'a', label: 'the first step', state: 's' }],
  bundle: 'the bundle text',
};
const REASON = 'environment mismatch: the loader changed\u202e';
const json = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status });

/** Answers a strict replay with `strict` and one that allows a change with `allowed`. */
function serve(strict: () => Response | Promise<Response>, allowed: () => Response | Promise<Response> = () => json({ reproduced: true, steps: [] })) {
  const bodies: unknown[] = [];
  vi.stubGlobal('fetch', vi.fn(async (url: string, init?: RequestInit) => {
    if (url === '/api/failures/f_abc') return json(failure);
    if (url !== '/api/replay') return json({ error: 'not found' }, 404);
    const body = JSON.parse(String(init?.body));
    bodies.push(body);
    return body.allow_environment_change === true ? allowed() : strict();
  }));
  return bodies;
}
const refused = () => json({ error: REASON, code: 'environment_mismatch' }, 409);
const anyway = { name: 'Replay all the same' };
const text = () => document.body.textContent ?? '';

async function pressReplay() {
  render(<FailurePage id="f_abc" />);
  fireEvent.click(await screen.findByRole('button', { name: 'Replay' }));
}

describe('a replay refused because the machine changed', () => {
  beforeEach(() => window.history.replaceState({}, '', '/failures/f_abc'));
  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
  });

  it('says that nothing was run and why, and offers the replay all the same', async () => {
    const bodies = serve(refused);
    await pressReplay();
    expect(await screen.findByRole('button', anyway)).toBeTruthy();
    expect(text()).toContain('Nothing was run: this machine, or the software on it, is not as it was when the failure was recorded.');
    expect(text()).toContain('the loader changed');
    expect(text()).not.toContain('\u202e');
    expect(text()).toContain('If the failure does not come back then, that shows nothing');
    expect(bodies).toEqual([{ bundle: 'the bundle text' }]);
    const { violations } = await axe.run(document.body, { rules: { 'color-contrast': { enabled: false }, region: { enabled: false } } });
    expect(violations.map((v) => v.id)).toEqual([]);
  });

  it('replays, runs one at a time, and says of a miss that it shows nothing', async () => {
    let answer: (r: Response) => void = () => undefined;
    const bodies = serve(refused, () => new Promise((resolve) => { answer = resolve; }));
    await pressReplay();
    fireEvent.click(await screen.findByRole('button', anyway));
    const waiting = await screen.findByRole<HTMLButtonElement>('button', { name: 'Replaying…' });
    expect(waiting.getAttribute('aria-disabled')).toBe('true');
    fireEvent.click(waiting);
    fireEvent.click(screen.getByRole('button', { name: 'Replay' }));
    await waitFor(() => expect(bodies).toHaveLength(2));
    expect(bodies[1]).toEqual({ bundle: 'the bundle text', allow_environment_change: true });
    answer(json({ reproduced: false, steps: [], environment_changed: true, warnings: ['ld.so is `b` and was `a`'] }));
    await screen.findByText('Did not fail on replay');
    expect(text()).toContain('The machine, or the software on it, is not as it was when the failure was recorded, so this does not show that the failure is fixed.');
    expect(text()).toContain('ld.so is `b` and was `a`');
    expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Replay' }));
    expect(screen.queryByRole('button', anyway)).toBeNull();
  });

  it('labels a failure that came back with the machine it came back on', async () => {
    serve(refused, () => json({ reproduced: true, steps: [], environment_changed: true }));
    await pressReplay();
    fireEvent.click(await screen.findByRole('button', anyway));
    await screen.findByText('Failed again on replay');
    expect(text()).toContain('The machine, or the software on it, is not as it was when the failure was recorded.');
    expect(text()).not.toContain('so this does not show that the failure is fixed.');
  });

  it('says that a replay is going on, and starts no second one', async () => {
    let answer: (r: Response) => void = () => undefined;
    const bodies = serve(() => new Promise<Response>((resolve) => { answer = resolve; }));
    await pressReplay();
    const going = await screen.findByRole('button', { name: 'Replaying…' });
    expect(going.getAttribute('aria-disabled')).toBe('true');
    expect(screen.getByText('The server is replaying the failure.').getAttribute('role')).toBe('status');
    fireEvent.click(going);
    answer(json({ reproduced: true, steps: [] }));
    await screen.findByText('Failed again on replay');
    expect(bodies).toHaveLength(1);
    expect(screen.getByRole('button', { name: 'Replay' }).getAttribute('aria-disabled')).toBe('false');
    expect(screen.queryByText('The server is replaying the failure.')).toBeNull();
  });

  it('takes the earlier verdict away when a later replay is refused', async () => {
    serve(refused);
    await pressReplay();
    fireEvent.click(await screen.findByRole('button', anyway));
    await screen.findByText('Failed again on replay');
    fireEvent.click(screen.getByRole('button', { name: 'Replay' }));
    await screen.findByRole('button', anyway);
    expect(screen.queryByText('Failed again on replay')).toBeNull();
  });

  it('takes an earlier refusal away while another replay is going on', async () => {
    let calls = 0;
    serve(() => (++calls === 1 ? refused() : new Promise<Response>(() => undefined)));
    await pressReplay();
    await screen.findByRole('button', anyway);
    fireEvent.click(screen.getByRole('button', { name: 'Replay' }));
    await screen.findByRole('button', { name: 'Replaying…' });
    expect(screen.queryByRole('button', anyway)).toBeNull();
    expect(text()).not.toContain('Nothing was run');
  });

  it('leaves the keyboard on the button when that replay fails to start', async () => {
    serve(refused, () => json({ error: 'the queue is full' }, 429));
    await pressReplay();
    const button = await screen.findByRole('button', anyway);
    button.focus();
    fireEvent.click(button);
    await screen.findByText('the queue is full');
    expect(document.activeElement).toBe(screen.getByRole('button', anyway));
  });

  it('is not offered for any other refusal, nor for a replay that ran on the same machine', async () => {
    serve(() => json({ error: 'the queue is full' }, 409));
    await pressReplay();
    expect((await screen.findByText('the queue is full')).closest('[role="alert"]')).not.toBeNull();
    expect(screen.queryByRole('button', anyway)).toBeNull();
    cleanup();
    serve(() => json({ reproduced: false, steps: [] }));
    await pressReplay();
    await screen.findByText('Did not fail on replay');
    expect(text()).not.toContain('not as it was when the failure was recorded');
  });
});
