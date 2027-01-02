import type { Route } from './router';

const PRODUCT = 'Hairspring';

function heading(route: Route): string {
  switch (route.name) {
    case 'overview':
      return 'Overview';
    case 'runs':
      return 'Runs';
    case 'start':
      return 'Start a run';
    case 'run':
      return `Run ${route.id}`;
    case 'seeds':
      return `Seeds of run ${route.id}`;
    case 'trial':
      return `Trial ${route.seq} of run ${route.id}`;
    case 'seed':
      return `Seed ${route.seed} of run ${route.id}`;
    case 'failures':
      return 'Failures';
    case 'failure':
      return `Failure ${route.id}`;
    case 'targets':
      return 'Targets';
    case 'target':
      return `Target ${route.target}`;
    case 'workers':
      return 'Workers';
    case 'glossary':
      return 'Glossary';
    case 'compare':
      return 'Compare two runs';
    case 'notfound':
      return 'No such page';
  }
}

/** Of every page while a token is asked for. */
export const SIGN_IN_TITLE = `Sign in · ${PRODUCT}`;

/**
 * The document title of a page: what it is about, then the product name, so tabs and history entries are told apart. `subject` is
 * the name of the target, which comes first because a browser cuts the end.
 */
export function pageTitle(route: Route, subject?: string): string {
  return `${subject === undefined ? '' : `${subject} · `}${heading(route)} · ${PRODUCT}`;
}
