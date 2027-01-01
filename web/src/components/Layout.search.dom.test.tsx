// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { resetSearchProbe } from '../search/useSearchAvailable';
import { Layout } from './Layout';

const settle = () => act(async () => { await Promise.resolve(); await Promise.resolve(); });

beforeEach(() => resetSearchProbe());
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe('Layout with search', () => {
  it('puts the search box in the top bar between the brand and the Menu button once the server has search', async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(new Response('{"error":"`q` is not valid"}', { status: 400 })));
    const { container } = render(<Layout path="/">body</Layout>);
    await settle();
    const header = container.querySelector('header.topbar') as HTMLElement;
    const parts = [...header.children].map((c) => c.className || c.getAttribute('role'));
    expect(parts).toEqual(['topbar-id', 'search', 'secondary menu-button']);
    expect(screen.getByRole('combobox', { name: 'Search ids and names' })).toBeTruthy();
    expect(container.querySelectorAll('nav')).toHaveLength(1);
  });

  it('leaves the top bar as it was for a server without search', async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(new Response('{"error":"not found"}', { status: 404 })));
    const { container } = render(<Layout path="/">body</Layout>);
    await settle();
    const header = container.querySelector('header.topbar') as HTMLElement;
    expect([...header.children].map((c) => c.className || c.getAttribute('role'))).toEqual(['topbar-id', 'secondary menu-button']);
    expect(screen.queryByRole('combobox')).toBeNull();
  });

  it.each([{ metaKey: true }, { ctrlKey: true }])('moves to the search box with Command or Control and K (%o)', async (modifier) => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(new Response('{"error":"`q` is not valid"}', { status: 400 })));
    render(<Layout path="/">body</Layout>);
    await settle();
    const box = screen.getByRole('combobox', { name: 'Search ids and names' });
    fireEvent.keyDown(window, { key: 'k' });
    expect(document.activeElement).not.toBe(box);
    fireEvent.keyDown(window, { key: 'k', ...modifier });
    expect(document.activeElement).toBe(box);
  });
});

describe('the Menu button of a narrow window', () => {
  it('opens and closes the navigation, says which, and closes it when a link is followed', async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(new Response('{}', { status: 404 })));
    const { container, rerender } = render(<Layout path="/">body</Layout>);
    await settle();
    const menu = screen.getByRole('button', { name: 'Menu' });
    const rail = container.querySelector(`#${menu.getAttribute('aria-controls')}`) as HTMLElement;
    expect(rail.querySelector('nav')).not.toBeNull();
    expect(menu.getAttribute('aria-expanded')).toBe('false');
    fireEvent.click(menu);
    expect(menu.getAttribute('aria-expanded')).toBe('true');
    expect(rail.className).toContain('rail-open');
    rerender(<Layout path="/runs">body</Layout>);
    expect(menu.getAttribute('aria-expanded')).toBe('false');
    expect(rail.className).not.toContain('rail-open');
  });

  it('closes with Escape, and leaves the button focused', async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(new Response('{}', { status: 404 })));
    render(<Layout path="/">body</Layout>);
    await settle();
    const menu = screen.getByRole('button', { name: 'Menu' });
    menu.focus();
    fireEvent.click(menu);
    fireEvent.keyDown(menu, { key: 'Escape' });
    expect(menu.getAttribute('aria-expanded')).toBe('false');
    expect(document.activeElement).toBe(menu);
  });
});

describe('the focus of a keyboard reader inside the open menu', () => {
  const opened = async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(new Response('{}', { status: 404 })));
    const view = render(<Layout path="/">body</Layout>);
    await settle();
    const menu = screen.getByRole('button', { name: 'Menu' });
    fireEvent.click(menu);
    const link = screen.getByRole('link', { name: 'Targets' });
    link.focus();
    return { ...view, menu, link };
  };

  it('goes to the Menu button when Escape hides what had it', async () => {
    const { menu, link } = await opened();
    fireEvent.keyDown(link, { key: 'Escape' });
    expect(menu.getAttribute('aria-expanded')).toBe('false');
    expect(document.activeElement).toBe(menu);
  });

  it('closes, and goes to the page, when the link is to the page that is open', async () => {
    const { menu } = await opened();
    const here = screen.getByRole('link', { name: 'Overview' });
    here.focus();
    fireEvent.click(here);
    expect(menu.getAttribute('aria-expanded')).toBe('false');
    expect(document.activeElement).toBe(screen.getByRole('main'));
  });

  it('goes to the new page when a link of the menu is followed', async () => {
    const { rerender } = await opened();
    rerender(<Layout path="/targets"><p>targets</p></Layout>);
    expect(document.activeElement).toBe(screen.getByRole('main'));
  });
});

describe('where the focus goes when a link is followed', () => {
  const mounted = async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(new Response('{}', { status: 404 })));
    const view = render(<Layout path="/runs"><a href="/x">a run</a></Layout>);
    await settle();
    return view;
  };

  it('goes to the new page when the link went with the old one', async () => {
    const { rerender } = await mounted();
    expect(document.activeElement).toBe(document.body);
    screen.getByRole('link', { name: 'a run' }).focus();
    rerender(<Layout path="/runs/run_1"><p>the run</p></Layout>);
    expect(document.activeElement).toBe(screen.getByRole('main'));
  });

  it('stays on a control that is still there', async () => {
    const { rerender } = await mounted();
    const link = screen.getByRole('link', { name: 'Targets' });
    link.focus();
    rerender(<Layout path="/targets"><p>targets</p></Layout>);
    expect(document.activeElement).toBe(link);
  });
});
