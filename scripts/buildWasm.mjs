import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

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
    // Formatters recurse up to `MAX_DEPTH`, which the default stack of 1 MiB does not hold.
    CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS: '-C link-arg=-zstack-size=4194304',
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
    '--out-dir',
    distDir,
    '--out-name',
    'ultra_uni',
    path.join(metadata.target_directory, target, 'release', 'ultra_uni.wasm'),
  ],
  { stdio: 'inherit' }
);

for (const notice of ['typescript-LICENSE.txt', 'typescript-ThirdPartyNoticeText.txt']) {
  fs.copyFileSync(path.join(rootDir, 'test/fixtures/oss/LICENSES', notice), path.join(distDir, notice));
}

// Each entry point loads the one wasm binary the way its runtime allows, and `package.json`
// selects the entry point with export conditions.
const exports = `export { detectLanguage, fix, format, lint, measure, supportedLanguages, syntaxTree, typeCheck } from './ultra_uni.js';\n`;
const entryPoints = {
  // Wrangler turns a `.wasm` import into a compiled WebAssembly.Module.
  'workerd.js': `import wasmModule from './ultra_uni_bg.wasm';
import { initSync } from './ultra_uni.js';

initSync({ module: wasmModule });
`,
  // Reads the binary synchronously so that `require('ultra-uni')` works. The path avoids
  // `new URL(<literal>, import.meta.url)`, which bundlers such as Next.js replace with an asset
  // URL object that `readFileSync` rejects.
  'node.js': `import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { initSync } from './ultra_uni.js';

initSync({ module: readFileSync(path.join(path.dirname(fileURLToPath(import.meta.url)), 'ultra_uni_bg.wasm')) });
`,
  // Chromium refuses to compile a module over 8 MB synchronously on the main thread, and Next.js
  // and Vite emit the binary as an asset when they see `new URL(<literal>, import.meta.url)`.
  'browser.js': `import init from './ultra_uni.js';

await init({ module_or_path: new URL('./ultra_uni_bg.wasm', import.meta.url) });
`,
};
for (const [fileName, setup] of Object.entries(entryPoints)) {
  fs.writeFileSync(path.join(distDir, fileName), `${setup}\n${exports}`);
}
fs.writeFileSync(
  path.join(distDir, 'index.d.ts'),
  `${exports}export type {
  Diagnostic,
  FixOptions,
  FunctionMetrics,
  Language,
  LintOptions,
  Metrics,
  Position,
  Rule,
  Severity,
  TypeCheckOptions,
  TypeDiagnostic,
} from './ultra_uni.js';
`
);
