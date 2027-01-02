export interface NavItem {
  /** The id of the heading the item leads to. */
  readonly id: string;
  readonly label: string;
}

/** The sections a page can have, in the order in which they stand: what was recorded, then what can be done. */
const SECTIONS = {
  witness: { id: 'witness-title', label: 'Failing property' },
  timeline: { id: 'timeline-title', label: 'What happened' },
  steps: { id: 'steps-heading', label: 'Steps' },
  end: { id: 'steps-heading', label: 'End of the trial' },
  output: { id: 'output-title', label: 'Output' },
  checks: { id: 'checks-heading', label: 'Checks' },
  experiments: { id: 'experiments-title', label: 'Experiments' },
  more: { id: 'more-title', label: 'More about this trial' },
  again: { id: 'again-title', label: 'Run it again' },
  confirmation: { id: 'confirmation-heading', label: 'Confirmation' },
} as const satisfies Record<string, NavItem>;

export type SectionName = keyof typeof SECTIONS;

export const navItems = (has: Partial<Record<SectionName, boolean>>): readonly NavItem[] =>
  (Object.keys(SECTIONS) as SectionName[]).filter((name) => has[name] === true).map((name) => SECTIONS[name]);

/** Headings that an address can name and the list does not: in a part that is closed, or of a section that had another name. */
const ALSO: Readonly<Record<string, string>> = {
  'threads-title': 'threads-title',
  'procs-title': 'procs-title',
  'health-title': 'health-title',
  'schedule-title': 'schedule-title',
  'about-title': 'more-title',
};
/** The heading that a fragment names; undefined for one that is no section of this page. */
export const sectionFor = (fragment: string, items: readonly NavItem[]): string | undefined =>
  items.some((i) => i.id === fragment) ? fragment : Object.hasOwn(ALSO, fragment) ? ALSO[fragment] : undefined;
