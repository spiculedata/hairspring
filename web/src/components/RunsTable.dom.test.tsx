// @vitest-environment happy-dom
import { cleanup, render } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import type { Run } from '../types';
import { RunsTable } from './RunsTable';

afterEach(cleanup);

describe('RunsTable', () => {
  it('counts one step as one, in the note a narrow window shows', () => {
    const run = (id: string, steps: number) => ({ id, target: 'shop', backend: 'sim', seed: '1', state: 'passed', steps, trials: 1, created_at: 1 }) as unknown as Run;
    const { container } = render(<RunsTable runs={[run('run_1', 1), run('run_2', 2000)]} />);
    expect([...container.querySelectorAll('.steps-note')].map((n) => n.textContent)).toEqual(['1 step', '2,000 steps']);
  });

  it('gives the trials, and no steps, for a backend whose steps are its trials', () => {
    const run = { id: 'run_1', target: 'shop', backend: 'dhyve', seed: '1', state: 'passed', steps: 24, trials: 24, created_at: 1 } as unknown as Run;
    const { container } = render(<RunsTable runs={[run]} />);
    expect(container.querySelector('.steps-note')?.textContent).toBe('24 trials');
    expect([...container.querySelectorAll('td.num')].map((n) => n.textContent)).toEqual(['24', '–']);
  });
});
