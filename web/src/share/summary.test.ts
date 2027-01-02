import { describe, expect, it } from 'vitest';
import { trialRow } from '../trial/fixtures';
import type { FailureSummary } from '../types';
import { failureSummary, trialSummary, type TrialSummaryInput } from './summary';

const LINK = 'https://hairspring.example/runs/run_1/trials/16';

const input = (over: Partial<TrialSummaryInput> = {}): TrialSummaryInput => ({
  runId: 'run_0123456789abcdef',
  trial: trialRow(),
  link: LINK,
  completionLabel: 'complete',
  stoppedAtFirstFailure: false,
  ...over,
});

const failure = (over: Partial<FailureSummary> = {}): FailureSummary => ({
  id: 'f_abc',
  run_id: 'run_0123456789abcdef',
  target: 'seats',
  message: 'GUEST-MESSAGE oversold seat 12',
  original_len: 12,
  shrunk_len: 3,
  bundle_hash: 'ab'.repeat(32),
  created_at: 1,
  ...over,
});

describe('trialSummary', () => {
  it('gives the seed, the run, the trial, the failing property and the link, as plain lines', () => {
    const s = trialSummary(input());
    expect(s).toContain('Seed 1016 failed');
    expect(s).toContain('Run: run_0123456789abcdef');
    expect(s).toContain('Trial: 16');
    expect(s).toContain('First failing property: `wal.no-lost-commit`');
    expect(s).toContain(`Link: ${LINK}`);
    expect(s.split('\n').length).toBeLessThan(12);
  });

  it('says how many more properties failed, and says so when the count is not known', () => {
    expect(trialSummary(input({ trial: trialRow({ failing_count: 3 }) }))).toContain('Failing properties: 3');
    expect(trialSummary(input({ trial: trialRow({ digest_unreadable: true, failing_count: 0, guest: { reason: '', failing_ids: [] } }) }))).toContain('Failing properties: not known');
  });

  it('says a run that stopped at its first failure gives no rate', () => {
    expect(trialSummary(input({ stoppedAtFirstFailure: true }))).toContain('not a rate');
    expect(trialSummary(input())).not.toContain('not a rate');
  });

  it('says what failed and in which target, each on one line', () => {
    const t = trialRow({ guest: { reason: 'order 17 was paid twice\nforged: x\r\n\n# y', failing_ids: [] }, failing_count: 0 });
    const lines = trialSummary(input({ trial: t, target: 'shop' })).split('\n');
    expect(lines.slice(1, 3)).toEqual(['What failed: `order 17 was paid twice\\u{A}forged: x\\u{D}\\u{A}\\u{A}# y`', 'Target: shop']);
  });

  it('says nothing of what failed for a trial that did not, or that gives no reason', () => {
    const t = { failing_count: 0, guest: { reason: 'timed out', failing_ids: [] } };
    expect(trialSummary(input({ trial: trialRow({ ...t, verdict: 'inconclusive', class: 'inconclusive' }) }))).not.toContain('What failed');
    for (const reason of ['', '  ']) expect(trialSummary(input({ trial: trialRow({ ...t, guest: { reason, failing_ids: [] } }) }))).not.toContain('What failed');
  });

  it('takes no count of reruns from a trial, as the text is all its program wrote', () => {
    const reason = `property violated at sched-seed 3 (x); ${'reproduced'} 0/3`;
    const t = trialRow({ guest: { reason, failing_ids: [] }, failing_count: 0 });
    expect(trialSummary(input({ trial: t })).split('\n')[1]).toBe(`What failed: \`${reason}\``);
  });

  it('counts no failing properties for a program that reports none', () => {
    expect(trialSummary(input({ trial: trialRow({ guest: { reason: 'exit code 1', failing_ids: [] }, failing_count: 0 }) }))).not.toContain('Failing properties');
  });

  it('escapes a hostile property id and cuts a long one', () => {
    const hostile = `a\u001b[31m<script>‮\nforged: line${'x'.repeat(1000)}`;
    const s = trialSummary(input({ trial: trialRow({ guest: { reason: '', failing_ids: [hostile] } }) }));
    expect(s).toContain('\\u{1B}');
    expect(s).toContain('\\u{202E}');
    expect(s).toContain('\\u{A}');
    expect(s).not.toMatch(/[\u0000-\u0009\u000b-\u001f\u007f‮]/);
    expect(s.split('\n').filter((l) => l.startsWith('forged')).length).toBe(0);
    expect(s.length).toBeLessThan(800);
  });

  it('never says reproduced or confirmed', () => {
    expect(trialSummary(input())).not.toMatch(/reproduced|confirmed/i);
  });
});

