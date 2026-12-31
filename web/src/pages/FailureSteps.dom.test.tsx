// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { FailureSteps } from './FailureSteps';

const steps = [
  { action_id: 'a', index: 0, label: 'client 1 asks', state: 'holder: none' },
  { action_id: 'b', index: 1, label: 'client 2 asks', state: 'holder: 1' },
];
const states = (c: HTMLElement) => [...c.querySelectorAll('pre.state')].map((p) => p.textContent);

describe('FailureSteps', () => {
  afterEach(cleanup);

  it('opens and closes one step, and says which are open', () => {
    const { container } = render(<FailureSteps steps={steps} />);
    const second = screen.getByRole('button', { name: /client 2 asks/ });
    expect(second.getAttribute('aria-expanded')).toBe('false');
    fireEvent.click(second);
    expect(second.getAttribute('aria-expanded')).toBe('true');
    expect(states(container)).toEqual(['holder: 1']);
    fireEvent.click(second);
    expect(states(container)).toEqual([]);
  });

  it('opens every state at once, and hides them again', () => {
    const { container } = render(<FailureSteps steps={steps} />);
    fireEvent.click(screen.getByRole('button', { name: 'Show every state' }));
    expect(states(container)).toEqual(['holder: none', 'holder: 1']);
    fireEvent.click(screen.getByRole('button', { name: 'Hide every state' }));
    expect(states(container)).toEqual([]);
  });

  it('offers nothing to open where there are no steps', () => {
    render(<FailureSteps steps={[]} />);
    expect(screen.queryByRole('button')).toBeNull();
  });
});
