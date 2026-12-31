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
});
