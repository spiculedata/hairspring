import { renderToString } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import type { Run } from '../types';
import { BranchOf } from './MomentText';

const run = (branch?: unknown): Run =>
  ({ id: 'run_2', target: 'shop', backend: 'dhyve', seed: 9, config_json: JSON.stringify({ target: 'shop', seed: 9, branch }) }) as unknown as Run;
const from = (at: unknown) => ({ run_id: 'run_1', trial: 3, run_seed: '1', input_id: 'a', save_count: 1, steps: [{ seed: '9', at }] });
const html = (r: Run) => renderToString(<BranchOf run={r} />).replace(/<!-- -->/g, '');

describe('BranchOf', () => {
  it('says that a run is a branch, of which trial, and from which line', () => {
    const out = html(run(from({ after_line: { text: 'ready', occurrence: 2 } })));
    expect(out).toContain('A branch.');
    expect(out).toContain('<a href="/runs/run_1/trials/3">Trial 3 of run run_1</a>');
    expect(out.replace(/<[^>]*>/g, '')).toContain('right after the line ready (match 2)');
  });

  it('counts in branches of the processor when that is how the moment was given', () => {
    expect(html(run(from({ branches: 1540 })))).toContain('1,540 processor branches after the save');
  });

  it('still says that it is a branch when its moment cannot be read', () => {
    expect(html(run({ run_id: 5 }))).toContain('A branch.');
  });

  it('says nothing for any other run', () => {
    expect(html(run())).toBe('');
  });
});
