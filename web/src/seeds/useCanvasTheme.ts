import { useEffect, useState } from 'react';

/**
 * A number that changes when the colour theme does, by the switch or by the system. A canvas keeps the colours it was
 * drawn with, so it has to be drawn again; everything else follows the stylesheet by itself.
 */
export function useCanvasTheme(): number {
  const [version, setVersion] = useState(0);
  useEffect(() => {
    const changed = () => setVersion((v) => v + 1);
    const observer = new MutationObserver(changed);
    observer.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme'] });
    const media = window.matchMedia?.('(prefers-color-scheme: dark)');
    media?.addEventListener?.('change', changed);
    return () => {
      observer.disconnect();
      media?.removeEventListener?.('change', changed);
    };
  }, []);
  return version;
}
