// @vitest-environment happy-dom
import axe from 'axe-core';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { resetMeForTests } from '../meStore';
import { RunNextSteps } from '../pages/RunHeader';
import { StartPage } from '../pages/StartPage';
import type { Run } from '../types';
import { RequestPanel } from './RequestPanel';

const own = { max_steps: 1000, max_trials: 200, wall_secs: 60 };
const run = (config: Record<string, unknown> | undefined, over: Partial<Run> = {}): Run =>
  ({ id: 'run_1', target: 'shop', backend: 'sim', state: 'passed', seed: 7, created_at: 1, trials: 1, steps: 1, ...(config === undefined ? {} : { config_json: JSON.stringify(config) }), ...over }) as Run;
const stored = (over: Record<string, unknown> = {}) => ({ target: 'shop', seed: 7, budget: own, mode: 'sweep', ...over });
const json = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status });
const text = () => document.body.textContent ?? '';
const factsOf = () => Object.fromEntries([...document.querySelectorAll('.run-request dt')].map((dt) => [dt.textContent, dt.nextElementSibling?.textContent]));
const noViolations = async () => {
  const { violations } = await axe.run(document.body, { rules: { 'color-contrast': { enabled: false }, region: { enabled: false } } });
  expect(violations.map((v) => v.id)).toEqual([]);
};

beforeEach(resetMeForTests);
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  resetMeForTests();
  window.history.replaceState({}, '', '/');
});

describe('what a run was asked for', () => {
  it('is a closed panel with the kind, the seeds and the limits; steps only where they count', async () => {
    const { rerender } = render(<RequestPanel run={run(stored())} />);
    expect(screen.getByText('What was asked for').closest('details')?.open).toBe(false);
    expect(factsOf()).toEqual({ 'Run type': 'Measure how often (sweep)', Seeds: '7 to 206', Trials: '200 at most', 'Time limit': '60 seconds', Steps: '1,000 at most' });
    await noViolations();
    rerender(<RequestPanel run={run(stored(), { backend: 'wasm' })} />);
    expect(factsOf()['Instructions in a trial']).toBe('1,000 at most');
    expect(factsOf().Steps).toBeUndefined();
    rerender(<RequestPanel run={run(stored({ mode: 'search' }), { backend: 'hermit' })} />);
    expect(factsOf()).toEqual({ 'Run type': 'Find a failure (search)', Seeds: 'from 7 on', Trials: '200 at most', 'Time limit': '60 seconds' });
  });

  it('names the faults in words, and does not list faults that were left out', () => {
    const faults = { level: 'low', kinds: ['cut', 'pause'], services: { db: 'high' } };
    const { rerender } = render(<RequestPanel run={run(stored({ faults }), { backend: 'dhyve' })} />);
    expect(factsOf().Faults).toBe('cut a network link, pause a service; level low; db: high');
    rerender(<RequestPanel run={run(stored({ faults, mode: 'search', without_faults: true }), { backend: 'dhyve' })} />);
    expect(factsOf()['Run type']).toBe('One seed again without the faults');
    expect(factsOf().Faults, 'the facts above the panel say it').toBeUndefined();
  });

  it('links to the trial a branch began in and shows the line as text', () => {
    const branch = { run_id: 'run_0', trial: 3, steps: [{ at: { after_line: { text: '<b>ready</b>\u202e', occurrence: 1 } } }] };
    render(<RequestPanel run={run(stored({ branch }), { backend: 'dhyve' })} />);
    expect(screen.getByRole('link', { name: 'Trial 3 of run run_0' }).getAttribute('href')).toBe('/runs/run_0/trials/3');
    expect(factsOf()['Began from']).toContain('right after the line <b>ready</b>');
    expect(text()).not.toContain('\u202e');
  });

  it('says so when the run was stored without its settings', () => {
    render(<RequestPanel run={run(undefined)} />);
    expect(text()).toContain('This run was stored without its settings.');
  });
});

