import { readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { gzipSync } from 'node:zlib';
import react from '@vitejs/plugin-react';
import type { Plugin } from 'vite';
import { defineConfig } from 'vitest/config';

const COMPRESSED = /\.(js|css|html|svg|txt)$/;

/** Writes a compressed copy beside each text file of the build; the server sends it to a browser that takes gzip (crates/hairspring-server/src/ui.rs). */
function compressedCopies(): Plugin {
  let out = '';
  return {
    name: 'compressed-copies',
    apply: 'build',
    configResolved: (c) => {
      out = resolve(c.root, c.build.outDir);
    },
    closeBundle: () => {
      for (const name of (readdirSync(out, { recursive: true }) as string[]).filter((n) => COMPRESSED.test(n))) {
        writeFileSync(join(out, `${name}.gz`), gzipSync(readFileSync(join(out, name)), { level: 9 }));
      }
    },
  };
}

// `npm run dev` proxies API calls to a local `hairspring serve`.
export default defineConfig({
  plugins: [react(), compressedCopies()],
  server: { proxy: { '/api': 'http://127.0.0.1:7878', '/mcp': 'http://127.0.0.1:7878' } },
  build: { outDir: 'dist', emptyOutDir: true, sourcemap: false },
  test: { environment: 'node', setupFiles: ['src/testSetup.ts'], testTimeout: 20_000 },
});
