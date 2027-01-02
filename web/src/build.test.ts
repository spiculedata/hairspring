import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { gunzipSync } from 'node:zlib';
import type { Plugin, UserConfig } from 'vite';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import config from '../vite.config';

describe('the compressed copies of the build', () => {
  let dir: string;
  beforeEach(() => void (dir = mkdtempSync(join(tmpdir(), 'hairspring-web-'))));
  afterEach(() => rmSync(dir, { recursive: true }));

  it('stand beside the text files, with the same content, and not beside a picture', () => {
    writeFileSync(join(dir, 'index-abc.js'), 'let a = 1;'.repeat(100));
    writeFileSync(join(dir, 'logo.png'), 'png');
    const plugin = (config as UserConfig).plugins!.flat().find((p) => (p as Plugin).name === 'compressed-copies') as unknown as {
      configResolved(c: { root: string; build: { outDir: string } }): void;
      closeBundle(): void;
    };
    plugin.configResolved({ root: dir, build: { outDir: '.' } });
    plugin.closeBundle();
    expect(gunzipSync(readFileSync(join(dir, 'index-abc.js.gz'))).toString()).toBe('let a = 1;'.repeat(100));
    expect(() => readFileSync(join(dir, 'logo.png.gz'))).toThrow();
  });
});
