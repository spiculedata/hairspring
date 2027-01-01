// @vitest-environment happy-dom
import axe from 'axe-core';
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { api, ApiError, unreadableAnswer } from '../api';
import { CH } from '../guest/chars';
import type { Me } from '../me';
import { resetMeForTests } from '../meStore';
import { branchesApi } from '../savedPoint/branches';
import { points } from '../savedPoint/branchFixtures';
import * as saving from '../saveBlob';
import { detail } from '../trial/fixtures';
import { TrialPage } from '../trial/TrialPage';
import type { Target } from '../types';
import { admin, DONE, LIMITS, record, SHOP_SERVICES } from './experimentFixtures';
import { experimentsApi, type Experiment, type ExperimentAnswer } from './experimentsApi';
import { ExperimentsPanel } from './ExperimentsPanel';
import type { TrialEnds } from './serviceChoice';
import type { Polled } from '../usePolling';

const HOSTILE = `<img src=x onerror=alert(1)>${CH.ESC}[31m`;
const running = record({ state: 'running', end: null, finished_at: null });
const listed = (experiments: Experiment[], enabled = true) => vi.spyOn(experimentsApi, 'list').mockResolvedValue({ enabled, experiments });
const answers = (...all: ExperimentAnswer[]) => {
  const get = vi.spyOn(experimentsApi, 'get');
  all.forEach((a, i) => (i === all.length - 1 ? get.mockResolvedValue(a) : get.mockResolvedValueOnce(a)));
  return get;
};
const output = (...lines: [stream: 'out' | 'err', text: string][]) => ({ lines: lines.map(([stream, text]) => ({ stream, text })), file_bytes: 0 });
const looked = (change: Partial<Polled<string>> = {}): Polled<string> => ({ data: undefined, error: undefined, notFound: false, networkError: false, updatedAt: undefined, reload: () => undefined, ...change });
const mount = ({ target: name = 'one', lookup = looked({ data: name }), ...more }: { target?: string; lookup?: Polled<string>; hasServices?: boolean; guest?: TrialEnds } = {}) =>
  render(<ExperimentsPanel runId="run_0123" trial={16} limits={LIMITS} target={lookup} {...more} />);
const target = (name: string, kind: string): Target => ({ name, kind, description: '' });
const type = (label: string | RegExp, value: string) => fireEvent.change(screen.getByLabelText(label), { target: { value } });
const button = (name: string) => screen.getByRole('button', { name });
const fill = async () => {
  fireEvent.click(await screen.findByText('Run a command or read a file'));
  type(/^Program/, '/bin/ls');
  type('Text in the line', 'half way');
};

beforeEach(() => {
  resetMeForTests();
  vi.spyOn(branchesApi, 'points').mockResolvedValue(points([]));
  vi.spyOn(api, 'targets').mockResolvedValue([target('shop', 'compose'), target('one', 'dhyve')]);
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  resetMeForTests();
});

