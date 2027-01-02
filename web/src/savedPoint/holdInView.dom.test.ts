// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from 'vitest';
import { holdInView } from './holdInView';

/** The observers made, so that a test can say that the page has grown. */
const grown: (() => void)[] = [];
class FakeObserver {
  constructor(private readonly fn: () => void) {
    grown.push(() => this.fn?.());
  }
  observe(): void {}
  disconnect(): void {
    grown.length = 0;
  }
}

describe('holdInView', () => {
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
    grown.length = 0;
    document.body.innerHTML = '';
  });

  function held() {
    vi.useFakeTimers();
    vi.stubGlobal('ResizeObserver', FakeObserver);
    document.body.innerHTML = '<input>';
    const field = document.querySelector('input') as HTMLInputElement;
    field.scrollIntoView = vi.fn();
    const stop = holdInView(field);
    return { field, stop, times: () => vi.mocked(field.scrollIntoView).mock.calls.length };
  }

  it('shows the field again when the page above it grows', () => {
    const { times } = held();
    expect(times()).toBe(1);
    grown.forEach((g) => g());
    expect(times()).toBe(2);
  });

  it.each(['wheel', 'pointerdown', 'keydown', 'touchstart'])('lets go at the first %s of the reader', (what) => {
    held();
    window.dispatchEvent(new Event(what));
    expect(grown).toHaveLength(0);
  });

  it('lets go after some seconds, and when the page is left', () => {
    held();
    vi.advanceTimersByTime(10_000);
    expect(grown).toHaveLength(0);
    held().stop();
    expect(grown).toHaveLength(0);
  });
});
