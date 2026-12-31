import { renderToString } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import { ReplayVerdict } from './ReplayVerdict';

describe('ReplayVerdict', () => {
  it('says "Failed again on replay" and what one replay does and does not show', () => {
    const html = renderToString(<ReplayVerdict replay={{ reproduced: true }} />);
    expect(html).toContain('Failed again on replay');
    expect(html).toContain('One replay is not a confirmation');
    expect(html).toContain('badge-bad');
  });

  it('says "Did not fail on replay" and does not claim the bug is fixed', () => {
    const html = renderToString(<ReplayVerdict replay={{ reproduced: false }} />);
    expect(html).toContain('Did not fail on replay');
    expect(html).toContain('One replay is not a confirmation');
    expect(html).not.toMatch(/no longer fails|has been fixed|now passes/i);
    expect(html).toContain('badge-idle');
    expect(html).not.toContain('badge-good');
  });

  it('keeps the caveat out of the verdict badge', () => {
    const html = renderToString(<ReplayVerdict replay={{ reproduced: true }} />);
    expect(html).toMatch(/<p><span class="badge badge-bad">Failed again on replay<\/span><\/p>/);
    expect(html).toMatch(/<p class="muted">[^<]*One replay is not a confirmation/);
  });

  it('never says "reproduced" or "still violated"', () => {
    for (const failedAgain of [true, false]) {
      expect(renderToString(<ReplayVerdict replay={{ reproduced: failedAgain }} />)).not.toMatch(/reproduc|still violated/i);
    }
  });

  it('says "No answer" with the reason, in the tone of a gap, for a replay that shows nothing', () => {
    const html = renderToString(<ReplayVerdict replay={{ reproduced: false, inconclusive: 'the start could not be made again\u202e' }} />);
    expect(html).toContain('No answer');
    expect(html).toContain('badge-gap');
    expect(html).toContain('the start could not be made again');
    expect(html).not.toContain('\u202e');
    expect(html).not.toContain('Did not fail');
  });
});