describe('the link that runs it again', () => {
  const steps = (r: Run) => render(<RunNextSteps run={r} failures={[]} firstFailing={undefined} onCancel={undefined} />);
  it('leads to the form filled in from the run, or only to its target when nothing was stored', () => {
    steps(run(stored()));
    expect(screen.getByRole('link', { name: 'Run again with these settings' }).getAttribute('href')).toBe('/start?from=run_1');
    cleanup();
    steps(run(undefined));
    expect(screen.getByRole('link', { name: 'Start a run of this target' }).getAttribute('href')).toBe('/start?target=shop');
  });
});

describe('the start page opened from a run', () => {
  const targets = [
    { name: 'other', kind: 'sim', description: '', budget: { max_steps: 1, max_trials: 2, wall_secs: 3 } },
    { name: 'shop', kind: 'sim', description: '', budget: own, faults: ['cut'] },
  ];
  function open(answer: Run | number, role = 'run', list: unknown[] = targets, limit?: { secs: number; after: Promise<void> }) {
    const bodies: unknown[] = [];
    vi.stubGlobal('fetch', vi.fn(async (url: string, init?: RequestInit) => {
      if (url === '/api/me') await limit?.after;
      if (url === '/api/me') return json({ ...(limit && { run: { max_wall_secs: limit.secs } }), role, open_mode: false, can: { read: true, run: role !== 'read', admin: false }, roles: ['read', 'run', 'admin'] });
      if (url === '/api/targets') return json({ targets: list });
      if (url === '/api/runs/run_1') return typeof answer === 'number' ? json({ error: 'not found' }, answer) : json({ run: answer, failures: [] });
      if (url === '/api/runs' && init?.method === 'POST') {
        bodies.push(JSON.parse(String(init.body)));
        return json({ run: { id: 'run_2' } }, 201);
      }
      return json({ error: 'not found' }, 404);
    }));
    window.history.replaceState({}, '', '/start?from=run_1');
    render(<StartPage />);
    return bodies;
  }
  const press = async (name: string) => {
    const b = await screen.findByRole<HTMLButtonElement>('button', { name });
    await waitFor(() => expect(b.disabled).toBe(false));
    fireEvent.click(b);
  };

  it('fills the form in and starts the same run', async () => {
    const bodies = open(run(stored({ range_named: true, budget: { max_steps: 50, max_trials: 30, wall_secs: 90 } })));
    const seed = await screen.findByLabelText<HTMLInputElement>('Seed (optional)');
    expect(seed.value).toBe('7');
    expect(screen.getByLabelText<HTMLSelectElement>('Target').value).toBe('shop');
    expect(screen.getByLabelText<HTMLInputElement>('Measure how often (sweep)').checked).toBe(true);
    expect(screen.getByLabelText<HTMLInputElement>(/^Trials/).value).toBe('30');
    expect(screen.getByLabelText<HTMLInputElement>(/^Time limit/).value).toBe('90');
    expect(screen.getByRole('link', { name: 'run_1' }).getAttribute('href')).toBe('/runs/run_1');
    expect(text()).toContain('The same seeds run again, on the target as it is configured now. Clear the seed to use new ones.');
    await noViolations();
    await press('Start sweep');
    await waitFor(() => expect(bodies).toEqual([{ target: 'shop', seed: 7, mode: 'sweep', budget: { max_steps: 50, max_trials: 30, wall_secs: 90 } }]));
    await waitFor(() => expect(window.location.pathname).toBe('/runs/run_2'));
  });

  it('waits for the time limit of the server, and does not cut a longer one to 600 seconds', async () => {
    let answer = () => {};
    const after = new Promise<void>((done) => (answer = done));
    const bodies = open(run(stored({ range_named: true, budget: { ...own, wall_secs: 5000 } })), 'run', targets, { secs: 7200, after });
    await waitFor(() => expect(fetch).toHaveBeenCalledWith('/api/runs/run_1', expect.anything()));
    // Long enough for the run's answer to be drawn, if it were.
    await new Promise((done) => setTimeout(done, 50));
    expect(text()).toContain('the settings of the run');
    expect(screen.queryByLabelText(/^Time limit/)).toBeNull();
    answer();
    expect((await screen.findByLabelText<HTMLInputElement>('Time limit in seconds (1 to 7,200)')).value).toBe('5000');
    expect(text()).not.toContain('at most.');
    await press('Start sweep');
    await waitFor(() => expect(bodies).toMatchObject([{ budget: { wall_secs: 5000 } }]));
  });

  it('sends no limits for a run that had the target’s own', async () => {
    const bodies = open(run(stored({ mode: 'search' })));
    await press('Start run');
    await waitFor(() => expect(bodies).toEqual([{ target: 'shop', seed: 7, mode: 'search' }]));
  });

  it('keeps the steps and trials of a search, which have no field, also when the time is cleared', async () => {
    const bodies = open(run(stored({ mode: 'search', budget: { max_steps: 50, max_trials: 30, wall_secs: 90 } })));
    fireEvent.change(await screen.findByLabelText(/^Time limit/), { target: { value: '' } });
    expect(text()).toContain('30 trials');
    await press('Start run');
    await waitFor(() => expect(bodies).toEqual([{ target: 'shop', seed: 7, mode: 'search', budget: { max_steps: 50, max_trials: 30, wall_secs: 60 } }]));
  });

  it('keeps the target’s own time above 600 seconds when the server allows it', async () => {
    const list = [{ ...targets[1], budget: { ...own, wall_secs: 5000 } }];
    const bodies = open(run(stored({ mode: 'search', budget: { max_steps: 50, max_trials: 30, wall_secs: 5000 } })), 'run', list, { secs: 7200, after: Promise.resolve() });
    fireEvent.change(await screen.findByLabelText(/^Time limit/), { target: { value: '' } });
    await press('Start run');
    await waitFor(() => expect(bodies).toEqual([{ target: 'shop', seed: 7, mode: 'search', budget: { max_steps: 50, max_trials: 30, wall_secs: 5000 } }]));
  });

  it('starts one seed without the faults with a button of its own', async () => {
    const bodies = open(run(stored({ mode: 'search', without_faults: true, budget: { ...own, max_trials: 1 } })));
    expect((await screen.findByRole('link', { name: 'Start another run' })).getAttribute('href')).toBe('/start');
    expect(screen.getByRole('link', { name: 'run_1' }).getAttribute('href')).toBe('/runs/run_1');
    await press('Run seed 7 again without the faults');
    await waitFor(() => expect(bodies).toEqual([{ target: 'shop', seed: 7, without_faults: true, budget: { ...own, max_trials: 1 } }]));
  });

  it('says why one seed without the faults cannot be run when the target has none', async () => {
    open(run(stored({ mode: 'search', without_faults: true })), 'run', [{ ...targets[1], faults: undefined }]);
    await waitFor(() => expect(text()).toContain('shop has no faults now, so there are none to leave out.'));
    expect(document.querySelector('form')).toBeNull();
  });

  it('sends a branch back to the run it began in', async () => {
    open(run(stored({ branch: { run_id: 'run_0', trial: 3, steps: [{ at: { branches: 5 } }] } })));
    const link = await screen.findByRole('link', { name: 'Run other seeds from a moment of trial 3' });
    expect(link.getAttribute('href')).toBe('/runs/run_0/seeds#from-trial-3');
    expect(document.querySelector('form')).toBeNull();
  });

  it('does not open on another target when the run’s own is gone', async () => {
    open(run({ ...stored(), target: 'gone' }, { target: 'gone' }));
    await waitFor(() => expect(text()).toContain('This server no longer has the target gone, so this run cannot be started again here.'));
    expect(document.querySelector('form')).toBeNull();
    expect(screen.getByRole('link', { name: 'Start another run' }).getAttribute('href')).toBe('/start');
  });

  it('says so when the run is gone, and when it was stored without settings, and still has the form', async () => {
    open(404);
    await waitFor(() => expect(text()).toContain('This server has no run run_1, so nothing is filled in.'));
    expect(document.querySelector('form')).not.toBeNull();
    cleanup();
    open(run({}));
    await waitFor(() => expect(text()).toContain('was stored without its settings, so only the target is filled in.'));
    expect(screen.getByLabelText<HTMLSelectElement>('Target').value).toBe('shop');
  });

  it('tells a read caller why the button is off', async () => {
    open(run(stored()), 'read');
    await waitFor(() => expect(text()).toContain('Your role (read) cannot start runs or sweeps.'));
    expect(screen.getByRole<HTMLButtonElement>('button', { name: 'Start sweep' }).disabled).toBe(true);
  });
});
