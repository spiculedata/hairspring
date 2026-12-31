import { renderToString } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import { FailingNeighbours, failingNeighbours } from './FailingNeighbours';

describe('failingNeighbours', () => {
  it('finds the failing trials before and after this one, and never this one', () => {
    expect(failingNeighbours('vpvpv', 2)).toEqual({ previous: 0, next: 4 });
    expect(failingNeighbours('vpvpv', 1)).toEqual({ previous: 0, next: 2 });
  });

  it('has none at the ends', () => {
    expect(failingNeighbours('vv', 0)).toEqual({ previous: undefined, next: 1 });
    expect(failingNeighbours('vv', 1)).toEqual({ previous: 0, next: undefined });
  });

  it('does not count a trial with no clear result as failing', () => {
    expect(failingNeighbours('ixuve', 3)).toEqual({ previous: undefined, next: undefined });
  });
});

describe('FailingNeighbours', () => {
  it('links to both, and draws nothing where there is no other failing trial', () => {
    const html = renderToString(<FailingNeighbours runId="run_1" codes="vpvpv" seq={2} />);
    expect(html).toContain('href="/runs/run_1/trials/0"');
    expect(html).toContain('href="/runs/run_1/trials/4"');
    expect(renderToString(<FailingNeighbours runId="run_1" codes="ppv" seq={2} />)).toBe('');
  });
});
