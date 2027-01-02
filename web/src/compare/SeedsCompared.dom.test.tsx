// @vitest-environment happy-dom
import { cleanup, render } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import type { TrialRow } from '../trial/types';
import type { Side } from './compareModel';
import { seedRow } from '../seeds/fixtures';
import { SeedsCompared } from './SeedsCompared';

afterEach(cleanup);

describe('SeedsCompared', () => {
  it('gives the mark of a pass only to a trial that counts, as every other page does', () => {
    const rated = seedRow({ seed: '1', seq: 0 });
    const notRated = seedRow({ seed: '1', seq: 0, class: 'excluded', rated: false });
    const side = (t: TrialRow) => ({ rows: [t], complete: true }) satisfies Side<TrialRow>;
    const { container } = render(<SeedsCompared runA="run_a" runB="run_b" a={side(rated)} b={side(notRated)} />);
    const marks = [...container.querySelectorAll('td > span[aria-hidden="true"]')].map((m) => m.className);
    expect(marks).toEqual(['class-pass', 'class-excluded']);
  });

  it('says how to get two runs that can be compared, in place of a table of seeds that only one has', () => {
    const side = (seed: string) => ({ rows: [seedRow({ seed, seq: 0 })], complete: true }) satisfies Side<TrialRow>;
    const { container } = render(<SeedsCompared runA="run_a" runB="run_b" a={side('1')} b={side('2')} />);
    expect(container.textContent).toContain('no seed in common');
    expect(container.textContent).toContain('the same first seed');
    expect(container.querySelector('table')).toBeNull();
  });
});
