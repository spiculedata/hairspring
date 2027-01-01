import { describe, expect, it } from 'vitest';
import { buildExperiment, emptyInput, type ExperimentInput } from './buildExperiment';
import { LIMITS } from './experimentFixtures';

const input = (change: Partial<ExperimentInput> = {}): ExperimentInput => ({ ...emptyInput(LIMITS), program: '/bin/ls', text: 'half way', ...change });
const build = (change: Partial<ExperimentInput>, limits = LIMITS) => buildExperiment(16, input(change), limits);
const at = { after_line: { text: 'half way', occurrence: 1 } };

describe('buildExperiment', () => {
  it('sends the program and each argument as typed, with the limits', () => {
    expect(build({ program: '/bin/sh', args: '-c\n  echo "a  b" | wc\n\n' })).toEqual({
      ok: true,
      body: { trial: 16, at, command: ['/bin/sh', '-c', '  echo "a  b" | wc'], time_ms: 5000, output_kib: 64 },
    });
  });

  it('sends a file with no limits, which the server refuses there', () => {
    expect(build({ what: 'copy', path: '/data/a b', by: 'count', count: '5,000', time: 'x' })).toEqual({ ok: true, body: { trial: 16, at: { branches: 5000 }, copy: '/data/a b' } });
  });

  it('names the service of a project, for a command and for a file', () => {
    expect(buildExperiment(16, input(), LIMITS, 'db')).toMatchObject({ ok: true, body: { service: 'db', command: ['/bin/ls'] } });
    expect(buildExperiment(16, input({ what: 'copy', path: '/a' }), LIMITS, 'db')).toEqual({ ok: true, body: { trial: 16, at, service: 'db', copy: '/a' } });
  });

  it.each(['command', 'copy'] as const)('asks for the service of a project before a %s is sent', (what) => {
    const built = buildExperiment(16, input({ what, path: '/a' }), LIMITS, '');
    expect(built.ok ? {} : built.errors).toEqual({ service: 'Choose a service' });
  });

  it('starts within limits that are lower than its own', () => {
    expect(emptyInput({ ...LIMITS, max_time_ms: 100, max_output_kib: 8 })).toMatchObject({ time: '100', output: '8' });
  });

  it.each<[Partial<ExperimentInput>, string]>([
    [{ program: ' ' }, 'program'],
    [{ args: 'a\n'.repeat(64) }, 'args'],
    [{ time: '0' }, 'time'],
    [{ time: '10001' }, 'time'],
    [{ output: '257' }, 'output'],
    [{ output: '' }, 'output'],
    [{ what: 'copy', path: 'etc/passwd' }, 'path'],
    [{ text: '' }, 'text'],
    [{ occurrence: '0' }, 'occurrence'],
    [{ by: 'count', count: '' }, 'count'],
  ])('refuses %j at its own field', (change, field) => {
    const built = build(change);
    expect(built.ok ? [] : Object.keys(built.errors)).toEqual([field]);
  });

  it('takes 63 arguments', () => {
    expect(build({ args: 'a\n'.repeat(63) }).ok).toBe(true);
  });
});
