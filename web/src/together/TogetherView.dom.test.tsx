// @vitest-environment happy-dom
import axe from 'axe-core';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { CH } from '../guest/chars';
import { assertTextOnly, CORPUS } from '../guest/hostile';
import { branch, points } from '../savedPoint/branchFixtures';
import { events } from '../timeline/fixtures';
import { detail } from '../trial/fixtures';
import { TrialPage } from '../trial/TrialPage';
import type { TrialDetailResponse } from '../trial/types';
import { TogetherView } from './TogetherView';

const NO_CUT = { stdout: 0, stderr: 0 };
const TEXTS: Record<string, string> = {
  '/output/stdout': 'paid\ntotal is wrong\n',
  '/output/stderr': 'slow\n',
  '/output/stdout?service=1': `idle\nrow${CH.ESC}\nup\n`,
};
const ORDER = [2, 1, -1, 1, 0, 1, 2, 1, 1, 1, -1, 2, 2, 1, 0, 1];

function shop(over: Partial<TrialDetailResponse> = {}): TrialDetailResponse {
  const base = detail();
  const happened = events([
    [0, 'start', 'check'],
    [1200, 'stop', 'db', { fault: 1, detail: 'on:1' }],
    [1300, 'start', 'db', { fault: 1, detail: 'off:1' }],
  ]);
  return {
    ...base,
    trial: { ...base.trial, exit_code: 1 },
    guest: { ...base.guest, events: happened },
    output_services: [{ service: 1, guest: { name: 'db' }, output_streams: ['stdout', 'stderr'], output_omitted_bytes: NO_CUT }],
    output_order: ORDER,
    ...over,
  };
}

function serve(body: TrialDetailResponse, { texts = TEXTS, at = points([]) as unknown }: { texts?: Record<string, string>; at?: unknown } = {}) {
  const asked: string[] = [];
  vi.stubGlobal(
    'fetch',
    vi.fn(async (input: string) => {
      const url = String(input);
      const output = url.indexOf('/output/');
      if (output >= 0) {
        asked.push(url.slice(output));
        const text = texts[url.slice(output)];
        return text === undefined ? new Response('{"error":"the store is away"}', { status: 500 }) : new Response(text);
      }
      if (url.endsWith('/points') && at !== undefined) return new Response(JSON.stringify(at));
      return /\/trials\/\d+$/.test(url) ? new Response(JSON.stringify(body)) : new Response('{"error":"not found"}', { status: 404 });
    }),
  );
  return asked;
}

function mount(search = '') {
  window.history.replaceState({}, '', `/runs/run_0123/trials/16${search}`);
  return render(<TrialPage runId="run_0123" seq={16} />);
}

const list = () => screen.findByRole('region', { name: 'Output of all services with the events of the trial' });
/** Each row as it reads, without the numbers of the lines. */
const read = (box: HTMLElement) =>
  [...box.querySelectorAll('.tg-by, .tg-line, .tg-event, .tg-moment')].map((e) => {
    const copy = e.cloneNode(true) as HTMLElement;
    copy.querySelectorAll('.ln').forEach((n) => n.remove());
    return [...copy.childNodes].map((n) => n.textContent).join(' ');
  });

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  window.history.replaceState({}, '', '/');
});

