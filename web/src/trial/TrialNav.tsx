import { createContext, useContext, useEffect, useRef, type ChangeEvent, type MouseEvent, type RefObject } from 'react';
import { navigate } from '../router';
import { sectionFor, type NavItem } from './navItems';

const READER_MOVES = ['wheel', 'touchstart', 'pointerdown', 'keydown', 'click'] as const;

function scrollToSection(id: string): void {
  const heading = document.getElementById(id);
  if (!heading) return;
  // A section can be in a part that is closed.
  const closed = heading.closest('details');
  if (closed !== null) closed.open = true;
  heading.scrollIntoView?.();
  heading.focus({ preventScroll: true });
}

/** True once the page has gone to the section that the address names, or the reader has begun to do something else. */
type IsOver = RefObject<boolean>;
/** Kept above a part of the page that is drawn anew, so that the new drawing does not take the reader back. */
export const NamedSectionContext = createContext<IsOver | undefined>(undefined);

export function useIsOver(): IsOver {
  const isOver = useRef(false);
  useEffect(() => {
    const stop = () => {
      isOver.current = true;
    };
    for (const name of READER_MOVES) window.addEventListener(name, stop, { once: true, passive: true });
    return () => {
      for (const name of READER_MOVES) window.removeEventListener(name, stop);
    };
  }, []);
  return isOver;
}

/** Goes to the section that the address names, once. A part of the page can come later than the rest, so it is looked for at each drawing. */
function useNamedSection(items: readonly NavItem[]): void {
  const own = useIsOver();
  const isOver = useContext(NamedSectionContext) ?? own;
  useEffect(() => {
    // A line in the address names a more exact place, and wins.
    if (isOver.current || new URLSearchParams(window.location.search).has('line')) return;
    const wanted = sectionFor(window.location.hash.slice(1), items);
    if (wanted === undefined || document.getElementById(wanted) === null) return;
    isOver.current = true;
    scrollToSection(wanted);
  });
}

/** Puts the section into the address, and goes there. A line that the address names stays in it, and is where that address opens. */
function open(id: string): void {
  // The same section again is no new place for Back to return to.
  if (window.location.hash !== `#${id}`) navigate(`${window.location.pathname}${window.location.search}#${id}`);
  scrollToSection(id);
}

function jump(e: ChangeEvent<HTMLSelectElement>): void {
  open(e.target.value);
}

function follow(e: MouseEvent, id: string): void {
  if (e.metaKey || e.ctrlKey || e.shiftKey || e.button !== 0) return;
  e.preventDefault();
  open(id);
}

/**
 * Jumps to the sections of the page: a list on wide screens and a select on phones, where a list would fill the screen.
 * An address that names a section opens the page there.
 */
export function TrialNav({ items }: { items: readonly NavItem[] }) {
  useNamedSection(items);
  return (
    <nav className="trial-nav" aria-label="On this page">
      <ul className="trial-nav-list">
        {items.map((i) => (
          <li key={i.id}>
            <a href={`#${i.id}`} onClick={(e) => follow(e, i.id)}>
              {i.label}
            </a>
          </li>
        ))}
      </ul>
      <select className="trial-nav-select" aria-label="Jump to section" value="" onChange={jump}>
        <option value="" disabled>
          Jump to section
        </option>
        {items.map((i) => (
          <option key={i.id} value={i.id}>
            {i.label}
          </option>
        ))}
      </select>
    </nav>
  );
}
