// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from 'vitest';
import { navigate } from './router';

describe('navigate', () => {
  afterEach(() => {
    vi.restoreAllMocks();
    window.history.replaceState({}, '', '/');
  });

  it('starts another page at its top', () => {
    const scroll = vi.spyOn(window, 'scrollTo').mockImplementation(() => undefined);
    navigate('/runs/run_1');
    expect(scroll).toHaveBeenCalledTimes(1);
  });

  it('stays where the reader is between the tabs of one run, which include its seeds', () => {
    navigate('/runs/run_1');
    const scroll = vi.spyOn(window, 'scrollTo').mockImplementation(() => undefined);
    navigate('/runs/run_1?tab=failures');
    navigate('/runs/run_1/seeds');
    navigate('/runs/run_1');
    expect(scroll).not.toHaveBeenCalled();
    navigate('/runs/run_1/seeds/7');
    expect(scroll).toHaveBeenCalledTimes(1);
  });
});
