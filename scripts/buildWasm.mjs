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

// Each entry point loads the one wasm binary the way its runtime allows, and `package.json`
// selects the entry point with export conditions.
const inputs = ['detectLanguage', 'fix', 'format', 'lint', 'measure', 'syntaxTree'];
const exports = `export { ${inputs.join(', ')}, supportedLanguages } from './ultra_uni.js';\n`;
const entryPoints = {
  // Wrangler turns a `.wasm` import into a compiled WebAssembly.Module.
  'workerd.js': `import wasmModule from './ultra_uni_bg.wasm';
import * as api from './ultra_uni.js';

api.initSync({ module: wasmModule });
const limit = api.enable_worker_budget();
export const supportedLanguages = api.supportedLanguages;
${inputs.map((name) => `export const ${name} = checked(api.${name});`).join('\n')}

function checked(operation) {
    return (...args) => {
        let length = 0;
        for (const value of args) if (typeof value === 'string') length += value.length;
        if (length * 6 > limit) {
            let bytes = 0;
            for (const value of args) if (typeof value === 'string') bytes += conversionBytes(value);
            if (bytes > limit) throw new Error('Worker memory budget exceeded');
        }
        return operation(...args);
    };
}

// wasm-bindgen starts with one byte per code unit, then requests three
// per remaining unit on encountering non-ASCII. Both allocations can
// coexist with a two-byte JS string.
function conversionBytes(value) {
    const n = value.length;
    for (let i = 0; i < n; i++) {
        if (value.charCodeAt(i) > 127) return 3 * n + i + 3 * (n - i);
    }
    return 2 * n;
}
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
  fs.writeFileSync(path.join(distDir, fileName), fileName === 'workerd.js' ? setup : `${setup}\n${exports}`);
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
} from './ultra_uni.js';
`
);
