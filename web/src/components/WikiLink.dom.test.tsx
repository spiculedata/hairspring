// @vitest-environment happy-dom
import { cleanup, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { WikiLink } from './WikiLink';

afterEach(cleanup);

describe('WikiLink', () => {
  it('leads to the public wiki, says that it opens a new tab, and sends no address of this server', () => {
    render(<><WikiLink>Help</WikiLink><WikiLink page="Running-Your-Own-Software">Your own</WikiLink></>);
    const [home, page] = screen.getAllByRole('link');
    expect(home.getAttribute('href')).toBe('https://github.com/spiculedata/hairspring/wiki');
    expect(page.getAttribute('href')).toBe('https://github.com/spiculedata/hairspring/wiki/Running-Your-Own-Software');
    expect(home.textContent).toBe('Help (opens in a new tab)');
    for (const a of [home, page]) expect([a.getAttribute('rel'), a.getAttribute('target')]).toEqual(['noopener noreferrer', '_blank']);
  });
});
