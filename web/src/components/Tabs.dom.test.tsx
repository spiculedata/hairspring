// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { Tabs, type TabSpec } from './Tabs';

const TABS: readonly TabSpec[] = [
  { id: 'one', label: 'One' },
  { id: 'two', label: 'Two', count: 3 },
  { id: 'three', label: 'Three' },
];

function Harness({ onSelect }: { onSelect?: (id: string) => void }) {
  const [selected, setSelected] = useState('one');
  return (
    <Tabs
      label="Sections"
      idPrefix="t"
      tabs={TABS}
      selected={selected}
      onSelect={(id) => {
        onSelect?.(id);
        setSelected(id);
      }}
    >
      <p>panel for {selected}</p>
    </Tabs>
  );
}

const tab = (name: RegExp) => screen.getByRole('tab', { name });

describe('Tabs', () => {
  afterEach(cleanup);

  it('exposes a tablist with one selected tab and a labelled panel', () => {
    render(<Harness />);
    expect(screen.getByRole('tablist', { name: 'Sections' })).toBeTruthy();
    expect(screen.getAllByRole('tab')).toHaveLength(3);
    expect(tab(/^One/).getAttribute('aria-selected')).toBe('true');
    expect(tab(/^Two/).getAttribute('aria-selected')).toBe('false');
    const panel = screen.getByRole('tabpanel');
    expect(panel.getAttribute('aria-labelledby')).toBe(tab(/^One/).id);
    expect(tab(/^One/).getAttribute('aria-controls')).toBe(panel.id);
    expect(panel.textContent).toContain('panel for one');
  });

  it('puts only the selected tab in the tab order', () => {
    render(<Harness />);
    expect(tab(/^One/).tabIndex).toBe(0);
    expect(tab(/^Two/).tabIndex).toBe(-1);
    expect(tab(/^Three/).tabIndex).toBe(-1);
  });

  it('shows a count in the tab name', () => {
    render(<Harness />);
    expect(screen.getByRole('tab', { name: 'Two 3' })).toBeTruthy();
  });

  it('selects on click', () => {
    const onSelect = vi.fn();
    render(<Harness onSelect={onSelect} />);
    fireEvent.click(tab(/^Three/));
    expect(onSelect).toHaveBeenCalledWith('three');
    expect(screen.getByRole('tabpanel').textContent).toContain('panel for three');
  });

  it('moves selection and focus with the arrow keys, wrapping at both ends', () => {
    render(<Harness />);
    fireEvent.keyDown(tab(/^One/), { key: 'ArrowRight' });
    expect(tab(/^Two/).getAttribute('aria-selected')).toBe('true');
    expect(document.activeElement).toBe(tab(/^Two/));
    expect(tab(/^Two/).tabIndex).toBe(0);
    expect(tab(/^One/).tabIndex).toBe(-1);
    fireEvent.keyDown(tab(/^Two/), { key: 'ArrowLeft' });
    fireEvent.keyDown(tab(/^One/), { key: 'ArrowLeft' });
    expect(document.activeElement).toBe(tab(/^Three/));
    fireEvent.keyDown(tab(/^Three/), { key: 'ArrowRight' });
    expect(document.activeElement).toBe(tab(/^One/));
  });

  it('goes to the first and last tab with Home and End', () => {
    render(<Harness />);
    fireEvent.keyDown(tab(/^One/), { key: 'End' });
    expect(document.activeElement).toBe(tab(/^Three/));
    expect(screen.getByRole('tabpanel').textContent).toContain('panel for three');
    fireEvent.keyDown(tab(/^Three/), { key: 'Home' });
    expect(document.activeElement).toBe(tab(/^One/));
  });

  it('ignores other keys', () => {
    const onSelect = vi.fn();
    render(<Harness onSelect={onSelect} />);
    fireEvent.keyDown(tab(/^One/), { key: 'a' });
    fireEvent.keyDown(tab(/^One/), { key: 'ArrowDown' });
    expect(onSelect).not.toHaveBeenCalled();
  });

  it('makes the panel reachable by keyboard', () => {
    render(<Harness />);
    expect(screen.getByRole('tabpanel').tabIndex).toBe(0);
  });

  it('scrolls its own row, not the page, until the chosen tab is in view', () => {
    const rect = (left: number, right: number) => ({ left, right }) as DOMRect;
    vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(function (this: Element) {
      if (this.getAttribute('role') === 'tablist') return rect(0, 300);
      return /^Three/.test(this.textContent ?? '') ? rect(280, 380) : rect(10, 90);
    });
    const page = vi.spyOn(Element.prototype, 'scrollIntoView').mockImplementation(() => undefined);
    render(<Harness />);
    const row = screen.getByRole('tablist');
    expect(row.scrollLeft).toBe(0);
    fireEvent.click(tab(/^Three/));
    expect(row.scrollLeft).toBe(80);
    expect(page).not.toHaveBeenCalled();
    vi.restoreAllMocks();
  });

  it('brings the chosen tab back into view when the tabs change their order', () => {
    const rect = (left: number, right: number) => ({ left, right }) as DOMRect;
    // Each tab is 100 wide, in the order drawn; the row shows 150.
    vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(function (this: Element) {
      if (this.getAttribute('role') === 'tablist') return rect(0, 150);
      const place = [...(this.parentElement?.children ?? [])].indexOf(this);
      const moved = this.parentElement?.scrollLeft ?? 0;
      return rect(place * 100 - moved, place * 100 + 100 - moved);
    });
    const draw = (tabs: readonly TabSpec[]) => (
      <Tabs label="Sections" idPrefix="t" tabs={tabs} selected="one" onSelect={() => undefined}>
        <p>panel</p>
      </Tabs>
    );
    const { rerender } = render(draw(TABS));
    const row = screen.getByRole('tablist');
    expect(row.scrollLeft).toBe(0);
    rerender(draw([TABS[2], TABS[1], TABS[0]]));
    expect(row.scrollLeft).toBe(150);
    // A count that changes is no reason to move a row the reader has scrolled.
    row.scrollLeft = 20;
    rerender(draw([TABS[2], { ...TABS[1], count: 4 }, TABS[0]]));
    expect(row.scrollLeft).toBe(20);
    vi.restoreAllMocks();
  });

  describe('when a tab changes its size after it is drawn, as when the font arrives late', () => {
    let resized: () => void = () => undefined;
    const watched = new Set<Element>();
    let width = 100;
    const setUp = () => {
      width = 100;
      watched.clear();
      vi.stubGlobal(
        'ResizeObserver',
        class {
          constructor(callback: () => void) {
            resized = callback;
          }
          observe = (el: Element) => watched.add(el);
          disconnect = () => watched.clear();
        },
      );
      const rect = (left: number, right: number) => ({ left, right }) as DOMRect;
      vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(function (this: Element) {
        if (this.getAttribute('role') === 'tablist') return rect(0, 150);
        const place = [...(this.parentElement?.children ?? [])].indexOf(this);
        const moved = this.parentElement?.scrollLeft ?? 0;
        return rect(place * width - moved, (place + 1) * width - moved);
      });
      const drawn = render(
        <Tabs label="Sections" idPrefix="t" tabs={TABS} selected="three" onSelect={() => undefined}>
          <p>panel</p>
        </Tabs>,
      );
      return { ...drawn, row: screen.getByRole('tablist') };
    };
    afterEach(() => {
      vi.restoreAllMocks();
      vi.unstubAllGlobals();
    });

    it('keeps the chosen tab in view', () => {
      const { row, unmount } = setUp();
      expect(row.scrollLeft).toBe(150);
      expect([...watched]).toEqual(expect.arrayContaining([row, ...screen.getAllByRole('tab')]));
      width = 105;
      resized();
      expect(row.scrollLeft).toBe(165);
      unmount();
      expect(watched.size).toBe(0);
    });

    it('leaves a row that the reader has scrolled where it is', () => {
      const { row } = setUp();
      row.scrollLeft = 20;
      width = 105;
      resized();
      expect(row.scrollLeft).toBe(20);
    });
  });
});