describe('failureSummary', () => {
  it('leaves the steps out for a failure that has none', () => {
    const s = failureSummary({ record: { ...failure(), original_len: 0, shrunk_len: 0 }, link: 'https://hairspring.example/failures/f_abc' });
    expect(s).not.toContain('steps');
  });

  it('gives the target, run, failure, step counts, bundle hash and the link', () => {
    const s = failureSummary({ record: failure(), link: 'https://hairspring.example/failures/f_abc' });
    expect(s).toContain('Target: seats');
    expect(s).toContain('Run: run_0123456789abcdef');
    expect(s).toContain('Failure: f_abc');
    expect(s).toContain('Shortest failing steps: 3 (from 12)');
    expect(s).toContain(`Bundle hash: ${'ab'.repeat(32)}`);
    expect(s).toContain('Link: https://hairspring.example/failures/f_abc');
  });

  it('says what failed first and at which seed, without the frame of the backend', () => {
    const word = 'reproduced';
    const message = (count: string) => `property violated at sched-seed 3 (always 'paid_once' was false 1 time(s)); ${word} ${count}`;
    const first = (count: string) => failureSummary({ record: failure({ message: message(count) }), seed: '3', link: 'x' }).split('\n').slice(1, 3);
    expect(first('3/3')).toEqual(["What failed: `always 'paid_once' was false 1 time(s)`", 'Seed: 3']);
    expect(first('0/3 - not reproducible')[0]).toBe("What failed: `always 'paid_once' was false 1 time(s)` (failed in the same way in 0 of 3 reruns)");
  });

  it('cuts a long message, also one that only its escapes make long, and still ends the code', () => {
    for (const message of ['x'.repeat(5000), '\u0007'.repeat(5000), '`'.repeat(5000), '`x'.repeat(2500)]) {
      const s = failureSummary({ record: failure({ message }), link: 'x' });
      const line = s.split('\n')[1];
      expect(s.length).toBeLessThan(3500);
      expect(line).toMatch(/^What failed: (`+) ?[^]*… ?\1$/);
    }
  });

  it('writes out what could move or hide text: controls, line ends and marks of direction', () => {
    const s = failureSummary({ record: failure({ message: 'a\u001b[31mb\u202ec\u2028d\u200be\u0000f\u0085g' }), link: 'x' });
    expect(s).not.toMatch(/[\u0000-\u0009\u000b-\u001f\u007f-\u009f\u200b-\u200f\u2028-\u202e]/);
    expect(s.split('\n')[1]).toContain('\\u{1B}[31mb\\u{202E}c\\u{2028}d');
  });

  it('takes where the failure stands now before what the record had', () => {
    const record = failure({ finding: { status: 'candidate', checks: 0, environment_pinned: false } });
    expect(failureSummary({ record, finding: 'confirmed', link: 'x' })).toContain('Confirmation: Confirmed');
    expect(failureSummary({ record, finding: 'newer', link: 'x' })).not.toContain('Confirmation');
  });

  it('says where the failure stands only when the server said, in the server wording', () => {
    expect(failureSummary({ record: failure(), link: 'x' })).not.toMatch(/Confirmation/);
    const withFinding = failure({ finding: { status: 'candidate', checks: 0, environment_pinned: false } });
    expect(failureSummary({ record: withFinding, link: 'x' })).toContain('Confirmation: Candidate');
    expect(failureSummary({ record: failure(), link: 'x' })).not.toMatch(/confirmed|reproduced/i);
  });

  it('escapes a hostile target name', () => {
    const s = failureSummary({ record: failure({ target: 'a\u001bb\nforged: x' }), link: 'x' });
    expect(s).toContain('\\u{1B}');
    expect(s.split('\n').filter((l) => l.startsWith('forged')).length).toBe(0);
  });
});
