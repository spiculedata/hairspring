export interface NavItem {
  /** The id of the heading the item leads to. */
  readonly id: string;
  readonly label: string;
}

const TIMELINE: NavItem = { id: 'timeline-title', label: 'What happened' };

const NEEDS_DETAIL: readonly NavItem[] = [
  { id: 'witness-title', label: 'Witness' },
  { id: 'threads-title', label: 'Threads' },
  { id: 'procs-title', label: 'Processes' },
  { id: 'health-title', label: 'Event health' },
];

const EXPERIMENTS: NavItem = { id: 'experiments-title', label: 'Experiments' };

const ALWAYS: readonly NavItem[] = [
  { id: 'schedule-title', label: 'Schedule' },
  { id: 'output-title', label: 'Output' },
];

const ABOUT: NavItem = { id: 'about-title', label: 'About this page' };

/** The sections of the page in the order they appear; the four that need kept detail are left out when none was kept, the first when nothing happened to a service, and the experiments for a caller who may not make them. */
export function navItems(hasDetail: boolean, hasTimeline = false, hasExperiments = false): readonly NavItem[] {
  return [...(hasTimeline ? [TIMELINE] : []), ...(hasDetail ? NEEDS_DETAIL : []), ...ALWAYS, ...(hasExperiments ? [EXPERIMENTS] : []), ABOUT];
}