describe('the output of all services of a trial', () => {
  it('is one list with the events between the lines, and says what is not known of the order', async () => {
    const asked = serve(shop());
    mount();
    expect(read(await list())).toEqual([
      'Written before the test started.',
      'db idle',
      '0.000 s check: Started',
      'Written before 1.200 s. Which service wrote first is not certain.',
      'check paid',
      'db row\\u{1B}',
      'check stderr slow',
      '1.200 s db: Stopped. Fault 1 begins',
      '1.300 s db: Started. Fault 1 ends',
      'Written before the trial ended. Which service wrote first is not certain.',
      'db up',
      'check total is wrong',
      'Test service ended with exit code 1',
    ]);
    expect(screen.getByText(/each line was written before the machine noted any event below it/)).toBeTruthy();
    expect(screen.queryByText(/Output lines have no time of their own/)).toBeNull();
    // A stream with no line in the order is empty: it is not asked for.
    expect(asked.sort()).toEqual(Object.keys(TEXTS).sort());
  });

  it('can be held to one service, one stream and one text', async () => {
    serve(shop());
    mount();
    const box = await list();
    const service = screen.getByLabelText('Service') as HTMLSelectElement;
    expect([...service.options].map((o) => o.textContent)).toEqual(['All services', 'check (test service)', 'db']);
    fireEvent.change(service, { target: { value: '1' } });
    expect(box.querySelectorAll('.tg-line')).toHaveLength(3);
    expect(box.textContent).not.toContain('not certain');
    expect(screen.getByRole('button', { name: 'Download stdout' })).toBeTruthy();
    fireEvent.change(service, { target: { value: '' } });
    fireEvent.change(screen.getByLabelText('Stream'), { target: { value: 'stderr' } });
    expect(box.querySelectorAll('.tg-line')).toHaveLength(1);
    fireEvent.change(screen.getByLabelText('Stream'), { target: { value: '' } });
    fireEvent.change(screen.getByLabelText('Find in output'), { target: { value: 'UP' } });
    expect(screen.getByText('1 matching line')).toBeTruthy();
    expect(box.querySelectorAll('.out-hit')).toHaveLength(1);
    fireEvent.click(screen.getByLabelText('Only matching lines'));
    expect(box.querySelectorAll('.tg-line')).toHaveLength(1);
    expect(box.querySelectorAll('.tg-event').length).toBeGreaterThan(2);
  });

  it('opens at the line an address names, and says when there is none', async () => {
    serve(shop());
    mount('?stream=stdout&line=3&service=1');
    await list();
    expect(document.querySelector('[aria-current="location"]')?.textContent).toContain('up');
    cleanup();
    mount('?stream=stderr&line=9');
    await list();
    const alert = () => screen.getByRole('alert').textContent;
    expect(alert()).toBe('check stderr has no line 9 in the kept output.');
    cleanup();
    mount('?stream=stderr&line=1&service=7');
    await list();
    expect(alert()).toBe('The address names a service that this trial does not have.');
  });

  it('has the moments from which other seeds were run, after their line', async () => {
    const here = branch({ run_id: 'run_b', from_run: 'run_0123', trial: 16, line: 'check: paid', point: 'p', violations: 2 });
    serve(shop(), { at: points([here, branch({ ...here, run_id: 'run_c', point: 'q', line: 'db: gone' })]) });
    mount();
    const box = await list();
    await waitFor(() => expect(box.querySelector('.tg-moment')).toBeTruthy());
    const rows = read(box);
    expect(rows[rows.indexOf('check paid') + 1]).toContain('Other seeds were run from here 10 other seeds from here: 2 failed');
    expect(within(box).getByRole('link', { name: /Open the run/ }).getAttribute('href')).toBe('/runs/run_b');
    expect(screen.getByText(/^1 moment from which other seeds were run has no place here/)).toBeTruthy();
  });

  it('says where the kept events stop', async () => {
    const base = shop();
    serve({ ...base, guest: { ...base.guest, events: { list: base.guest.events?.list ?? [], lost: 3 } } });
    mount();
    const box = await list();
    const lost = within(box).getByText(/^3 later events were not kept/);
    expect(lost.previousElementSibling).toBeNull();
    expect(lost.nextElementSibling?.textContent).toContain('up');
  });

  it('is there without the moments when they cannot be looked up', async () => {
    serve(shop(), { at: 'nonsense' });
    mount();
    await list();
    expect(await screen.findByText(/could not be looked up whether other seeds were run/)).toBeTruthy();
  });

  it('gives way to one service at a time for an older record, and says why', async () => {
    serve(shop({ output_order: undefined }));
    mount();
    await screen.findByText('total is wrong');
    expect(screen.getByText(/does not say in which order its services wrote/)).toBeTruthy();
    expect(screen.queryByRole('region', { name: /Output of all services/ })).toBeNull();
    expect(screen.getByRole('tab', { name: 'stdout' })).toBeTruthy();
  });

  it('gives way in the same manner when the order does not fit, or a stream cannot be loaded', async () => {
    serve(shop({ output_order: [0, 1] }));
    mount();
    expect(await screen.findByText(/does not fit its lines/)).toBeTruthy();
    cleanup();
    const { '/output/stdout?service=1': _gone, ...texts } = TEXTS;
    serve(shop(), { texts });
    mount();
    expect(await screen.findByText(/could not be loaded, so they are shown one at a time/)).toBeTruthy();
    expect(screen.getByText('the store is away')).toBeTruthy();
    expect(await screen.findByText('total is wrong')).toBeTruthy();
  });

  it('says whose output was lost or cut', async () => {
    const [db] = shop().output_services ?? [];
    serve(shop({ output_services: [{ ...db, output_incomplete: true, output_omitted_bytes: { stdout: 1234, stderr: 0 } }] }));
    mount();
    await list();
    expect(document.querySelector('.note')?.textContent).toMatch(/^db: Some of this output was or may have been lost/);
    expect(screen.getByText(/1,234 bytes cut from the middle/).textContent).toMatch(/^db stdout:/);
  });

  it('passes the accessibility rules', async () => {
    serve(shop());
    const { container } = mount();
    await list();
    const result = await axe.run(container, { rules: { 'color-contrast': { enabled: false }, region: { enabled: false } } });
    expect(result.violations.map((v) => `${v.id}: ${v.nodes[0].html}`)).toEqual([]);
  });
});

describe.each(CORPUS)('hostile text in every place of the list: %s', (_name, h) => {
  it('is text only', () => {
    const service = { number: 0, name: h };
    const event = { seq: 1, at_ns: 1, kind: h, service: h, network: h, detail: h };
    const point = { key: 'p', branches: [branch({ run_id: 'run_b', line: h, error: h })] as const };
    const rows = [{ type: 'line', service, stream: 'stdout', number: 1, text: h, isNote: false }, { type: 'moment', point }, { type: 'event', event }] as const;
    const { container } = render(
      <TogetherView together={{ status: 'ready', rows, services: [service], unplaced: { line: 0, beside: 0 }, momentsFailed: false }} exitCode={null} signal={9} onDownload={() => undefined} />,
    );
    assertTextOnly(container.innerHTML);
  });
});
