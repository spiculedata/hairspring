// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { TrialNav } from './TrialNav';

afterEach(() => {
  cleanup();
  window.history.replaceState({}, '', '/');
});

const items = [
  { id: 'schedule-title', label: 'Schedule' },
  { id: 'output-title', label: 'Output' },
];

function mountWithHeadings() {
  render(
    <>
      <TrialNav items={items} />
      <h2 id="schedule-title" tabIndex={-1}>Schedule</h2>
      <h2 id="output-title" tabIndex={-1}>Output</h2>
    </>,
  );
  const target = document.getElementById('output-title') as HTMLElement;
  target.scrollIntoView = vi.fn();
  return target;
}

describe('TrialNav', () => {
  it('scrolls to the section and moves focus to its heading when its link is followed, and the address names it', () => {
    const target = mountWithHeadings();
    fireEvent.click(screen.getByRole('link', { name: 'Output' }));
    expect(target.scrollIntoView).toHaveBeenCalled();
    expect(document.activeElement).toBe(target);
    expect(window.location.hash).toBe('#output-title');
  });

  it('goes to the section that the address names when the page opens', () => {
    window.history.replaceState({}, '', '/runs/run_1/trials/2?stream=stdout#output-title');
    const target = mountWithHeadings();
    expect(document.activeElement).toBe(target);
  });

  const named = (fragment: string) => window.history.replaceState({}, '', `/runs/run_1/trials/2#${fragment}`);
  const late = (id: string) => (
    <>
      <TrialNav items={[...items, { id, label: 'Late' }]} />
      <h2 id={id} tabIndex={-1}>Late</h2>
    </>
  );

  it('goes to a section that is drawn later than the page, once', () => {
    named('confirmation-heading');
    const view = render(<TrialNav items={items} />);
    view.rerender(late('confirmation-heading'));
    expect(document.activeElement?.id).toBe('confirmation-heading');
    (document.activeElement as HTMLElement).blur();
    view.rerender(late('confirmation-heading'));
    expect(document.activeElement).toBe(document.body);
  });

  it('does not take a reader away who has begun to do something else', () => {
    named('checks-heading');
    const view = render(<TrialNav items={items} />);
    fireEvent.wheel(window);
    view.rerender(late('checks-heading'));
    expect(document.activeElement).toBe(document.body);
  });

  it('opens a closed part for an old link into it', () => {
    named('threads-title');
    const { container } = render(
      <>
        <TrialNav items={items} />
        <details>
          <summary>More</summary>
          <h2 id="threads-title" tabIndex={-1}>Threads</h2>
        </details>
      </>,
    );
    expect(container.querySelector('details')?.open).toBe(true);
  });

  it('goes to a section that comes later than the page, once', () => {
    window.history.replaceState({}, '', '/runs/run_1/trials/2#output-title');
    const heading = <h2 id="output-title" tabIndex={-1}>Output</h2>;
    const { rerender } = render(<><TrialNav items={items.slice(0, 1)} />{heading}</>);
    expect(document.activeElement).toBe(document.body);
    rerender(<><TrialNav items={items} />{heading}</>);
    const target = document.getElementById('output-title') as HTMLElement;
    expect(document.activeElement).toBe(target);
    target.blur();
    rerender(<><TrialNav items={[...items]} />{heading}</>);
    expect(document.activeElement).toBe(document.body);
  });

  it('does not go back to a section when another comes later', () => {
    const headings = <><h2 id="schedule-title" tabIndex={-1}>Schedule</h2><h2 id="output-title" tabIndex={-1}>Output</h2></>;
    const { rerender } = render(<><TrialNav items={items.slice(0, 1)} />{headings}</>);
    fireEvent.click(screen.getByRole('link', { name: 'Schedule' }));
    (document.activeElement as HTMLElement).blur();
    rerender(<><TrialNav items={items} />{headings}</>);
    expect(document.activeElement).toBe(document.body);
  });

  it('leaves the place to the line that the address names', () => {
    window.history.replaceState({}, '', '/runs/run_1/trials/2?line=3#output-title');
    mountWithHeadings();
    expect(document.activeElement).toBe(document.body);
  });

  it('makes one place in the history of a section, however often it is pressed', () => {
    mountWithHeadings();
    const before = window.history.length;
    for (let i = 0; i < 3; i += 1) fireEvent.click(screen.getByRole('link', { name: 'Output' }));
    expect(window.history.length).toBe(before + 1);
  });

  it('goes nowhere for a fragment that is no section', () => {
    window.history.replaceState({}, '', '/runs/run_1/trials/2#main');
    mountWithHeadings();
    expect(document.activeElement).toBe(document.body);
  });

  it('moves focus to the heading when the select is used', () => {
    const target = mountWithHeadings();
    fireEvent.change(screen.getByLabelText('Jump to section'), { target: { value: 'output-title' } });
    expect(document.activeElement).toBe(target);
  });
});
