/**
 * Getting kept output ready to show. The server already keeps at most a 64 KiB tail per stream, but a worker's record
 * is not trusted to have done that, so the page bounds what it renders itself: the last 64 Ki characters, in at most the
 * last 2,000 lines. The cost is set by those caps and not by the size of the input, and what was left out is counted so
 * the page can say so.
 */

/** Characters of output that are ever rendered. */
export const OUTPUT_MAX_CHARS = 64 * 1024;
/** Lines of output that are ever rendered, counted from the end. */
export const OUTPUT_MAX_LINES = 2000;
/** Characters of one line shown before GuestText cuts it. */
export const OUTPUT_LINE_CHARS = 2000;

const LOW_SURROGATE = /^[\udc00-\udfff]/;

export interface PreparedTail {
  readonly lines: readonly string[];
  /** Characters cut from the front to stay within the character cap. */
  readonly charsDropped: number;
  /** Whole lines cut from the front to stay within the line cap. */
  readonly linesDropped: number;
  /** Lines after the last one shown; only a view of a chosen line leaves any out. */
  readonly linesAfter: number;
  /** The number of the first line shown, counting the whole kept text from 1. */
  readonly firstLine: number;
}

/** Indexes of the lines that contain `query`, compared as plain text without regard to case. An empty query matches nothing. */
export function findLines(lines: readonly string[], query: string): number[] {
  if (query === '') return [];
  const needle = query.toLowerCase();
  return lines.flatMap((line, i) => (line.toLowerCase().includes(needle) ? [i] : []));
}

/** The text as lines, without the empty piece after a final newline: the server's search numbers them the same way. */
function splitLines(text: string): string[] {
  const pieces = text.split('\n');
  if (pieces.at(-1) === '') pieces.pop();
  return pieces;
}

function countNewlines(text: string, end: number): number {
  let count = 0;
  for (let at = text.indexOf('\n'); at >= 0 && at < end; at = text.indexOf('\n', at + 1)) count += 1;
  return count;
}

/** The end of the output, within the caps. */
export function prepareTail(text: string): PreparedTail {
  const start = Math.max(0, text.length - OUTPUT_MAX_CHARS);
  let kept = text.slice(start);
  // A cut that lands inside a surrogate pair would leave half a character at the front.
  const split = LOW_SURROGATE.test(kept);
  if (split) kept = kept.slice(1);
  const charsDropped = start + (split ? 1 : 0);
  const pieces = splitLines(kept);
  const linesDropped = Math.max(0, pieces.length - OUTPUT_MAX_LINES);
  const firstLine = countNewlines(text, charsDropped) + linesDropped + 1;
  return { lines: pieces.slice(linesDropped), charsDropped, linesDropped, linesAfter: 0, firstLine };
}

/**
 * The output around line `line`, within the same caps: the end of the output when the line is in it, otherwise the lines
 * before and after it. A line the output does not have leaves the end.
 */
export function prepareAt(text: string, line: number): PreparedTail {
  const tail = prepareTail(text);
  const isWhole = (tail.charsDropped === 0 || line > tail.firstLine) && line >= tail.firstLine;
  if (isWhole) return tail;
  const all = splitLines(text);
  const at = line - 1;
  let [from, to, chars] = [at, at + 1, all[at].length];
  for (let step = 1; step <= OUTPUT_MAX_LINES / 2; step += 1) {
    const [above, below] = [all[at - step], all[at + step]];
    if (above !== undefined && from === at - step + 1 && chars + above.length <= OUTPUT_MAX_CHARS) {
      from -= 1;
      chars += above.length;
    }
    if (below !== undefined && to === at + step && to - from < OUTPUT_MAX_LINES && chars + below.length <= OUTPUT_MAX_CHARS) {
      to += 1;
      chars += below.length;
    }
  }
  return { lines: all.slice(from, to), charsDropped: 0, linesDropped: from, linesAfter: all.length - to, firstLine: from + 1 };
}
