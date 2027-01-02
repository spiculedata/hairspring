// @vitest-environment happy-dom
import { cleanup, render } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { trialRow } from './fixtures';
import { TrialActions } from './TrialActions';

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const mount = (failureId?: string | null, over: Parameters<typeof trialRow>[0] = {}) =>
  render(<TrialActions runId="run_0123456789abcdef" trial={trialRow(over)} failureId={failureId} context={undefined} />).container;
const links = (c: HTMLElement) => [...c.querySelectorAll('a')].map((a) => [a.textContent, a.getAttribute('href')]);

describe('TrialActions', () => {
  it('offers copy link and copy summary', () => {
    expect([...mount().querySelectorAll('button')].map((b) => b.textContent)).toEqual(['Copy link', 'Copy summary']);
  });

  it('leads to the failure of this very trial, and asks for no other of the run', () => {
    const fetched = vi.fn();
    vi.stubGlobal('fetch', fetched);
    expect(links(mount('fail_4e25883179ff738d'))).toEqual([['Open its stored failure', '/failures/fail_4e25883179ff738d']]);
    expect(fetched).not.toHaveBeenCalled();
  });

  it('says that none is stored for a trial that failed, and links to none', () => {
    const c = mount(null);
    expect(links(c)).toEqual([]);
    expect(c.textContent).toContain('The server names no stored failure for this trial');
  });

  it('says nothing of a stored failure for a trial that did not fail, and for a server that does not say', () => {
    for (const c of [mount(null, { verdict: 'pass', class: 'pass' }), mount(undefined)]) {
      expect(links(c)).toEqual([]);
      expect(c.textContent).not.toContain('stored');
    }
  });

  it('does not link to a failure id that is not a plain id', () => {
    expect(links(mount('../x'))).toEqual([]);
  });
});
