import { useEffect, useRef, type ChangeEvent, type MouseEvent } from 'react';
import { navigate } from '../router';
import type { NavItem } from './navItems';

function scrollToSection(id: string): void {
  const heading = document.getElementById(id);
  if (!heading) return;
  heading.scrollIntoView?.();
  heading.focus({ preventScroll: true });
}

/** Puts the section into the address, so that the link can be shared, and goes there. */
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
  /** The section the page was opened at, until it has gone there. */
  const waitingFor = useRef<string | undefined>(undefined);
  // Some sections come later than the page. A line in the address names a more exact place, and wins; so does a link followed since.
  useEffect(() => {
    const named = window.location.hash.slice(1);
    waitingFor.current ??= named;
    if (named !== waitingFor.current || !items.some((i) => i.id === named) || new URLSearchParams(window.location.search).has('line')) return;
    waitingFor.current = '';
    scrollToSection(named);
  }, [items.map((i) => i.id).join(' ')]);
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
