import { describe, expect, it } from 'vitest';
import { navItems, sectionFor } from './navItems';

describe('navItems', () => {
  it('lists the sections that are there, in page order: what was recorded, then what can be done', () => {
    const all = navItems({ confirmation: true, again: true, more: true, experiments: true, checks: true, output: true, timeline: true, witness: true });
    expect(all.map((i) => i.id)).toEqual(['witness-title', 'timeline-title', 'output-title', 'checks-heading', 'experiments-title', 'more-title', 'again-title', 'confirmation-heading']);
  });

  it('has nothing for a section that is not there', () => {
    expect(navItems({ output: true, checks: false }).map((i) => i.id)).toEqual(['output-title']);
  });

  it('calls the end of a program what its heading calls it, and not steps', () => {
    expect(navItems({ end: true })).toEqual([{ id: 'steps-heading', label: 'End of the trial' }]);
  });
});

describe('sectionFor', () => {
  const items = navItems({ output: true });
  it.each([
    ['output-title', 'output-title'],
    ['threads-title', 'threads-title'],
    ['schedule-title', 'schedule-title'],
    ['about-title', 'more-title'],
    ['main', undefined],
    ['toString', undefined],
  ])('takes an address that names %s to %s', (fragment, id) => expect(sectionFor(fragment, items)).toBe(id));
});
