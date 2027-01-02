/**
 * Text that somebody else wrote, as a Markdown code span: where it is pasted it is shown as it is, so it can notify nobody,
 * load no picture, link nowhere, and be no HTML. The fence is longer than any row of backticks inside, so the text cannot
 * end the span. `text` must be one line: a blank line would end the span.
 */
export function codeSpan(text: string): string {
  const longest = Math.max(0, ...(text.match(/`+/g) ?? []).map((run) => run.length));
  const fence = '`'.repeat(longest + 1);
  // One space at each end is taken off again when the span is shown; it keeps a backtick at the edge apart from the fence.
  const pad = /^[` ]|[` ]$/.test(text) ? ' ' : '';
  return `${fence}${pad}${text}${pad}${fence}`;
}
