// @vitest-environment happy-dom
import { cleanup, render } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import type { Run } from '../types';
import { RunHeader } from './RunHeader';

afterEach(cleanup);

const run = (over: Partial<Run> = {}) =>
  ({ id: 'run_1', target: 'shop', backend: 'dhyve', seed: '1', state: 'passed', steps: 24, trials: 24, created_at: 1, config_json: '{}', ...over }) as unknown as Run;
const words = (r: Run) => render(<RunHeader run={r} completion={undefined} inputId={undefined} setUp={undefined} updatedAt={undefined} />).container.textContent;
const asked = (more: object) => JSON.stringify({ target: 'shop', seed: 1, budget: { max_trials: 30, max_steps: 30, wall_secs: 60 }, ...more });

describe('RunHeader', () => {
  it('counts one step and one trial as one', () => {
    expect(words(run({ backend: 'sim', steps: 1, trials: 1 }))).toContain('1 step, 1 trial');
    expect(words(run({ trials: 1 }))).not.toContain('1 trials');
    expect(words(run({ backend: 'sim', steps: 2000 }))).toContain('2,000 steps, 24 trials');
  });

  it('gives no steps for a backend whose steps are its trials', () => {
    expect(words(run())).toContain('Progress24 trials');
    expect(words(run())).not.toContain('step');
  });

  it('says of how many while the run is going, and only then', () => {
    const config_json = asked({});
    expect(words(run({ state: 'running', trials: 4, config_json }))).toContain('4 of at most 30 trials');
    expect(words(run({ state: 'running', trials: 4 }))).toContain('Progress4 trials');
    expect(words(run({ trials: 4, config_json }))).toContain('Progress4 trials');
  });

  it('says that a branch is one, and leads to the trial it began in', () => {
    const at = { after_line: { text: 'web: order 17: no answer', occurrence: 1 } };
    const config_json = asked({ branch: { run_id: 'run_0123456789abcdef', trial: 2, steps: [{ seed: 5, at }] } });
    expect(words(run({ config_json }))).toContain('A branch. Its trials were to begin at a moment of an earlier one: Trial 2 of run run_0123456789abcdef, right after the line web: order 17: no answer');
    expect(document.querySelector('a[href="/runs/run_0123456789abcdef/trials/2"]')).toBeTruthy();
    cleanup();
    expect(words(run({ config_json: asked({}) }))).not.toContain('branch');
  });
});