describe('who sees the experiments of a trial', () => {
  const off = admin({ can: { read: true, run: true, admin: true }, exec: undefined });
  const open = async (me: Me | Error, experiments: Experiment[] = []) => {
    vi.stubGlobal('fetch', vi.fn(async (url: string) => (/\/trials\/\d+$/.test(String(url)) ? new Response(JSON.stringify(detail())) : new Response('{"error":"not found"}', { status: 404 }))));
    const asked = me instanceof Error ? vi.spyOn(api, 'me').mockRejectedValue(me) : vi.spyOn(api, 'me').mockResolvedValue(me);
    const list = listed(experiments, me === off ? false : undefined);
    render(<TrialPage runId="run_0123" seq={16} />);
    await screen.findByRole('heading', { name: 'Output' });
    await waitFor(() => expect(asked).toHaveBeenCalled());
    return list;
  };

  it('shows them to an admin where the server has them on, with an item in the page’s navigation', async () => {
    await open(admin());
    expect(await screen.findByRole('heading', { level: 2, name: 'Experiments' })).toBeTruthy();
    expect(screen.getAllByText('Experiments').length).toBeGreaterThan(1);
  });

  it.each<[string, Me | Error]>([
    ['a caller who may run', admin({ role: 'run', can: { read: true, run: true, admin: false }, exec: undefined })],
    ['an answer with limits that cannot be read', admin({ exec: { ...LIMITS, max_time_ms: 0 } })],
    ['a server that does not say who the caller is', new Error('gone')],
  ])('shows nothing to %s, and asks nothing', async (_who, me) => {
    const list = await open(me, [record()]);
    await Promise.resolve();
    expect(screen.queryByText('Experiments')).toBeNull();
    expect(list).not.toHaveBeenCalled();
  });

  it('shows an admin the earlier ones where they are switched off, to read only, and says what switches them on', async () => {
    const points = vi.spyOn(branchesApi, 'points');
    await open(off, [record(), record({ id: 'exp_2', trial: 3 })]);
    const title = await screen.findByRole('heading', { level: 2, name: 'Experiments' });
    const section = title.closest('section') as HTMLElement;
    expect(within(section).getAllByRole('listitem').filter((li) => li.className === 'experiment')).toHaveLength(1);
    expect(section.textContent).toContain('Exit code 7');
    expect(section.textContent).toContain('New experiments are off on this server');
    expect(section.textContent).not.toContain('may be missing');
    expect(section.textContent).toContain('“hairspring serve --allow-exec”');
    expect(section.querySelector('form, details, input')).toBeNull();
    expect(within(section).queryByRole('button', { name: 'Start the experiment' })).toBeNull();
    // The heading, and the item in the navigation's list and in its picker for phones.
    expect(screen.getAllByText('Experiments')).toHaveLength(3);
    expect(points).not.toHaveBeenCalled();
  });

  it.each<[string, Experiment[]]>([
    ['there are none', []],
    ['all are of other trials', [record({ trial: 3 })]],
  ])('keeps the section and its navigation item away where they are off and %s', async (_why, experiments) => {
    const list = await open(off, experiments);
    await waitFor(() => expect(list).toHaveBeenCalledTimes(1));
    await act(async () => { await Promise.resolve(); });
    expect(screen.queryByText('Experiments')).toBeNull();
  });

  it.each<[string, number, number]>([
    ['some are of this trial', 16, 100],
    ['none is of this trial', 3, 0],
  ])('says where they are off that older ones may be missing from a full list, when %s', async (_why, trial, shown) => {
    await open(off, Array.from({ length: 100 }, (_, i) => record({ id: `exp_${i}`, trial })));
    const section = (await screen.findByRole('heading', { level: 2, name: 'Experiments' })).closest('section') as HTMLElement;
    expect(section.textContent).toContain('older ones of this trial may be missing');
    expect(section.querySelectorAll('li.experiment')).toHaveLength(shown);
    expect(section.querySelectorAll('ul')).toHaveLength(shown === 0 ? 0 : 1);
  });

  it('says nothing where they are off and the list cannot be had, as from an older server', async () => {
    const list = await open(off);
    cleanup();
    list.mockRejectedValue(new ApiError(404, 'no such list here'));
    render(<TrialPage runId="run_0123" seq={16} />);
    await screen.findByRole('heading', { name: 'Output' });
    await act(async () => { await Promise.resolve(); });
    expect(screen.queryByText('Experiments')).toBeNull();
    expect(screen.queryByText(/no such list here/)).toBeNull();
  });
});

