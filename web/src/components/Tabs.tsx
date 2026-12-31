import { useLayoutEffect, useRef, type KeyboardEvent, type ReactNode } from 'react';
import './tabs.css';

export interface TabSpec {
  id: string;
  label: string;
  /** Shown after the label and read as part of the tab's name. */
  count?: number;
}

export interface TabsProps {
  /** Names the tab list for assistive technology. */
  label: string;
  /** Keeps the ids of this tab list distinct from any other on the page. */
  idPrefix: string;
  tabs: readonly TabSpec[];
  selected: string;
  onSelect: (id: string) => void;
  /** The selected tab's content. Only that panel is rendered, so a hidden panel does no work. */
  children: ReactNode;
}

/** Where an arrow, Home or End key leads from `index`, or undefined for any other key. */
export function targetIndex(key: string, index: number, count: number): number | undefined {
  if (key === 'ArrowRight') return (index + 1) % count;
  if (key === 'ArrowLeft') return (index - 1 + count) % count;
  if (key === 'Home') return 0;
  if (key === 'End') return count - 1;
  return undefined;
}

/**
 * Tabs by the WAI-ARIA tabs pattern with automatic activation: one tab is in the tab order, the arrow keys, Home and
 * End move selection and focus, and Tab goes on into the panel. The caller owns the selection (for example in the
 * address); this component only reports a choice through `onSelect`.
 */
export function Tabs({ label, idPrefix, tabs, selected, onSelect, children }: TabsProps) {
  const buttons = useRef(new Map<string, HTMLButtonElement>());
  const row = useRef<HTMLDivElement>(null);
  const order = tabs.map((t) => t.id).join();
  /** Where the row was left when the chosen tab was last brought into view. */
  const leftAt = useRef(0);
  // On a phone the row scrolls sideways. An address can open a tab that is past its edge, or a late answer can move it there.
  useLayoutEffect(() => {
    const el = row.current;
    if (el === null) return;
    const showChosen = () => {
      const tab = buttons.current.get(selected)?.getBoundingClientRect();
      if (tab === undefined) return;
      const box = el.getBoundingClientRect();
      if (tab.right > box.right) el.scrollLeft += tab.right - box.right;
      else if (tab.left < box.left) el.scrollLeft -= box.left - tab.left;
      leftAt.current = el.scrollLeft;
    };
    showChosen();
    if (typeof ResizeObserver === 'undefined') return;
    // A font that arrives late makes the tabs wider. A row that the reader has scrolled stays where it is.
    const sizes = new ResizeObserver(() => {
      if (el.scrollLeft === leftAt.current) showChosen();
    });
    sizes.observe(el);
    buttons.current.forEach((button) => sizes.observe(button));
    return () => sizes.disconnect();
  }, [selected, order]);
  const tabId = (id: string) => `${idPrefix}-tab-${id}`;

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const index = tabs.findIndex((t) => t.id === selected);
    const next = index < 0 ? undefined : targetIndex(event.key, index, tabs.length);
    if (next === undefined) return;
    event.preventDefault();
    const id = tabs[next].id;
    buttons.current.get(id)?.focus();
    onSelect(id);
  };

  return (
    <>
      <div ref={row} className="tabs" role="tablist" aria-label={label} onKeyDown={onKeyDown}>
        {tabs.map((t) => (
          <button
            key={t.id}
            ref={(el) => {
              if (el) buttons.current.set(t.id, el);
              else buttons.current.delete(t.id);
            }}
            type="button"
            role="tab"
            id={tabId(t.id)}
            aria-controls={`${idPrefix}-panel`}
            aria-selected={t.id === selected}
            tabIndex={t.id === selected ? 0 : -1}
            onClick={() => onSelect(t.id)}
          >
            {t.label}
            {t.count !== undefined && <span className="count"> {t.count.toLocaleString()}</span>}
          </button>
        ))}
      </div>
      <div role="tabpanel" id={`${idPrefix}-panel`} aria-labelledby={tabId(selected)} tabIndex={0}>
        {children}
      </div>
    </>
  );
}
