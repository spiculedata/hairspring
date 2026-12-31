// @vitest-environment happy-dom
import { cleanup, render } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import type { Run } from '../types';
import { RunHeader } from './RunHeader';

afterEach(cleanup);

const run = (steps: number, trials: number) =>
  ({ id: 'run_1', target: 'shop', backend: 'dhyve', seed: '1', state: 'passed', steps, trials, created_at: 1, config_json: '{}' }) as unknown as Run;
const words = (r: Run) => render(<RunHeader run={r} completion={undefined} inputId={undefined} setUp={undefined} updatedAt={undefined} />).container.textContent;

describe('RunHeader', () => {
  it('counts one step and one trial as one', () => {
    expect(words(run(1, 1))).toContain('1 step, 1 trial');
    expect(words(run(1, 1))).not.toContain('1 trials');
    expect(words(run(2000, 24))).toContain('2,000 steps, 24 trials');
  });
});
