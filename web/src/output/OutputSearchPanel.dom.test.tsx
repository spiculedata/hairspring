// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { CH } from '../guest/chars';
import { hit, hitsPage, read, seedsPage, trial } from './fixtures';
import { OutputSearchPanel } from './OutputSearchPanel';

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  window.history.replaceState({}, '', '/');
});

type Answer = (url: string, call: number) => Response;
const json = (body: unknown, status = 200, headers: Record<string, string> = {}) => new Response(JSON.stringify(body), { status, headers });

function serve(answers: { seeds?: Answer; search?: Answer }) {
  const calls: string[] = [];
  vi.stubGlobal(
    'fetch',
    vi.fn(async (input: string) => {
      const url = String(input);
      const end = url.includes('/output/seeds') ? 'seeds' : 'search';
      calls.push(url);
      const n = calls.filter((c) => c.includes(`/output/${end}`)).length;
      return answers[end]?.(url, n) ?? json(end === 'seeds' ? seedsPage() : hitsPage());
    }),
  );
  return calls;
}

function mount(search: string) {
  window.history.replaceState({}, '', `/runs/run_1${search}`);
  return render(<OutputSearchPanel runId="run_1" />);
}

describe('OutputSearchPanel', () => {
  it('asks nothing until there is a text, then puts the search in the address', async () => {
    const calls = serve({});
    mount('?tab=output');
    expect(calls).toEqual([]);
    expect((screen.getByRole('button', { name: 'Search' }) as HTMLButtonElement).disabled).toBe(true);
    fireEvent.change(screen.getByLabelText('Text in a line'), { target: { value: 'lost' } });
    fireEvent.change(screen.getByLabelText('Trials'), { target: { value: 'violation' } });
    fireEvent.click(screen.getByLabelText('Ignore case'));
    fireEvent.submit(screen.getByRole('search'));
    expect(window.location.search).toBe('?tab=output&q=lost&case=ignore&verdict=violation');
    await screen.findByText('1 of 3 failed trials have the text.');
    await screen.findByText('1 matching line');
    expect(calls).toHaveLength(2);
    expect(calls.every((c) => c.includes('q=lost') && c.includes('ignore_case=true') && c.includes('verdict=violation'))).toBe(true);
  });

  it('links each line and seed to its place in the output, and says what could not be read', async () => {
    serve({});
    mount('?tab=output&q=lost');
    const line = await screen.findByRole('link', { name: 'Seed 11, trial 1, stdout line 2' });
    expect(line.getAttribute('href')).toBe('/runs/run_1/trials/1?stream=stdout&line=2');
    expect(screen.getByRole('link', { name: 'Seed 11' }).getAttribute('href')).toBe('/runs/run_1/trials/1?stream=stdout&line=2');
    expect(screen.getByText('1 trial: kept no output.')).toBeTruthy();
    expect(screen.getByText('(no output was kept)')).toBeTruthy();
    const rows = screen.getAllByRole('row').map((r) => [...r.children].map((c) => c.textContent));
    expect(rows).toEqual([
      ['Trials', 'Has the text', 'Does not have it', 'Cannot tell'],
      ['Failed', '1', '0', '0'],
      ['Did not fail', '0', '1', '1'],
      ['Other', '0', '0', '0'],
    ]);
  });

  it('follows the pages to the end of the run before it answers, and does not look for lines no trial has', async () => {
    const page = (next: string | null) => json(seedsPage({ trials: [trial()], read: read({ trials: 1, searched: 1, not_kept: 0 }), unread: null, next_cursor: next }));
    const calls = serve({ seeds: (_, n) => page(n < 3 ? String(n) : null) });
    mount('?tab=output&q=zzz');
    await screen.findByText('No trial has the text. All output of 3 trials was read.');
    expect(calls.map((c) => new URL(c, 'http://x').searchParams.get('cursor'))).toEqual([null, '1', '2']);
  });

  it('loads more lines from where the list ended', async () => {
    const calls = serve({
      search: (url) => (url.includes('cursor=1-0-2') ? json(hitsPage({ hits: [hit({ line: 9 })] })) : json(hitsPage({ next_cursor: url.includes('cursor=') ? '1-0-2' : '1-0-1', hits: url.includes('cursor=') ? [] : [hit()] }))),
    });
    mount('?tab=output&q=lost');
    await screen.findByRole('link', { name: /stdout line 9/ });
    expect(screen.queryByRole('button', { name: 'Load more lines' })).toBeNull();
    expect(calls.filter((c) => c.includes('/output/search'))).toHaveLength(3);
  });

  it('keeps the keyboard where it was through a search, and fills the form in again on Back', async () => {
    serve({});
    mount('?tab=output&q=old');
    const text = screen.getByLabelText('Text in a line') as HTMLInputElement;
    const button = screen.getByRole('button', { name: 'Search' });
    fireEvent.change(text, { target: { value: 'new' } });
    button.focus();
    fireEvent.click(button);
    await screen.findByText('1 of 3 trials have the text.');
    expect(window.location.search).toContain('q=new');
    expect(document.activeElement).toBe(button);
    expect(screen.getByLabelText('Text in a line')).toBe(text);
    act(() => {
      window.history.replaceState({}, '', '/runs/run_1?tab=output&q=old');
      window.dispatchEvent(new PopStateEvent('popstate'));
    });
    expect(text.value).toBe('old');
  });

  it('says so when trials have the text but their lines were not reached, and can go on', async () => {
    const calls = serve({ search: (_, n) => json(n <= 40 ? hitsPage({ hits: [], next_cursor: String(n) }) : hitsPage()) });
    mount('?tab=output&q=lost');
    await screen.findByText(/stopped before it reached them/);
    expect(calls.filter((c) => c.includes('/output/search'))).toHaveLength(40);
    fireEvent.click(screen.getByRole('button', { name: 'Search the rest' }));
    await screen.findByText('1 matching line');
    expect(screen.queryByText(/stopped before it reached them/)).toBeNull();
  });

  it('waits and asks again when the server is busy', async () => {
    const calls = serve({ seeds: (_, n) => (n === 1 ? json({ error: 'busy' }, 429, { 'Retry-After': '0' }) : json(seedsPage())) });
    mount('?tab=output&q=lost');
    await screen.findByText('1 of 3 trials have the text.');
    expect(calls.filter((c) => c.includes('/output/seeds'))).toHaveLength(2);
  });

  it('keeps what it has when a request fails, never calls that an answer for the run, and can go on', async () => {
    const part = seedsPage({ next_cursor: '2', trials: [trial()], read: read({ trials: 1, searched: 1, not_kept: 0 }) });
    serve({ seeds: (_, n) => (n === 1 ? json(part) : n === 2 ? json({ error: 'the store is away' }, 500) : json(seedsPage())) });
    mount('?tab=output&q=lost');
    expect((await screen.findByRole('alert')).textContent).toContain('the store is away');
    expect(screen.getByRole('status').textContent).toMatch(/stopped after 1 trial, before the end/);
    fireEvent.click(screen.getByRole('button', { name: 'Search the rest' }));
    await screen.findByText('1 of 4 trials have the text.');
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('shows hostile output as text only', async () => {
    const evil = `<img src=x onerror=alert(1)>${CH.ESC}[31m${CH.RLO}`;
    serve({ search: () => json(hitsPage({ hits: [hit({}, { before: evil, after: evil, context_before: [{ line: 1, text: evil, cut: true }] })] })) });
    const { container } = mount('?tab=output&q=lost');
    await screen.findByText('1 matching line');
    expect(container.querySelector('img')).toBeNull();
    expect(container.textContent).toContain('<img src=x onerror=alert(1)>\\u{1B}[31m\\u{202E}');
    expect(container.innerHTML).not.toContain(CH.ESC);
  });

  it('says which service a line is from and links to it, with a hostile name as text', async () => {
    const name = `<b>db</b>${CH.ESC}`;
    serve({
      search: () => json(hitsPage({ hits: [hit({ service: 2 }, { service: name }), hit()] })),
      seeds: () => json(seedsPage({ trials: [trial({ seq: 1, seed: '11', text: 'present', lines: 1, first: { service: 2, stream: 'stdout', line: 2 } })] })),
    });
    const { container } = mount('?tab=output&q=lost');
    await screen.findByText('2 matching lines');
    const links = screen.getAllByRole('link', { name: /stdout line 2/ }).map((a) => a.getAttribute('href'));
    expect(links).toEqual(['/runs/run_1/trials/1?stream=stdout&line=2&service=2', '/runs/run_1/trials/1?stream=stdout&line=2']);
    expect(screen.getByRole('link', { name: 'Seed 11' }).getAttribute('href')).toContain('service=2');
    expect(container.textContent).toContain('service <b>db</b>\\u{1B}');
    expect(container.querySelector('b')).toBeNull();
  });

  it('drops an answer to a search the reader has left', async () => {
    let release: (r: Response) => void = () => undefined;
    const slow = new Promise<Response>((r) => {
      release = r;
    });
    vi.stubGlobal('fetch', vi.fn((url: string) => (String(url).includes('q=old') ? slow : Promise.resolve(json(String(url).includes('/seeds') ? seedsPage() : hitsPage())))));
    mount('?tab=output&q=old');
    fireEvent.change(screen.getByLabelText('Text in a line'), { target: { value: 'new' } });
    fireEvent.submit(screen.getByRole('search'));
    await screen.findByText('1 of 3 trials have the text.');
    await act(async () => release(json(seedsPage({ trials: [], read: read({ trials: 0, searched: 0, not_kept: 0 }) }))));
    await waitFor(() => expect(screen.getByRole('status').textContent).toBe('1 of 3 trials have the text.'));
  });
});
