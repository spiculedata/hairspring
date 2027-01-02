import { describe, expect, it } from 'vitest';
import { trialRow } from '../trial/fixtures';
import { codeSpan } from './markdown';
import { failureSummary, trialSummary } from './summary';

/** What a reader of Markdown sees of one line, by the rule of CommonMark for code spans: the code, and the text that is not code. */
function read(line: string): { code: string[]; rest: string } {
  const code: string[] = [];
  let rest = '';
  let at = 0;
  while (at < line.length) {
    const open = /^`+/.exec(line.slice(at))?.[0];
    if (open === undefined) {
      rest += line[at];
      at += 1;
      continue;
    }
    const from = at + open.length;
    const close = [...line.slice(from).matchAll(/`+/g)].find((m) => m[0].length === open.length);
    if (close === undefined) {
      rest += open;
      at = from;
      continue;
    }
    const inner = line.slice(from, from + close.index);
    code.push(/^ .* $/.test(inner) && inner.trim() !== '' ? inner.slice(1, -1) : inner);
    at = from + close.index + open.length;
  }
  return { code, rest };
}

const HOSTILE: ReadonlyArray<readonly [string, string]> = [
  ['a mention', '@example-owner please look'],
  ['a team mention', 'cc @example-org/admins'],
  ['an issue', 'fixes #12 and example/repo#3'],
  ['a link', '[the log](https://example.com/?q=1)'],
  ['a bare address', 'see https://example.com/x'],
  ['an autolink', '<https://example.com>'],
  ['a picture', '![x](https://example.com/p.png)'],
  ['HTML', '<img src="https://example.com/p.png"><details open><b>x</b>'],
  ['an HTML comment', 'a <!-- hides the rest'],
  ['a code span that ends early', 'a` @example-owner `b'],
  ['a code fence', '``` @example-owner'],
  ['a longer fence', '````` ` `` ``` x `````'],
  ['backticks alone', '``'],
  ['a backtick at the start', '`x'],
  ['a backtick at the end', 'x`'],
  ['a backslash before a backtick', 'x\\` @example-owner'],
  ['spaces at the ends', ' x '],
  ['emphasis and a strike', '**x** ~~y~~ _z_'],
  ['a table cell', 'a | b'],
];

describe('codeSpan', () => {
  it.each(HOSTILE)('keeps %s as plain text, all of it', (_, text) => {
    expect(read(`Before: ${codeSpan(text)}`)).toEqual({ code: [text], rest: 'Before: ' });
  });

  it('keeps every mix of backticks and spaces inside one span', () => {
    const marks = ['`', ' ', 'a', '``'];
    for (const a of marks) for (const b of marks) for (const c of marks) for (const d of marks) {
      const text = `${a}${b}${c}${d}`;
      if (text.trim() !== '') expect(read(codeSpan(text)), JSON.stringify(text)).toEqual({ code: [text], rest: '' });
    }
  });
});

describe('a summary, where it is pasted', () => {
  it.each(HOSTILE)('has a property id with %s only as code', (_, id) => {
    const trial = trialRow({ guest: { reason: '', failing_ids: [id] } });
    const s = trialSummary({ runId: 'run_1', trial, link: 'https://hairspring.example/x', completionLabel: 'complete', stoppedAtFirstFailure: false });
    const line = s.split('\n').find((l) => l.startsWith('First failing property: ')) ?? '';
    expect(read(line)).toEqual({ code: [id], rest: 'First failing property: ' });
  });

  it.each(HOSTILE)('has a message with %s only as code', (_, message) => {
    const trial = trialRow({ guest: { reason: message, failing_ids: [] } });
    const record = { id: 'f_1', run_id: 'run_1', target: 'shop', message, original_len: 0, shrunk_len: 0, bundle_hash: 'ab', created_at: 1 };
    const link = 'https://hairspring.example/x';
    for (const s of [trialSummary({ runId: 'run_1', trial, link, completionLabel: 'complete', stoppedAtFirstFailure: false }), failureSummary({ record, link })]) {
      expect(read(s.split('\n')[1])).toEqual({ code: [message], rest: 'What failed: ' });
    }
  });
});
