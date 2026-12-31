import type { ReactNode } from 'react';
import { Link } from './Layout';

export interface Crumb {
  readonly label: ReactNode;
  /** Where the crumb leads. The last crumb is the page itself and has none. */
  readonly to?: string;
}

/**
 * Where this page sits, from its section down to itself. It is the way back on every page below a section, always in the
 * same place above the heading, so a reader who arrived by a link can still go up one step at a time.
 */
export function Crumbs({ trail }: { trail: readonly Crumb[] }) {
  return (
    <nav className="crumbs" aria-label="Breadcrumb">
      <ol>
        {trail.map((c, i) => (
          <li key={i} aria-current={i === trail.length - 1 ? 'page' : undefined}>
            {c.to === undefined ? <span>{c.label}</span> : <Link to={c.to}>{c.label}</Link>}
          </li>
        ))}
      </ol>
    </nav>
  );
}
