import { describe, expect, it } from 'vitest';
import {
  columnBudgetPx as trialBudgetPx,
  COLUMN_WIDTHS_PX as TRIAL_WIDTHS,
  FLEXIBLE_COLUMN as TRIAL_FLEXIBLE,
  FLEXIBLE_MIN_PX as TRIAL_FLEXIBLE_MIN_PX,
} from '../seeds/columns';
import { readSource } from '../readSource';
import { statusLabel } from '../wording';
import {
  COLUMN_KEYS,
  COLUMN_WIDTHS_PX,
  CONTENT_WIDTH_PX,
  FLEXIBLE_COLUMN,
  FLEXIBLE_MIN_PX,
  MAIN_GUTTER_PX,
  MAIN_MAX_WIDTH_PX,
  SCROLLBAR_PX,
  TABLE_BOX_BORDER_PX,
  columnBudgetPx,
} from './columns';

const stylesCss = readSource('styles.css');
const explorerCss = readSource('explorer/explorer.css');

describe('the page widths the column budgets rest on, read from the stylesheets', () => {
  it('main is 1080px wide with 24px gutters in a window of 1280px, and wider in a wider one', () => {
    expect(/main\s*\{[^}]*max-width:\s*1440px/.test(stylesCss)).toBe(true);
    expect(readSource('shell/shell.css')).toContain('grid-template-columns: 12.5rem minmax(0, 1fr)');
    expect(1280 - 12.5 * 16).toBe(MAIN_MAX_WIDTH_PX);
    expect(/main\s*\{[^}]*padding:\s*1rem 24px/.test(stylesCss)).toBe(true);
    expect(MAIN_MAX_WIDTH_PX).toBe(1080);
    expect(MAIN_GUTTER_PX).toBe(24);
    expect(CONTENT_WIDTH_PX).toBe(1080 - 2 * 24);
  });

  it('the scroll box has a 1px border on each side', () => {
    expect(/\.table-scroll\s*\{[^}]*border:\s*1px solid/.test(explorerCss)).toBe(true);
    expect(TABLE_BOX_BORDER_PX).toBe(2);
  });
});

describe('property table column budget', () => {
  it('has six columns, one of which takes the width that is left', () => {
    expect(COLUMN_KEYS).toHaveLength(6);
    expect(COLUMN_KEYS).toContain(FLEXIBLE_COLUMN);
    expect(COLUMN_WIDTHS_PX[FLEXIBLE_COLUMN]).toBeUndefined();
  });

  it('fits inside the scroll box even when a classic page scrollbar narrows it, so the table scrolls only in a narrower window', () => {
    expect(SCROLLBAR_PX).toBeGreaterThanOrEqual(15);
    expect(columnBudgetPx()).toBeLessThanOrEqual(CONTENT_WIDTH_PX - TABLE_BOX_BORDER_PX - SCROLLBAR_PX);
  });

  it('gives every fixed column a usable width, and the rate column the most room', () => {
    for (const key of COLUMN_KEYS) {
      if (key !== FLEXIBLE_COLUMN) expect(COLUMN_WIDTHS_PX[key]).toBeGreaterThanOrEqual(72);
    }
    expect(COLUMN_WIDTHS_PX.rate).toBeGreaterThanOrEqual(260);
    expect(FLEXIBLE_MIN_PX).toBeGreaterThanOrEqual(160);
  });
});

describe('the status column shows every status label whole', () => {
  // A conservative width: 0.6em per character, plus the cell's 8px padding each side.
  const EM_PER_CHAR = 0.6;
  const PAD_PX = 16;
  // The badge is 12px text with its mark (one character and a .3em gap), and .5rem padding and a 1px border each side.
  const BADGE_PX = 12;
  const BADGE_CHROME_PX = 18;
  const longest = (['violation', 'unmet', 'unrated', 'pass'] as const).map((s) => `m ${statusLabel(s)}`).sort((a, b) => b.length - a.length)[0];
  const badgeWidth = longest.length * EM_PER_CHAR * BADGE_PX + BADGE_CHROME_PX;

  it('is wide enough for the longest label on a desktop', () => {
    expect(badgeWidth + PAD_PX).toBeLessThanOrEqual(COLUMN_WIDTHS_PX.status ?? 0);
  });

  it('is wide enough on a phone, where the stylesheet sets the first column in rem', () => {
    const m = /table\.props col:nth-child\(1\) \{ width: ([\d.]+)rem/.exec(explorerCss);
    expect(m).not.toBeNull();
    expect(badgeWidth + PAD_PX).toBeLessThanOrEqual(Number(m![1]) * 16);
  });

  it('keeps the phone table as wide as its three columns', () => {
    const rem = (re: RegExp) => Number(re.exec(explorerCss)![1]);
    const sum = rem(/col:nth-child\(1\) \{ width: ([\d.]+)rem/) + rem(/col:nth-child\(3\) \{ width: ([\d.]+)rem/) + rem(/col:nth-child\(4\) \{ width: ([\d.]+)rem/);
    expect(rem(/width: ([\d.]+)rem; \}\n\s*table\.props col:nth-child\(1\)/)).toBeCloseTo(sum, 5);
  });
});

describe('numbers are never clipped in the property table', () => {
  // A conservative width: 0.6em per digit and 0.3em per comma at the 15px body size, plus the cell's 8px padding each side.
  const widthOf = (n: number): number => {
    const text = n.toLocaleString('en-US');
    const digits = text.replace(/,/g, '').length;
    return Math.ceil((digits * 0.6 + (text.length - digits) * 0.3) * 15) + 16;
  };

  it('gives the evaluations column room for a nine-digit count, so 1,200,000 is shown whole', () => {
    expect(widthOf(1_200_000)).toBeLessThanOrEqual(COLUMN_WIDTHS_PX.evals ?? 0);
    expect(widthOf(999_999_999)).toBeLessThanOrEqual(COLUMN_WIDTHS_PX.evals ?? 0);
  });
});

describe('trial table column budget', () => {
  it('has one column that takes the width that is left, and fits inside the box with a classic scrollbar', () => {
    expect(TRIAL_WIDTHS[TRIAL_FLEXIBLE]).toBeUndefined();
    expect(TRIAL_FLEXIBLE_MIN_PX).toBeGreaterThanOrEqual(160);
    expect(trialBudgetPx()).toBeLessThanOrEqual(CONTENT_WIDTH_PX - TABLE_BOX_BORDER_PX - SCROLLBAR_PX);
  });
});
