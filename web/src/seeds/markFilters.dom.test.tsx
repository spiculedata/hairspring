// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { filtersFromSearch, filtersToSearch, trialsUrl } from './filters';
import { SeedFilterBar } from './SeedFilterBar';
import { knownTotal } from './SeedExplorerView';

afterEach(cleanup);

describe('the filters for degraded and perturbing trials', () => {
  it('are in the address and in the request, and only when they are on', () => {
    const f = filtersFromSearch('?verdict=pass&degraded=true&perturbing=true');
    expect(f).toEqual({ verdict: 'pass', degraded: true, perturbing: true });
    expect(filtersToSearch(f)).toBe('?verdict=pass&degraded=true&perturbing=true');
    expect(trialsUrl('run_1', f, { limit: 5 })).toBe('/api/runs/run_1/trials?verdict=pass&degraded=true&perturbing=true&limit=5');
    for (const off of ['false', '1', '']) expect(filtersFromSearch(`?degraded=${off}&perturbing=${off}`)).toEqual({});
  });

  it('make the length of the list unknown', () => {
    expect(knownTotal({ degraded: true }, 20, false)).toBeUndefined();
  });

  it('are two boxes that say in words what they keep', () => {
    const onChange = vi.fn();
    const bar = (filters: Parameters<typeof SeedFilterBar>[0]['filters']) => (
      <SeedFilterBar filters={filters} onChange={onChange} propertyLabel={undefined} search={{ text: '', matches: [], state: 'idle' }} onSearch={vi.fn()} fpText="" onFpText={vi.fn()} />
    );
    const { rerender } = render(bar({ verdict: 'pass' }));
    fireEvent.click(screen.getByRole('checkbox', { name: 'Degraded: the property report is missing, in part or whole, or does not fit' }));
    expect(onChange).toHaveBeenLastCalledWith({ verdict: 'pass', degraded: true });
    fireEvent.click(screen.getByRole('checkbox', { name: 'Perturbing: its eval lines change the schedule' }));
    expect(onChange).toHaveBeenLastCalledWith({ verdict: 'pass', perturbing: true });
    rerender(bar({ degraded: true }));
    const box = screen.getByRole<HTMLInputElement>('checkbox', { name: /^Degraded/ });
    expect(box.checked).toBe(true);
    fireEvent.click(box);
    expect(onChange).toHaveBeenLastCalledWith({ degraded: undefined });
  });
});
