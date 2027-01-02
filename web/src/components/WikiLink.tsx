import type { ReactNode } from 'react';

const WIKI = 'https://github.com/spiculedata/hairspring/wiki';

/**
 * A page of the public wiki, in a new tab, so that what is open here stays. The server tells browsers to send no referrer, and
 * the link says it again, so the wiki does not learn the address of this server.
 */
export function WikiLink({ page = '', children }: { page?: string; children: ReactNode }) {
  return (
    <a href={page === '' ? WIKI : `${WIKI}/${page}`} target="_blank" rel="noopener noreferrer">
      {children}
      <span className="sr-only"> (opens in a new tab)</span>
    </a>
  );
}
