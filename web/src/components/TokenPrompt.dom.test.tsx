// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import axe from 'axe-core';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { getToken, setToken } from '../api';
import { App } from '../App';
import { resetMeForTests } from '../meStore';

describe('signing in', () => {
  beforeEach(() => {
    resetMeForTests();
    setToken(null);
    window.history.pushState({}, '', '/targets');
    vi.stubGlobal('fetch', vi.fn(async () => new Response('{"error":"unauthorized"}', { status: 401 })));
  });
  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
    setToken(null);
    resetMeForTests();
  });

  it('says who gives a token, and offers no way to pages that cannot be read yet', async () => {
    const { container } = render(<App />);
    await screen.findByRole('heading', { level: 1, name: 'Sign in' });
    expect(container.textContent).toContain('whoever runs this server');
    // The title follows the page a moment later.
    await waitFor(() => expect(document.title).toBe('Sign in · Hairspring'));
    expect(screen.queryByRole('navigation', { name: 'Main' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Menu' })).toBeNull();
    // A narrow window hides this column behind Menu, which is not there yet.
    expect(container.querySelector('#main-nav')?.className).toContain('rail-open');
    expect(screen.queryByRole('alert')).toBeNull();
    expect((await axe.run(container, { rules: { 'color-contrast': { enabled: false } } })).violations).toEqual([]);
  });

  it('says so when the server does not accept the token', async () => {
    render(<App />);
    fireEvent.change(await screen.findByLabelText(/API token/), { target: { value: 'wrong' } });
    fireEvent.click(screen.getByRole('button', { name: 'Continue' }));
    await waitFor(() => expect(screen.getByRole('alert').textContent).toContain('does not accept'));
    expect(screen.getByLabelText(/API token/).getAttribute('aria-invalid')).toBe('true');
  });

  it('does not send a text that no request can carry, and says so instead of blaming the network', async () => {
    render(<App />);
    fireEvent.change(await screen.findByLabelText(/API token/), { target: { value: 'abc…' } });
    fireEvent.click(screen.getByRole('button', { name: 'Continue' }));
    expect(screen.getByRole('alert').textContent).toContain('a character that cannot be sent');
    expect(getToken()).toBeNull();
    fireEvent.change(screen.getByLabelText(/API token/), { target: { value: ' abc ' } });
    fireEvent.click(screen.getByRole('button', { name: 'Continue' }));
    await waitFor(() => expect(fetch).toHaveBeenCalledWith('/api/session', expect.objectContaining({ headers: { Authorization: 'Bearer abc' } })));
    expect(screen.queryByText(/a character that cannot be sent/)).toBeNull();
    // This server refuses it, and a refused token is stored nowhere.
    expect(getToken()).toBeNull();
  });
});