describe('a trial of a Compose project', () => {
  const inProject = record({ request: { at: { after_line: { text: 'half way', occurrence: 1 } }, service: 'db', command: ['/bin/ls'] } });

  const shop = { ...target('shop', 'compose'), services: SHOP_SERVICES } as Target;
  const inTargets = (...all: Target[]) => vi.spyOn(api, 'targets').mockResolvedValue(all);
  const ENDS = { ends: [{ name: 'migrate', code: 0 }, { name: 'web', code: 3 }] };
  const picker = () => screen.getByLabelText<HTMLSelectElement>(/^Service/);
  const open = async (guest = {}) => {
    listed([]);
    const shown = mount({ target: 'shop', guest });
    await fill();
    return shown;
  };

  it.each<[string, Target, { target?: string; hasServices?: boolean }]>([
    ['the server does not list its services', target('shop', 'compose'), { target: 'shop' }],
    ['the server lists none', { ...shop, services: [] }, { target: 'shop' }],
  ])('has no form when %s, says so, and lists what was made elsewhere', async (_why, listedTarget, more) => {
    inTargets(listedTarget);
    listed([inProject]);
    const { container } = mount(more);
    expect(await screen.findByText(/the server does not say which services it has/)).toBeTruthy();
    expect(container.querySelector('form, details')).toBeNull();
    const item = container.querySelector('li.experiment') as HTMLElement;
    expect(within(item).getByText('Service').nextElementSibling?.textContent).toBe('db');
  });

  it('is told from one of a single program, which has the form and no service', async () => {
    listed([record()]);
    mount({ target: 'one' });
    await fill();
    expect(screen.queryByText('Service')).toBeNull();
    expect(screen.getByText(/It runs as root/)).toBeTruthy();
  });

  it('shows no form without the service while the targets are not there yet', async () => {
    vi.spyOn(api, 'targets').mockReturnValue(new Promise(() => undefined));
    listed([]);
    mount({ target: 'shop' });
    await screen.findByText('No experiment has been made with this trial.');
    expect(screen.queryByText('Run a command or read a file')).toBeNull();
  });

  it.each([true, false])('asks on, with no form and no guess, while the run’s target is looked up (services in the trial: %s)', async (hasServices) => {
    inTargets(shop);
    listed([]);
    mount({ hasServices, lookup: looked() });
    await screen.findByText('No experiment has been made with this trial.');
    await act(async () => { await Promise.resolve(); });
    expect(screen.getByText(/^Asking the server whether/)).toBeTruthy();
    expect(screen.queryByText(/does not say which services/)).toBeNull();
    expect(screen.queryByText('Run a command or read a file')).toBeNull();
  });

  it.each([true, false])('says when that lookup failed, and lists what was made (services in the trial: %s)', async (hasServices) => {
    inTargets(shop);
    listed([inProject]);
    const { container } = mount({ hasServices, lookup: looked({ error: 'the store is locked' }) });
    expect((await screen.findByRole('alert')).textContent).toBe('Could not load the run of this trial, which an experiment needs: the store is locked. This page tries again by itself.');
    expect(screen.queryByText(/^Asking the server whether/)).toBeNull();
    expect(container.querySelector('form')).toBeNull();
    await waitFor(() => expect(container.querySelectorAll('li.experiment')).toHaveLength(1));
  });

  it.each([true, false])('says when the list of targets could not be had, and does not guess (services in the trial: %s)', async (hasServices) => {
    vi.spyOn(api, 'targets').mockRejectedValue(new ApiError(500, 'no list'));
    listed([]);
    mount({ target: 'shop', hasServices });
    expect((await screen.findByRole('alert')).textContent).toBe('Could not load the targets, which say what this trial runs: no list. This page tries again by itself.');
    expect(screen.queryByText(/does not say which services/)).toBeNull();
    expect(screen.queryByText('Run a command or read a file')).toBeNull();
  });

  it('asks for the run again on the trial’s page after a failed lookup, and then has the picker', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      vi.stubGlobal('fetch', vi.fn(async (url: string) => (/\/trials\/\d+$/.test(String(url)) ? new Response(JSON.stringify(detail())) : new Response('{"error":"not found"}', { status: 404 }))));
      vi.spyOn(api, 'me').mockResolvedValue(admin());
      const run = vi.spyOn(api, 'run').mockRejectedValue(new ApiError(500, 'the store is locked'));
      inTargets(shop);
      listed([]);
      render(<TrialPage runId="run_0123" seq={16} />);
      await screen.findByText(/Could not load the run of this trial/);
      run.mockResolvedValue({ run: { id: 'run_0123', target: 'shop' }, failures: [] } as never);
      await act(async () => { await vi.advanceTimersByTimeAsync(120_000); });
      fireEvent.click(await screen.findByText('Run a command or read a file'));
      expect(picker().value).toBe('');
    } finally {
      vi.useRealTimers();
    }
  });

  it('lists the services in the project’s order and chooses none', async () => {
    inTargets(shop);
    await open(ENDS);
    expect([...picker().options].map((o) => o.textContent)).toEqual(['Choose a service', 'migrate (had ended, exit code 0)', 'db', 'web (ended in this trial, exit code 3)', 'check (the test)']);
    expect(picker().value).toBe('');
    expect(screen.queryByText(/It runs as root/)).toBeNull();
    expect(screen.getByText(/It runs as the user of the service/)).toBeTruthy();
  });

  it('has no form for a trial of a target that the server does not have, and lists what was made', async () => {
    inTargets(shop);
    listed([inProject]);
    const { container } = mount({ target: 'removed since' });
    expect(await screen.findByText(/^This server does not have the target of this trial/)).toBeTruthy();
    expect(container.querySelector('form, details')).toBeNull();
    expect(container.querySelectorAll('li.experiment')).toHaveLength(1);
  });

  it('chooses the only one', async () => {
    inTargets({ ...shop, services: [SHOP_SERVICES[3]] });
    await open();
    expect(picker().value).toBe('check');
  });

  it('asks for a service, gives it the keyboard, and sends nothing', async () => {
    inTargets(shop);
    const start = vi.spyOn(experimentsApi, 'start');
    await open();
    fireEvent.click(button('Start the experiment'));
    expect(screen.getByRole('alert').textContent).toBe('Choose a service');
    expect(document.activeElement).toBe(picker());
    expect(picker().getAttribute('aria-invalid')).toBe('true');
    expect(start).not.toHaveBeenCalled();
  });

  it('sends the chosen service, and keeps it from a command to a file', async () => {
    inTargets(shop);
    const start = vi.spyOn(experimentsApi, 'start').mockResolvedValue(inProject);
    answers({ experiment: inProject });
    await open();
    type(/^Service/, 'db');
    fireEvent.click(button('Start the experiment'));
    await screen.findByText('Started. Its record is the first one below.');
    expect(start).toHaveBeenLastCalledWith('run_0123', expect.objectContaining({ service: 'db', command: ['/bin/ls'] }));
    fireEvent.click(screen.getByLabelText('Read a file'));
    type(/^Path of the file/, '/var/log/app.log');
    fireEvent.click(button('Start the experiment'));
    await waitFor(() => expect(start).toHaveBeenLastCalledWith('run_0123', { trial: 16, at: { after_line: { text: 'half way', occurrence: 1 } }, service: 'db', copy: '/var/log/app.log' }));
  });

  it('says what the trial shows of one that ended, and still lets the server decide', async () => {
    inTargets(shop);
    const start = vi.spyOn(experimentsApi, 'start').mockRejectedValue(new ApiError(400, 'the target has no service of that name. It has `db`'));
    await open(ENDS);
    type(/^Service/, 'migrate');
    expect(picker().getAttribute('aria-describedby')).toBe(screen.getByText(/had ended before the test started/).id);
    type(/^Service/, 'web');
    expect(screen.getByText(/whether that was before the moment you choose/)).toBeTruthy();
    fireEvent.click(button('Start the experiment'));
    expect((await screen.findByRole('alert')).textContent).toBe('Not started: the target has no service of that name. It has `db`');
    expect(start).toHaveBeenCalledTimes(1);
    type(/^Service/, 'db');
    expect(picker().getAttribute('aria-describedby')).toBeNull();
  });

  it('shows names as text only', async () => {
    inTargets({ ...shop, services: [{ name: HOSTILE }, { name: 'db' }] } as unknown as Target);
    const { container } = await open({ ends: [{ name: HOSTILE, code: 1 }] });
    fireEvent.change(picker(), { target: { value: HOSTILE } });
    expect(container.querySelector('img')).toBeNull();
    expect(container.textContent).toContain('<img');
    expect(container.textContent).not.toContain(CH.ESC);
  });

  it('has a form that a screen reader can use', async () => {
    inTargets(shop);
    await open(ENDS);
    type(/^Service/, 'web');
    const seen = await axe.run(document.body, { rules: { 'color-contrast': { enabled: false }, region: { enabled: false }, 'heading-order': { enabled: false }, 'page-has-heading-one': { enabled: false }, 'landmark-one-main': { enabled: false } } });
    expect(seen.violations.map((v) => v.id)).toEqual([]);
  });

  it('has the picker on the trial’s page, with what that trial says of its services', async () => {
    const d = detail();
    const services = [{ service: 1, guest: { name: 'db' }, output_streams: [], output_omitted_bytes: {} }];
    const body = { ...d, output_services: services, guest: { ...d.guest, ...ENDS } };
    vi.stubGlobal('fetch', vi.fn(async (url: string) => {
      if (/\/trials\/\d+$/.test(String(url))) return new Response(JSON.stringify(body));
      if (/\/runs\/run_0123$/.test(String(url))) return new Response(JSON.stringify({ run: { id: 'run_0123', target: 'shop' }, failures: [] }));
      return new Response('{"error":"not found"}', { status: 404 });
    }));
    vi.spyOn(api, 'me').mockResolvedValue(admin());
    inTargets(shop);
    listed([]);
    render(<TrialPage runId="run_0123" seq={16} />);
    fireEvent.click(await screen.findByText('Run a command or read a file'));
    const form = screen.getByRole('form', { name: 'Start an experiment' });
    expect(within(form).getByText('web (ended in this trial, exit code 3)')).toBeTruthy();
  });
});

