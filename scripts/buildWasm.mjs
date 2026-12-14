import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';

const target = 'wasm32-unknown-unknown';
const rootDir = path.resolve(import.meta.dirname, '..');
const distDir = path.join(rootDir, 'dist');

// Grammar crates compile their C parsers with cc-rs, which needs a C compiler and archiver for
// wasm plus a libc; zig provides the former, and tree-sitter-language ships the libc headers
// that tree-sitter's own wasm stdlib implements.
const metadata = JSON.parse(
  execFileSync('cargo', ['metadata', '--format-version', '1', '--filter-platform', target], {
    cwd: rootDir,
    encoding: 'utf8',
  })
);
const languageCrate = metadata.packages.find((pkg) => pkg.name === 'tree-sitter-language');
const wasmHeadersDir = path.join(path.dirname(languageCrate.manifest_path), 'wasm', 'include');

execFileSync('cargo', ['build', '--release', '--target', target, '--package', 'ultra-uni'], {
  cwd: rootDir,
  env: {
    ...process.env,
    AR_wasm32_unknown_unknown: path.join(rootDir, 'scripts', 'zigar'),
    CC_wasm32_unknown_unknown: path.join(rootDir, 'scripts', 'zigcc'),
    // The wasm libc headers expect `<stdint.h>` to define `size_t`, which clang's freestanding
    // `<stdint.h>` omits because C puts `size_t` in `<stddef.h>`.
    CFLAGS_wasm32_unknown_unknown: '-include stddef.h',
    WASM_HEADERS_DIR: wasmHeadersDir,
  },
  stdio: 'inherit',
});

fs.rmSync(distDir, { force: true, recursive: true });
execFileSync(
  'wasm-bindgen',
  [
    '--target',
    'web',
    // Bundlers would emit the binary as an asset for the fallback `new URL(…, import.meta.url)`,
    // which no entry point uses.
    '--omit-default-module-path',
    '--out-dir',
    distDir,
    '--out-name',
    'ultra_uni',
    path.join(metadata.target_directory, target, 'release', 'ultra_uni.wasm'),
  ],
  { stdio: 'inherit' }
);

// Each entry point loads the one wasm binary the way its runtime allows, and `package.json`
// selects the entry point with export conditions. Outside Workers the binary is embedded in a
// JavaScript module, so bundling or relocating the JavaScript never separates it from the binary.
// Gzip shrinks that module to about a third, which cuts the memory Node.js spends parsing it.
const wasmGzip = zlib.gzipSync(fs.readFileSync(path.join(distDir, 'ultra_uni_bg.wasm')), { level: 9 });
fs.writeFileSync(path.join(distDir, 'wasmGzipBase64.js'), `export default '${wasmGzip.toString('base64')}';\n`);
const exports = `export { format, lint, measure, supportedLanguages, syntaxTree } from './ultra_uni.js';\n`;
const entryPoints = {
  // Workers refuse to compile wasm from bytes at run time, and Wrangler turns a `.wasm` import
  // into a compiled WebAssembly.Module.
  'workerd.js': `import wasmModule from './ultra_uni_bg.wasm';
import { initSync } from './ultra_uni.js';

initSync({ module: wasmModule });
`,
  // Synchronous, so that `require('ultra-uni')` and CommonJS bundles work.
  'node.js': `import { gunzipSync } from 'node:zlib';

import { initSync } from './ultra_uni.js';
import wasmGzipBase64 from './wasmGzipBase64.js';

initSync({ module: gunzipSync(Buffer.from(wasmGzipBase64, 'base64')) });
`,
  // Browsers refuse to compile a module over 8 MB synchronously on the main thread.
  'index.js': `import init from './ultra_uni.js';
import wasmGzipBase64 from './wasmGzipBase64.js';

const wasmGzip = Uint8Array.from(atob(wasmGzipBase64), (char) => char.charCodeAt(0));
const wasm = new Blob([wasmGzip]).stream().pipeThrough(new DecompressionStream('gzip'));
await init({ module_or_path: new Response(wasm, { headers: { 'Content-Type': 'application/wasm' } }) });
`,
};
for (const [fileName, setup] of Object.entries(entryPoints)) {
  fs.writeFileSync(path.join(distDir, fileName), `${setup}\n${exports}`);
}
fs.writeFileSync(
  path.join(distDir, 'index.d.ts'),
  `${exports}export type { Diagnostic, Language, Metrics, Position } from './ultra_uni.js';\n`
);
