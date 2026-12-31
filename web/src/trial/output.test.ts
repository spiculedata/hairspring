import { describe, expect, it } from 'vitest';
import { findLines, OUTPUT_MAX_CHARS, OUTPUT_MAX_LINES, prepareAt, prepareTail } from './output';

describe('findLines', () => {
  it('returns the indexes of lines containing the query, ignoring case', () => {
    expect(findLines(['Alpha', 'beta', 'ALPHA beta'], 'alpha')).toEqual([0, 2]);
  });

  it('matches nothing for an empty query', () => {
    expect(findLines(['a', 'b'], '')).toEqual([]);
  });

  it('treats the query as plain text, not a pattern', () => {
    expect(findLines(['a.c', 'abc'], 'a.c')).toEqual([0]);
  });
});

describe('prepareTail', () => {
  it('keeps a short output whole, one entry per line, without the empty piece after the last newline', () => {
    expect(prepareTail('a\nb\n')).toEqual({ lines: ['a', 'b'], charsDropped: 0, linesDropped: 0, linesAfter: 0, firstLine: 1 });
    expect(prepareTail('no newline')).toEqual({ lines: ['no newline'], charsDropped: 0, linesDropped: 0, linesAfter: 0, firstLine: 1 });
    expect(prepareTail('')).toEqual({ lines: [], charsDropped: 0, linesDropped: 0, linesAfter: 0, firstLine: 1 });
  });

  it('keeps the end of a large output, counts what it dropped, and never holds more than the cap', () => {
    const big = 'x'.repeat(10 * 1024 * 1024);
    const t = prepareTail(big);
    expect(t.lines.join('').length).toBeLessThanOrEqual(OUTPUT_MAX_CHARS);
    expect(t.charsDropped).toBe(big.length - OUTPUT_MAX_CHARS);
  });

  it('keeps the last lines when there are more than it shows, and says how many it left out', () => {
    const many = Array.from({ length: OUTPUT_MAX_LINES + 50 }, (_, i) => `l${i}`).join('\n');
    const t = prepareTail(many);
    expect(t.lines).toHaveLength(OUTPUT_MAX_LINES);
    expect(t.lines.at(-1)).toBe(`l${OUTPUT_MAX_LINES + 49}`);
    expect(t.linesDropped).toBe(50);
    expect(t.firstLine).toBe(51);
  });

  it('does not start in the middle of a surrogate pair', () => {
    const text = `${'a'.repeat(OUTPUT_MAX_CHARS - 1)}${String.fromCodePoint(0x1f600)}`;
    const t = prepareTail(`${'b'}${text}`);
    expect(t.lines.join('')).not.toMatch(/^[\udc00-\udfff]/);
  });
});

describe('prepareAt', () => {
  const numbered = (n: number, pad = '') => Array.from({ length: n }, (_, i) => `l${i + 1}${pad}`).join('\n');
  const lineAt = (t: ReturnType<typeof prepareAt>, n: number) => t.lines[n - t.firstLine];

  it('shows the end of the output when the line is in it', () => {
    const text = numbered(OUTPUT_MAX_LINES + 50);
    expect(prepareAt(text, OUTPUT_MAX_LINES)).toEqual(prepareTail(text));
    expect(prepareAt('a\nb\n', 9)).toEqual(prepareTail('a\nb\n'));
  });

  it('shows the lines around one that the end leaves out, under its own number, and counts the rest', () => {
    const t = prepareAt(numbered(10_000), 3000);
    expect(lineAt(t, 3000)).toBe('l3000');
    expect(t.lines.length).toBeLessThanOrEqual(OUTPUT_MAX_LINES);
    expect(t.linesDropped + t.lines.length + t.linesAfter).toBe(10_000);
    expect(prepareAt(numbered(10_000), 1).firstLine).toBe(1);
  });

  it('numbers lines right after a cut by characters, and stays within the character cap', () => {
    const text = numbered(200, 'x'.repeat(1000));
    const tail = prepareTail(text);
    expect(tail.lines.at(-1)).toMatch(/^l200x/);
    expect(tail.firstLine + tail.lines.length - 1).toBe(200);
    const t = prepareAt(text, 20);
    expect(lineAt(t, 20)).toMatch(/^l20x/);
    expect(t.lines.join('').length).toBeLessThanOrEqual(OUTPUT_MAX_CHARS);
  });

  it('shows the whole of a line that the end of the output holds only a part of', () => {
    const text = `start\nbegin${'x'.repeat(OUTPUT_MAX_CHARS)}`;
    expect(lineAt(prepareAt(text, 2), 2)).toMatch(/^begin/);
  });
});
