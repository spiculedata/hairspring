// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { buildStartBranch, type BranchFormInput } from './branches';
import { StartBranchForm } from './StartBranchForm';

afterEach(cleanup);
const input: BranchFormInput = { trial: '7', by: 'count', text: '', occurrence: '1', count: '5', seeds: '10', firstSeed: '', seconds: '' };
const errorsOf = (over: Partial<BranchFormInput>) => {
  const built = buildStartBranch({ ...input, ...over });
  return built.ok ? {} : built.errors;
};

describe('the first seed and the time limit of a branch', () => {
  it('are sent only when they are given; the seed as text, because it can be too large for a number', () => {
    expect(buildStartBranch(input)).toEqual({ ok: true, body: { trial: 7, at: { branches: 5 }, seeds: 10 } });
    expect(buildStartBranch({ ...input, firstSeed: ' 18446744073709551606 ', seconds: '90' })).toEqual({
      ok: true,
      body: { trial: 7, at: { branches: 5 }, seeds: 10, first_seed: '18446744073709551606', wall_secs: 90 },
    });
    expect(buildStartBranch({ ...input, firstSeed: '007' })).toMatchObject({ body: { first_seed: '7' } });
  });

  it('are refused at their own field', () => {
    expect(errorsOf({ firstSeed: '-1' })).toEqual({ firstSeed: 'A seed is a whole number from 0 to 18446744073709551615' });
    expect(errorsOf({ firstSeed: '18446744073709551616' })).toHaveProperty('firstSeed');
    expect(errorsOf({ seconds: '601' })).toEqual({ seconds: 'The time limit must be between 1 and 600 seconds' });
    expect(errorsOf({ seconds: '1.5' })).toEqual({ seconds: 'The time limit must be a whole number of seconds' });
  });

  it('are two fields of the form, and a wrong one gets the keyboard', async () => {
    const start = vi.fn().mockResolvedValue({});
    render(<StartBranchForm start={start} access={{ canStart: true }} trial="3" broughtFor={{ current: undefined }} />);
    const type = (label: string | RegExp, value: string) => fireEvent.change(screen.getByLabelText(label), { target: { value } });
    type('Text in the line', 'ready');
    type('First seed (optional)', '500');
    type('Time limit in seconds (1 to 600, optional)', '0');
    fireEvent.click(screen.getByRole('button', { name: 'Start the branch' }));
    expect(document.activeElement).toBe(screen.getByLabelText(/^Time limit/));
    expect(start).not.toHaveBeenCalled();
    type(/^Time limit/, '60');
    fireEvent.click(screen.getByRole('button', { name: 'Start the branch' }));
    await waitFor(() => expect(start).toHaveBeenCalledWith({ trial: 3, at: { after_line: { text: 'ready', occurrence: 1 } }, seeds: 10, first_seed: '500', wall_secs: 60 }));
  });

  it('go by the time limit of this server', async () => {
    expect(buildStartBranch({ ...input, seconds: '7200' }, 7200)).toMatchObject({ ok: true, body: { wall_secs: 7200 } });
    expect(buildStartBranch({ ...input, seconds: '7201' }, 7200)).toMatchObject({ ok: false, errors: { seconds: 'The time limit must be between 1 and 7,200 seconds' } });
    const start = vi.fn().mockResolvedValue({});
    render(<StartBranchForm start={start} access={{ canStart: true }} maxSeconds={7200} trial="3" broughtFor={{ current: undefined }} />);
    fireEvent.change(screen.getByLabelText('Text in the line'), { target: { value: 'ready' } });
    fireEvent.change(screen.getByLabelText('Time limit in seconds (1 to 7,200, optional)'), { target: { value: '5000' } });
    fireEvent.click(screen.getByRole('button', { name: 'Start the branch' }));
    await waitFor(() => expect(start).toHaveBeenCalledWith(expect.objectContaining({ wall_secs: 5000 })));
  });
});
