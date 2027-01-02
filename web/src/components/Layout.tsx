import { useEffect, useRef, useState, type MouseEvent, type ReactNode } from 'react';
import { Mark } from '../brand/Mark';
import { START_PATH, navigate } from '../router';
import { SearchBox } from '../search/SearchBox';
import { ThemeSwitch } from '../shell/ThemeSwitch';
import { Account } from '../signIn/Account';
import { WikiLink } from './WikiLink';

/** The sections, in two groups: what runs have produced, then what can be run and where. The gap between them is drawn, not read. */
const GROUPS: ReadonlyArray<ReadonlyArray<readonly [string, string]>> = [
  [
    ['/', 'Overview'],
    ['/runs', 'Runs'],
    ['/failures', 'Failures'],
    ['/compare', 'Compare'],
  ],
  [
    ['/targets', 'Targets'],
    ['/workers', 'Workers'],
  ],
  [['/glossary', 'Glossary']],
];

export function Link({ to, children, current, className }: { to: string; children: ReactNode; current?: boolean; className?: string }) {
  return (
    <a
      href={to}
      className={className}
      aria-current={current ? 'page' : undefined}
      onClick={(e) => {
        if (e.metaKey || e.ctrlKey || e.shiftKey || e.button !== 0) return;
        e.preventDefault();
        navigate(to);
      }}
    >
      {children}
    </a>
  );
}

/** Whether the navigation link `to` is the section the current path belongs to. Overview is the home address only. Runs covers the list, a run, its seeds and its trials; Failures covers the list and one failure's page, which is reached from it. */
export function isNavActive(to: string, path: string): boolean {
  if (to === '/') return path === '/';
  return path === to || path.startsWith(`${to}/`);
}

export function Layout({
  path,
  children,
  announcement,
  organisation,
  signedOut = false,
}: {
  path: string;
  children: ReactNode;
  announcement?: string;
  /** The organisation's name from the server's configuration. Shown in the top bar when there is one, and nowhere otherwise. */
  organisation?: string;
  /** Nothing can be read yet, so there is no search and no way to other pages; the theme can still be chosen. */
  signedOut?: boolean;
}) {
  // Narrow windows only: the stylesheet always shows the navigation on a wide one. Following a link closes it.
  const [menuOpen, setMenuOpen] = useState(false);
  const main = useRef<HTMLElement>(null);
  const menuButton = useRef<HTMLButtonElement>(null);
  const rail = useRef<HTMLDivElement>(null);
  const shownPath = useRef(path);
  useEffect(() => {
    setMenuOpen(false);
    if (shownPath.current === path) return;
    shownPath.current = path;
    // The link that was followed is gone with its page, or with the menu that this closes. Without this a keyboard reader
    // would start again at the top bar.
    const at = document.activeElement;
    if (at === null || at === document.body || (menuOpen && rail.current?.contains(at))) main.current?.focus({ preventScroll: true });
    // `menuOpen` is read as it was when the path changed; opening the menu is not a reason to move the focus.
  }, [path]);
  useEffect(() => {
    if (!menuOpen) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return;
      if (rail.current?.contains(document.activeElement)) menuButton.current?.focus();
      setMenuOpen(false);
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [menuOpen]);
  // A link to the page that is open changes no path, so the effect above does not see it.
  const closeHere = (e: MouseEvent) => {
    const link = e.target instanceof Element ? e.target.closest('a') : null;
    if (!menuOpen || link?.getAttribute('href') !== path) return;
    setMenuOpen(false);
    main.current?.focus({ preventScroll: true });
  };
  return (
    <>
      <a className="skip-link" href="#main">
        Skip to content
      </a>
      <header className="topbar">
        <div className="topbar-id">
          <a
            className="brand"
            href="/"
            onClick={(e) => {
              if (e.metaKey || e.ctrlKey || e.shiftKey || e.button !== 0) return;
              e.preventDefault();
              navigate('/');
            }}
          >
            <Mark />
            <span className="brand-name">Hairspring</span>
          </a>
          {organisation !== undefined && organisation !== '' && <span className="org-name">{organisation}</span>}
        </div>
        {!signedOut && (
          <>
            <SearchBox />
            <button
              type="button"
              ref={menuButton}
              className="secondary menu-button"
              aria-expanded={menuOpen}
              aria-controls="main-nav"
              onClick={() => setMenuOpen((open) => !open)}
            >
              Menu
            </button>
          </>
        )}
      </header>
      <div className="sr-only" role="status" aria-live="polite">
        {announcement}
      </div>
      <div className="frame">
        <div className={menuOpen || signedOut ? 'rail rail-open' : 'rail'} id="main-nav" ref={rail} onClick={closeHere}>
          {signedOut ? <div /> : (
            <nav className="sidenav" aria-label="Main">
              <Link to={START_PATH} className="button nav-start" current={path === START_PATH}>
                Start a run
              </Link>
              {GROUPS.map((links) => (
                <ul key={links[0][0]}>
                  {links.map(([to, label]) => (
                    <li key={to}>
                      <Link to={to} current={isNavActive(to, path)}>
                        {label}
                      </Link>
                    </li>
                  ))}
                  {links === GROUPS[GROUPS.length - 1] && <li><WikiLink>Help</WikiLink></li>}
                </ul>
              ))}
            </nav>
          )}
          {!signedOut && <Account />}
          <ThemeSwitch />
        </div>
        <main id="main" tabIndex={-1} ref={main}>
          {children}
        </main>
      </div>
    </>
  );
}
