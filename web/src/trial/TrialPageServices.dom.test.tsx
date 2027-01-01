// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { CH } from '../guest/chars';
import { detail } from './fixtures';
import { TrialPage } from './TrialPage';
import type { ServiceOutput, TrialDetailResponse } from './types';

const service = (n: number, name: string, over: Partial<ServiceOutput> = {}): ServiceOutput => ({
  service: n,
  guest: { name },
  output_streams: ['stdout', 'stderr'],
  output_omitted_bytes: { stdout: 0, stderr: 0 },
  ...over,
});

function serve(body: TrialDetailResponse, run?: unknown) {
  const outputs: string[] = [];
  vi.stubGlobal(
    'fetch',
    vi.fn(async (input: string) => {
      const url = String(input);
      if (url.includes('/output/')) {
        outputs.push(url);
        const from = new URL(url, 'http://x').searchParams.get('service') ?? 'test';
        return new Response(`first of ${from}\nsecond of ${from}\n`);
      }
      if (run !== undefined && /\/runs\/run_0123$/.test(url)) return new Response(JSON.stringify(run));
      return /\/trials\/\d+$/.test(url) ? new Response(JSON.stringify(body)) : new Response('{"error":"not found"}', { status: 404 });
    }),
  );
  return outputs;
}

function mount(search: string) {
  window.history.replaceState({}, '', `/runs/run_0123/trials/16${search}`);
  render(<TrialPage runId="run_0123" seq={16} />);
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  window.history.replaceState({}, '', '/');
});

describe('the output of a trial with several services', () => {
  const several = (): TrialDetailResponse => ({ ...detail(), output_services: [service(1, 'db', { output_incomplete: true }), service(2, `web${CH.ESC}`)] });

  it('shows the test service first and another when it is chosen', async () => {
    const outputs = serve(several());
    mount('');
    await screen.findAllByText('second of test');
    const pick = screen.getByLabelText('Service') as HTMLSelectElement;
    expect([...pick.options].map((o) => o.textContent)).toEqual(['Test service', 'db', 'web\\u{1B}']);
    expect(screen.queryByText(/Some of this output was or may have been lost/)).toBeNull();
    fireEvent.change(pick, { target: { value: '1' } });
    await screen.findAllByText('second of 1');
    expect(screen.getByText(/Some of this output was or may have been lost/)).toBeTruthy();
    expect(outputs.at(-1)).toContain('service=1');
  });

  it('says whose log was cut and from when, whichever service is shown', async () => {
    const cut = { output_incomplete: true, output_cut_at_ns: 4_807_000_005 };
    serve({ ...detail(), output_services: [service(1, `db${CH.ESC}`, cut), service(2, 'web')] });
    mount('');
    await screen.findAllByText('second of test');
    const said = () => document.querySelector('.cut-logs')?.textContent ?? '';
    expect(said()).toContain('The log of db\\u{1B} was cut at 4.807 s of the test');
    expect(said()).not.toContain('web');
    fireEvent.change(screen.getByLabelText('Service'), { target: { value: '1' } });
    await screen.findAllByText('second of 1');
    expect(said()).toContain('4.807 s');
    expect(said()).toContain('as far as they fitted');
    // The cut need not be all that is missing, so the general note stays.
    expect(screen.getByText(/Some of this output was or may have been lost/)).toBeTruthy();
  });

  it('opens at a line of the service that the address names', async () => {
    serve(several());
    mount('?stream=stderr&line=2&service=2');
    await waitFor(() => expect(document.querySelector('[aria-current="location"]')?.textContent).toContain('second of 2'));
    expect((screen.getByLabelText('Service') as HTMLSelectElement).value).toBe('2');
    expect(screen.getByRole('tab', { name: 'stderr' }).getAttribute('aria-selected')).toBe('true');
  });

  it('leads back to the run by the name of its target, at an address that names a line as well', async () => {
    serve(several(), { run: { id: 'run_0123', target: 'orders' }, failures: [] });
    mount('?stream=stderr&line=2&service=2');
    const trail = await screen.findByRole('navigation', { name: 'Breadcrumb' });
    await waitFor(() => expect(trail.querySelectorAll('a')[1].textContent).toBe('orders'));
    await waitFor(() => expect(document.querySelector('[aria-current="location"]')?.textContent).toContain('second of 2'));
  });

  it('has no choice of services when there is one program', async () => {
    const outputs = serve(detail());
    mount('');
    await waitFor(() => expect(outputs.length).toBeGreaterThan(0));
    expect(screen.queryByLabelText('Service')).toBeNull();
    expect(outputs.every((u) => !u.includes('service'))).toBe(true);
  });
});