describe('ExperimentsPanel', () => {
  it('says what an experiment is and is not', async () => {
    listed([]);
    const { container } = mount();
    await screen.findByText('No experiment has been made with this trial.');
    const text = container.textContent ?? '';
    expect(text).toContain('in a copy of this trial’s machine');
    expect(text).toContain('The stored trial and its verdict do not change.');
    expect(text).toContain('It is not a run, a trial or a failure, and it is in no count and no rate.');
    expect(text).toContain('Do not type a password or a key');
    expect(text).toContain('never stored. The server keeps the last few for about 10 minutes, and every admin can read them.');
    expect(text).toContain('It cannot be cancelled.');
    expect(text).toContain('about as long as three trials, and first the set-up of the machine, often some minutes, when the server keeps no save');
  });

  it('starts one, follows it and shows its output', async () => {
    const list = listed([]);
    const start = vi.spyOn(experimentsApi, 'start').mockResolvedValue(running);
    answers({ experiment: running }, { experiment: record(), answer: output(['out', 'total 0'], ['err', 'careful']) });
    mount();
    await fill();
    type(/^Arguments/, '-l');
    list.mockResolvedValue({ enabled: true, experiments: [running] });
    fireEvent.click(button('Start the experiment'));
    fireEvent.submit(screen.getByRole('form', { name: 'Start an experiment' }));
    expect(await screen.findByText(/^Running\. The trial is run again/)).toBeTruthy();
    expect(screen.queryByText('How it ended')).toBeNull();
    expect(start).toHaveBeenCalledTimes(1);
    expect(start).toHaveBeenCalledWith('run_0123', { trial: 16, at: { after_line: { text: 'half way', occurrence: 1 } }, command: ['/bin/ls', '-l'], time_ms: 5000, output_kib: 64 });
    expect(screen.getByText('Started. Its record is the first one below.')).toBeTruthy();
    const pre = await screen.findByRole('group', { name: 'Output of the command' }, { timeout: 4000 });
    expect(pre.textContent).toBe('outtotal 0\nerrcareful\n');
    expect(await screen.findByText('Exit code 7, the command’s own; 20 bytes of output')).toBeTruthy();
    // When it was opened, when it was started and when it ended.
    await waitFor(() => expect(list).toHaveBeenCalledTimes(3));
  });

  it('gives an exit code no look of a result', async () => {
    listed([record()]);
    const { container } = mount();
    await screen.findByText(/Exit code 7/);
    expect(container.querySelector('.badge-bad, .badge-good, .error, .bad, .good')).toBeNull();
    expect(container.querySelector('.badge-experiment')?.textContent).toBe('Experiment');
  });

  it('lists only this trial’s, and says when older ones may be missing', async () => {
    listed(Array.from({ length: 100 }, (_, i) => record({ id: `exp_${i}`, trial: i < 2 ? 16 : 3 })));
    mount();
    const list = await screen.findByRole('list', { name: 'Experiments with this trial' });
    expect(within(list).getAllByText('Experiment')).toHaveLength(2);
    expect(screen.getByText(/older ones of this trial may be missing/)).toBeTruthy();
  });

  it('shows everything typed or said as text only', async () => {
    const hostile = record({ who: HOSTILE, request: { at: { after_line: { text: HOSTILE, occurrence: 1 } }, command: [HOSTILE, HOSTILE] } });
    listed([hostile, record({ id: 'exp_2', end: { branches: 1, not_done: 'exec', errno: 2, why: HOSTILE } }), record({ id: 'exp_3', end: { error: HOSTILE } }), record({ id: 'exp_4', request: { at: { branches: 1 }, copy: HOSTILE } })]);
    answers({ experiment: hostile, answer: output(['out', HOSTILE]) });
    const { container } = mount();
    fireEvent.click(await screen.findByRole('button', { name: 'Show the output' }));
    await screen.findByRole('group', { name: 'Output of the command' });
    expect(container.querySelector('img')).toBeNull();
    expect(container.textContent).toContain('Not done: <img');
    expect(container.textContent).toContain('Ended with an error: <img');
    expect(container.textContent).toContain('Right after the line “<img');
    expect(container.textContent).not.toContain(CH.ESC);
    expect(container.textContent?.split('<img src=x').length).toBe(9);
  });

  it('says that an answer is no longer kept, and not that there was none', async () => {
    listed([record()]);
    answers({ experiment: record() });
    mount();
    fireEvent.click(await screen.findByRole('button', { name: 'Show the output' }));
    expect(await screen.findByText(/no longer keeps the answer/)).toBeTruthy();
    expect(screen.queryByText('The command wrote nothing.')).toBeNull();
    fireEvent.click(button('Hide it'));
    expect(screen.queryByText(/no longer keeps the answer/)).toBeNull();
  });

  it('tells a command that wrote nothing, a time limit, a signal and cut output', async () => {
    listed([record({ end: { ...DONE, signal: 9, late: true, cut: true } })]);
    answers({ experiment: record(), answer: output() });
    mount();
    expect(await screen.findByText('Stopped at its time limit (ended by signal 9); it wrote more than the output limit, and the rest is missing')).toBeTruthy();
    fireEvent.click(button('Show the output'));
    expect(await screen.findByText('The command wrote nothing.')).toBeTruthy();
  });

  it('draws long output in parts', async () => {
    listed([record()]);
    answers({ experiment: record(), answer: output(...Array.from({ length: 1200 }, (_, i): ['out', string] => ['out', `line ${i}`])) });
    mount();
    fireEvent.click(await screen.findByRole('button', { name: 'Show the output' }));
    expect(await screen.findByText('The first 500 of 1,200 lines are shown.')).toBeTruthy();
    fireEvent.click(button('Show more lines'));
    fireEvent.click(button('Show more lines'));
    expect(screen.getByRole('group', { name: 'Output of the command' }).textContent).toContain('line 1199');
    expect(screen.queryByText('Show more lines')).toBeNull();
  });

  it('saves a file and never opens it', async () => {
    const copied = record({ request: { at: { branches: 5000 }, copy: '/data/page.html' }, end: { ...DONE, code: 0, bytes: 26, file_sha256: 'ab12' } });
    listed([copied]);
    answers({ experiment: copied, answer: { lines: [], file_bytes: 26 } });
    const bytes = new Blob(['<script>']);
    const file = vi.spyOn(experimentsApi, 'file').mockResolvedValueOnce(bytes).mockRejectedValue(new ApiError(404, 'not found'));
    const save = vi.spyOn(saving, 'saveBlob').mockImplementation(() => undefined);
    const { container } = mount();
    expect(await screen.findByText(/Read whole: 26 bytes\./)).toBeTruthy();
    expect(container.textContent).not.toContain('Exit code');
    fireEvent.click(button('Get the file'));
    fireEvent.click(await screen.findByRole('button', { name: 'Save the file' }));
    await waitFor(() => expect(save).toHaveBeenCalledWith(bytes, 'experiment-exp_1.bin'));
    expect(file).toHaveBeenCalledWith('exp_1');
    fireEvent.click(button('Save the file'));
    expect(await screen.findByText(/no longer keeps the answer/)).toBeTruthy();
    expect(screen.queryByText(/not found/)).toBeNull();
  });

  it('says that an interrupted one has no known end', async () => {
    listed([record({ state: 'interrupted', end: null, finished_at: null })]);
    mount();
    expect(await screen.findByText(/What it did is not known/)).toBeTruthy();
    expect(screen.queryByRole('button', { name: 'Show the output' })).toBeNull();
  });

  it.each([
    [new ApiError(429, 'another experiment is running; try again shortly', 9500), 'Not started, and not queued: another experiment is running. Try again in about 10 seconds.'],
    [new ApiError(409, 'a run is going on this machine; try again when it has finished'), 'Not started: a run is going on this machine; try again when it has finished'],
    [new ApiError(400, 'the trial was run by a remote worker'), 'Not started: the trial was run by a remote worker'],
  ])('gives the reason of a refusal: %s', async (error, text) => {
    listed([]);
    vi.spyOn(experimentsApi, 'start').mockRejectedValue(error);
    mount();
    await fill();
    fireEvent.click(button('Start the experiment'));
    expect((await screen.findByRole('alert')).textContent).toBe(text);
    expect((screen.getByLabelText(/^Program/) as HTMLInputElement).value).toBe('/bin/ls');
  });

  it.each([
    [new TypeError('Failed to fetch'), 'The server could not be reached: Failed to fetch'],
    [new ApiError(502, 'bad gateway'), 'The answer was: bad gateway'],
    [unreadableAnswer('the experiment'), 'The answer was: this page cannot read the server'],
  ])('does not say that nothing was started when the answer was lost, and asks for the list: %s', async (error, reason) => {
    const list = listed([]);
    vi.spyOn(experimentsApi, 'start').mockRejectedValue(error);
    answers({ experiment: running });
    mount();
    await fill();
    expect(screen.getByText('No experiment has been made with this trial.')).toBeTruthy();
    list.mockResolvedValue({ enabled: true, experiments: [running] });
    fireEvent.click(button('Start the experiment'));
    const said = (await screen.findByRole('alert')).textContent;
    expect(said).toContain('It is not known whether the experiment was started. Look at the list below before you start it again.');
    expect(said).toContain(reason);
    expect(said).not.toContain('Not started');
    expect(await screen.findByText(/^Running\. The trial is run again/)).toBeTruthy();
    expect(screen.queryByText('No experiment has been made with this trial.')).toBeNull();
  });

  it('does not say that there is none when the list cannot be read', async () => {
    const list = listed([]);
    vi.spyOn(experimentsApi, 'start').mockRejectedValue(new TypeError('Failed to fetch'));
    mount();
    await fill();
    list.mockRejectedValue(new TypeError('Failed to fetch'));
    fireEvent.click(button('Start the experiment'));
    await waitFor(() => expect(screen.getAllByRole('alert').length).toBeGreaterThan(1));
    expect(screen.queryByText('No experiment has been made with this trial.')).toBeNull();
  });

  it('shows the records it can read beside one that it cannot', async () => {
    vi.stubGlobal('fetch', vi.fn(async () => new Response(JSON.stringify({ enabled: true, experiments: [record(), { ...record({ id: 'exp_2' }), request: null }] }))));
    mount();
    expect(await screen.findByText(/Exit code 7/)).toBeTruthy();
    expect(screen.getByText(/^1 record of this run cannot be read by this page/)).toBeTruthy();
  });

  it('does not say that a file was read whole when it was not', async () => {
    listed([record({ request: { at: { branches: 5000 }, copy: '/a' }, end: { ...DONE, bytes: 26, cut: true } })]);
    mount();
    expect(await screen.findByText(/Not read whole: 26 bytes came\./)).toBeTruthy();
  });

  it('sends nothing that is wrong, and goes to the first wrong field', async () => {
    listed([]);
    const start = vi.spyOn(experimentsApi, 'start');
    mount();
    fireEvent.click(await screen.findByText('Run a command or read a file'));
    fireEvent.click(screen.getByLabelText('Read a file'));
    fireEvent.click(button('Start the experiment'));
    expect(screen.getAllByRole('alert')).toHaveLength(2);
    expect(document.activeElement).toBe(screen.getByLabelText(/^Path of the file/));
    expect(start).not.toHaveBeenCalled();
  });

  it('gives the server’s reason when the trial cannot be used, and keeps the records', async () => {
    vi.spyOn(branchesApi, 'points').mockResolvedValue(points([], { available: false, why_not: 'the target does not have `branch_points = true`' }));
    listed([record()]);
    mount();
    expect((await screen.findByText(/No experiment can be made with this trial/)).textContent).toContain('branch_points = true');
    expect(screen.queryByText('Run a command or read a file')).toBeNull();
    expect(await screen.findByText(/Exit code 7/)).toBeTruthy();
  });

  it('offers no form when the server starts none now', async () => {
    listed([], false);
    mount();
    expect(await screen.findByText(/New experiments are off on this server/)).toBeTruthy();
    expect(screen.queryByText('Run a command or read a file')).toBeNull();
  });

  it('has no problem that axe can see in the markup', async () => {
    listed([running, record({ id: 'exp_2' })]);
    answers({ experiment: record(), answer: output(['out', 'x']) });
    mount();
    await fill();
    await screen.findByRole('group', { name: 'Output of the command' });
    const seen = await axe.run(document.body, { rules: { 'color-contrast': { enabled: false }, region: { enabled: false }, 'heading-order': { enabled: false }, 'page-has-heading-one': { enabled: false }, 'landmark-one-main': { enabled: false } } });
    expect(seen.violations.map((v) => `${v.id} ${v.nodes[0].target}`)).toEqual([]);
  });
});
