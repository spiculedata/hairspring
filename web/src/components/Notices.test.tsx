import { renderToString } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import { LoadFailed, Loading, NotFound } from './Notices';

describe('Loading', () => {
  it('says what is loading', () => {
    expect(renderToString(<Loading what="run" />)).toContain('Loading run…');
    expect(renderToString(<Loading what="failure" />)).toContain('Loading failure…');
  });
  it('gives a page about one record a heading before the record is there', () => {
    expect(renderToString(<Loading what="run" title="Run" />)).toContain('<h1>Run</h1>');
    expect(renderToString(<Loading what="runs" />)).not.toContain('<h1');
  });
});

describe('NotFound', () => {
  it('says what was not found, why that may be, and where to go next', () => {
    const html = renderToString(<NotFound what="run" />);
    expect(html).toContain('This run does not exist');
    expect(html).toContain('may have been removed');
    expect(html).toMatch(/<a href="\/runs"[^>]*>[^<]*Runs/);
    expect(html).toContain('role="alert"');
  });
  it('says so for a page that does not exist, and to check the address', () => {
    const html = renderToString(<NotFound what="page" />);
    expect(html).toContain('There is no page at this address');
    expect(html).toContain('Check the address');
  });
});

describe('LoadFailed', () => {
  it('names what could not be loaded, shows the reason and says what to do, all inside the one announced alert', () => {
    const html = renderToString(<LoadFailed what="runs" message="HTTP 500" retries={false} />);
    expect(html.match(/role="alert"/g)).toHaveLength(1);
    const alert = html.slice(html.indexOf('role="alert"'));
    for (const part of ['Could not load runs', 'HTTP 500', 'Reload the page to try again']) expect(alert).toContain(part);
  });
  it('ends the reason with one full stop before it says what to do', () => {
    const text = (message: string) => renderToString(<LoadFailed what="runs" message={message} />).replace(/<[^>]*>/g, '');
    expect(text('the store is locked')).toContain('the store is locked. This page');
    expect(text('The store is locked.')).toContain('The store is locked. This page');
  });
  it('does not tell the reader to reload a page that tries again by itself', () => {
    const html = renderToString(<LoadFailed what="runs" message="HTTP 500" retries />);
    expect(html).toContain('This page tries again by itself');
    expect(html).not.toContain('Reload');
  });
});
