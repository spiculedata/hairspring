// @vitest-environment happy-dom
import { cleanup, render, screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { api } from '../api';
import type { Capabilities, Target } from '../types';
import { Targets } from './Lists';

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const none: Capabilities = { replay: false, confirm: false, shrink: false, strict_verify: false, snapshot_branch: false, fault_injection: false, multi_process: false };
const budget = { max_steps: 200_000, max_trials: 200, wall_secs: 60 };
const base = { kind: 'process', description: '', budget };

async function rowOf(target: Target): Promise<HTMLElement> {
  vi.spyOn(api, 'targets').mockResolvedValue([target]);
  render(<Targets />);
  return (await screen.findByText(target.name)).closest('tr') as HTMLElement;
}

describe('Targets', () => {
  it('names the backend and what it can do', async () => {
    const row = await rowOf({ ...base, name: 'checkout', backend: 'hermit', capabilities: { ...none, replay: true, confirm: true, multi_process: true } });
    expect(within(row).getByText('hermit')).toBeTruthy();
    expect(within(row).getByText('replay, confirm, several processes')).toBeTruthy();
  });

  it('says so when a backend has none of the extra features', async () => {
    const row = await rowOf({ ...base, name: 'vm', backend: 'dhyve', capabilities: none });
    expect(within(row).getByText('none of the optional features')).toBeTruthy();
  });

  it('does not say "none" when the server does not know', async () => {
    const row = await rowOf({ ...base, name: 'elsewhere', backend: 'hermit', capabilities: null });
    expect(within(row).getByText('not known: this server does not have the backend')).toBeTruthy();
  });

  it('leaves the cells empty for a server too old to send them', async () => {
    const row = await rowOf({ ...base, name: 'old' });
    expect(row.textContent).not.toMatch(/undefined|not known|none/);
  });

  it('shows the machine settings of a dhyve target', async () => {
    const row = await rowOf({
      ...base, name: 'vm', backend: 'dhyve', capabilities: none,
      dhyve: { memory_mib: 3072, branch_limit: 4_000_000_000, checkpoint_at: 'ready', ready_timeout_secs: 900 },
    });
    expect(row.textContent).toContain('3,072 MiB of memory');
    expect(row.textContent).toContain('4,000,000,000 processor branches in a trial at most');
    expect(row.textContent).toContain('saved when the program says it is ready (within 900 seconds)');
  });

  it('says what a target is and where one is added, the kind in words, and steps or instructions only where they are a limit', async () => {
    const row = await rowOf({ ...base, name: 'checkout', kind: 'compose' });
    expect(document.body.textContent).toContain('hairspring.toml');
    expect(within(row).getByText('Several services (Compose)')).toBeTruthy();
    expect(row.textContent).toContain('200 trials, 60 seconds');
    expect(row.textContent).not.toContain('steps');
    cleanup();
    expect((await rowOf({ ...base, name: 'module', kind: 'wasm' })).textContent).toContain('200 trials, 200,000 instructions in a trial, 60 seconds');
    cleanup();
    expect((await rowOf({ ...base, name: 'demo', kind: 'sim' })).textContent).toContain('200 trials, 200,000 steps, 60 seconds');
  });

  it('gives no ready time for a target that is saved at its start', async () => {
    const row = await rowOf({ ...base, name: 'vm', backend: 'dhyve', capabilities: none, dhyve: { memory_mib: 256, branch_limit: 4_000_000_000, checkpoint_at: 'start' } });
    expect(row.textContent).toContain('saved before the program starts');
    expect(row.textContent).not.toContain('within');
  });
});
