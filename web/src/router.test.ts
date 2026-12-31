import { describe, expect, it } from 'vitest';
import { comparePath, failurePath, matchRoute, outputLineFromSearch, outputLinePath, seedPath, startPath, trialPath } from './router';

describe('the failures list route', () => {
  it('matches /failures, with or without a trailing slash, apart from one failure', () => {
    expect(matchRoute('/failures')).toEqual({ name: 'failures' });
    expect(matchRoute('/failures/')).toEqual({ name: 'failures' });
    expect(matchRoute('/failures/f_1')).toEqual({ name: 'failure', id: 'f_1' });
  });
  it('builds a failure path only from a plain id', () => {
    expect(failurePath('f_0123')).toBe('/failures/f_0123');
    expect(failurePath('../x')).toBeUndefined();
    expect(failurePath('a b')).toBeUndefined();
  });
});

describe('trial routes', () => {
  it('matches a trial by sequence number and a seed by its decimal string', () => {
    expect(matchRoute('/runs/run_0123/trials/16')).toEqual({ name: 'trial', id: 'run_0123', seq: '16' });
    expect(matchRoute('/runs/run_0123/seeds/18446744073709551615')).toEqual({ name: 'seed', id: 'run_0123', seed: '18446744073709551615' });
  });

  it('keeps the existing routes', () => {
    expect(matchRoute('/runs/run_0123')).toEqual({ name: 'run', id: 'run_0123' });
    expect(matchRoute('/failures/f1')).toEqual({ name: 'failure', id: 'f1' });
    expect(matchRoute('/')).toEqual({ name: 'overview' });
    expect(matchRoute('/runs')).toEqual({ name: 'runs' });
    expect(matchRoute('/runs/')).toEqual({ name: 'runs' });
  });

  it('is not found for a number that is not plain digits, or one that is too long to be a seed', () => {
    for (const p of ['/runs/r/trials/x', '/runs/r/trials/-1', '/runs/r/seeds/1e3', '/runs/r/trials/16/extra', `/runs/r/seeds/${'9'.repeat(21)}`]) {
      expect(matchRoute(p).name, p).toBe('notfound');
    }
  });
});

describe('the seed explorer route', () => {
  it('is a run id followed by seeds, with nothing after it', () => {
    expect(matchRoute('/runs/run_0123/seeds')).toEqual({ name: 'seeds', id: 'run_0123' });
    expect(matchRoute('/runs/run_0123/seeds/')).toEqual({ name: 'seeds', id: 'run_0123' });
  });

  it('checks the run id like the other run routes', () => {
    for (const p of ['/runs/a%20b/seeds', '/runs/a.b/seeds', `/runs/${'a'.repeat(65)}/seeds`, '/runs/run_0123/seed']) {
      expect(matchRoute(p).name, p).toBe('notfound');
    }
  });
});

describe('run ids on trial routes', () => {
  it('are checked like the paths builders check them', () => {
    for (const p of ['/runs/a%20b/trials/1', '/runs/a.b/seeds/1', `/runs/${'a'.repeat(65)}/trials/1`]) {
      expect(matchRoute(p).name, p).toBe('notfound');
    }
  });
});

describe('paths', () => {
  it('builds paths from validated pieces and refuses anything else', () => {
    expect(seedPath('run_0123', '1016')).toBe('/runs/run_0123/seeds/1016');
    expect(trialPath('run_0123', 16)).toBe('/runs/run_0123/trials/16');
    expect(seedPath('run_0123', '../x')).toBeUndefined();
    expect(seedPath('run 1', '1')).toBeUndefined();
    expect(trialPath('run_0123', -1)).toBeUndefined();
    expect(trialPath('run_0123', 1.5)).toBeUndefined();
  });
});

describe('glossary route', () => {
  it('matches /glossary exactly', () => {
    expect(matchRoute('/glossary')).toEqual({ name: 'glossary' });
    expect(matchRoute('/glossary/seed')).toEqual({ name: 'notfound' });
  });
});

describe('a line of a trial\'s output', () => {
  it('has an address that reads back as the same line', () => {
    const path = outputLinePath('run_1', 3, 'stderr', 12);
    expect(path).toBe('/runs/run_1/trials/3?stream=stderr&line=12');
    expect(outputLineFromSearch('?stream=stderr&line=12')).toEqual({ stream: 'stderr', line: 12 });
    expect(outputLinePath('run_1', 3, 'stderr', 12, 2)).toBe('/runs/run_1/trials/3?stream=stderr&line=12&service=2');
    expect(outputLineFromSearch('?stream=stderr&line=12&service=2')).toEqual({ stream: 'stderr', line: 12, service: 2 });
  });

  it('is not built or read from anything else', () => {
    expect(outputLinePath('../x', 3, 'stdout', 1)).toBeUndefined();
    expect(outputLinePath('run_1', 3, 'stdout', 0)).toBeUndefined();
    expect(outputLinePath('run_1', 3, 'stdout', 1, 0)).toBeUndefined();
    expect(outputLinePath('run_1', 3, 'stdout', 1, 33)).toBeUndefined();
    for (const bad of ['?stream=stdout&line=1&service=0', '?stream=stdout&line=1&service=33', '?stream=stdout&line=1&service=db', '', '?line=1', '?stream=x&line=1', '?stream=stdout', '?stream=stdout&line=0', '?stream=stdout&line=-1', '?stream=stdout&line=1e3', '?stream=stdout&line=9999999999']) {
      expect(outputLineFromSearch(bad), bad).toBeUndefined();
    }
  });
});

describe('comparePath', () => {
  it('has a route and an address that names each valid run', () => {
    expect(matchRoute('/compare')).toEqual({ name: 'compare' });
    expect(matchRoute('/compare/x')).toEqual({ name: 'notfound' });
    expect(comparePath('run_1', 'run_2')).toBe('/compare?a=run_1&b=run_2');
    expect(comparePath('run_1')).toBe('/compare?a=run_1');
    expect(comparePath(undefined, 'run_2')).toBe('/compare?b=run_2');
  });
  it('leaves out an id that is not one', () => {
    expect(comparePath('../x', 'run_2&a=y')).toBe('/compare');
  });
});

describe('the start route', () => {
  it('matches /start, and builds an address with the target as a query value', () => {
    expect(matchRoute('/start')).toEqual({ name: 'start' });
    expect(matchRoute('/start/x').name).toBe('notfound');
    expect(startPath()).toBe('/start');
    expect(startPath('lock-lease')).toBe('/start?target=lock-lease');
    expect(startPath('a&b=/../c')).toBe('/start?target=a%26b%3D%2F..%2Fc');
  });
});
