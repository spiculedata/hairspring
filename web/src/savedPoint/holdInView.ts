const HOLD_MS = 8000;
const OF_THE_READER = ['wheel', 'pointerdown', 'keydown', 'touchstart'] as const;

/**
 * Brings `field` into view and keeps it there while what is above it still loads and pushes it down. It lets go at the first
 * thing the reader does, and after some seconds. Returns what ends it.
 */
export function holdInView(field: HTMLElement): () => void {
  const show = () => field.scrollIntoView?.({ block: 'center' });
  show();
  if (typeof ResizeObserver === 'undefined') return () => undefined;
  const watch = new ResizeObserver(show);
  const stop = () => {
    watch.disconnect();
    clearTimeout(timer);
    OF_THE_READER.forEach((e) => window.removeEventListener(e, stop));
  };
  const timer = setTimeout(stop, HOLD_MS);
  OF_THE_READER.forEach((e) => window.addEventListener(e, stop, { passive: true }));
  watch.observe(document.body);
  return stop;
}
