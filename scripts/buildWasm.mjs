import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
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
// A directory of its own lets `link` clean the package without its native artifacts.
const targetDir = path.join(metadata.target_directory, 'wasm');
const linked = path.join(targetDir, target, 'release', 'ultra_uni.wasm');
const linkerMap = `${linked}.map`;
const compiled = path.join(targetDir, target, 'release', 'ultra_uni.packed.wasm');
const wasmHeadersDir = path.join(path.dirname(languageCrate.manifest_path), 'wasm', 'include');

runTool('grammar-packer', linked, link(), compiled);
fs.rmSync(distDir, { force: true, recursive: true });
bind('web', distDir);
const binary = path.join(distDir, 'ultra_uni_bg.wasm');
const bindings = workerBindings();
runTool('worker-memory', binary);
for (const notice of ['typescript-LICENSE.txt', 'typescript-ThirdPartyNoticeText.txt']) {
  fs.copyFileSync(path.join(rootDir, 'test/fixtures/oss/LICENSES', notice), path.join(distDir, notice));
}

const operations = [
  'checkProject',
  'detectLanguage',
  'fix',
  'format',
  'formatWithDiagnostics',
  'lint',
  'lintAndFix',
  'measure',
  'measureDetailed',
  'measureSummary',
  'supportedLanguages',
  'syntaxTree',
  'typeCheck',
  'verifyFiles',
];
const exports = `export { ${operations.join(', ')} } from './ultra_uni.js';\n`;
const entryPoints = {
  // Wrangler turns a `.wasm` import into a compiled WebAssembly.Module.
  'workerd.js': `import wasmModule from './ultra_uni_bg.wasm';
const marker = Object.create(null);
let memory;
let initial;
let active = false;
let api = start();
${operations.map((name) => `export const ${name} = checked('${name}');`).join('\n')}

function start() {
    // JsError constructs Error here. Catch-enabled imports instead
    // record the caller's original exception on the same private marker.
    function Error(message) {
        marker.returnedError = new globalThis.Error(message);
        return marker.returnedError;
    }
${bindings}
    const data = wasm_bindgen.initSync({ module: wasmModule, memory });
    memory = data.memory;
    initial ??= memory.buffer.byteLength;
    wasm_bindgen.enable_worker_budget(initial, marker);
    return wasm_bindgen;
}

function checked(operation) {
    return (...args) => {
        if (active) throw new Error('Nested Worker analysis');
        let bytes = 0;
        // Even an ASCII slice may still be backed by a UTF-16 string.
        for (const value of args) if (typeof value === 'string') bytes += 2 * value.length;
        api ??= start();
        if (!api.reserve_worker_input(bytes)) throw new Error('Worker memory budget exceeded');
        active = true;
        try {
            return api[operation](...args);
        } catch (error) {
            if ('returnedError' in marker && Object.is(error, marker.returnedError)) throw error;
            // An exception crossing Wasm can leave an allocator or binding
            // halfway through an update. Never use that instance again.
            api = undefined;
            new Uint8Array(memory.buffer).fill(0);
            if (error !== marker) throw error;
            throw new Error('Worker memory budget exceeded');
        } finally {
            delete marker.returnedError;
            active = false;
        }
    };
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
  CognitiveContribution,
  DetailedFunctionMetrics,
  DetailedMetrics,
  Diagnostic,
  EditResult,
  FixOptions,
  FormatOptions,
  FunctionMetrics,
  Language,
  LintOptions,
  Metrics,
  MetricsSummary,
  Position,
  ProjectOptions,
  ProjectResults,
  ProjectRule,
  Rule,
  Severity,
  TypeCheckOptions,
  TypeDiagnostic,
  VerifyOptions,
  VerifyResults,
} from './ultra_uni.js';
`
);

// The module target caches one instance and views into its memory. The
// no-modules target lets each replacement start with fresh binding state.
function workerBindings() {
  const scratch = path.join(rootDir, '.tmp');
  fs.mkdirSync(scratch, { recursive: true });
  const directory = fs.mkdtempSync(path.join(scratch, 'worker-bindings-'));
  try {
    bind('no-modules', directory);
    if (!fs.readFileSync(binary).equals(fs.readFileSync(path.join(directory, 'ultra_uni_bg.wasm')))) {
      throw new Error('The binding targets require different Wasm modules');
    }
    return fs.readFileSync(path.join(directory, 'ultra_uni.js'), 'utf8');
  } finally {
    fs.rmSync(directory, { recursive: true });
  }
}

/** Builds the module and returns the path of its linker map. */
function link() {
  // Cargo can bring back a binary that it linked earlier, but not the map that the linker wrote.
  for (const isClean of [false, true]) {
    if (isClean) cargo('clean');
    fs.rmSync(linkerMap, { force: true });
    cargo('build');
    const digest = createHash('sha256').update(fs.readFileSync(linked)).digest('hex');
    const ownMap = `${linked}.${digest.slice(0, 16)}.map`;
    if (fs.existsSync(linkerMap)) {
      fs.renameSync(linkerMap, ownMap);
      removeOldMaps(ownMap);
    }
    if (fs.existsSync(ownMap)) return ownMap;
  }
  throw new Error('The linker wrote no map');
}

function cargo(command) {
  const args = ['--release', '--target', target, '--target-dir', targetDir, '--package', 'ultra-uni'];
  execFileSync('cargo', [command, ...args], {
    cwd: rootDir,
    env: {
      ...process.env,
      // Overrides a directory of the caller, which may hold the native artifacts too.
      CARGO_BUILD_BUILD_DIR: targetDir,
      CARGO_PROFILE_RELEASE_OPT_LEVEL: '2',
      // Formatters recurse up to `MAX_DEPTH`, which the default stack of 1 MiB does not hold.
      CARGO_ENCODED_RUSTFLAGS: [
        '-Clink-arg=-zstack-size=4194304',
        '-Clink-arg=--import-memory',
        `-Clink-arg=-Map=${linkerMap}`,
        '-Cllvm-args=-inline-threshold=40',
      ].join('\u001F'),
      AR_wasm32_unknown_unknown: path.join(rootDir, 'scripts', 'zigar'),
      CC_wasm32_unknown_unknown: path.join(rootDir, 'scripts', 'zigcc'),
      // The wasm libc headers expect `<stdint.h>` to define `size_t`, which clang's freestanding
      // `<stdint.h>` omits because C puts `size_t` in `<stddef.h>`.
      CFLAGS_wasm32_unknown_unknown: '-include stddef.h',
      WASM_HEADERS_DIR: wasmHeadersDir,
    },
    stdio: 'inherit',
  });
}

function removeOldMaps(current) {
  const directory = path.dirname(linked);
  for (const name of fs.readdirSync(directory)) {
    const file = path.join(directory, name);
    if (file.startsWith(`${linked}.`) && file.endsWith('.map') && file !== current) fs.rmSync(file);
  }
}

function runTool(name, ...args) {
  execFileSync('cargo', ['run', '--locked', '--release', '--package', name, '--', ...args], {
    cwd: rootDir,
    stdio: 'inherit',
  });
}

function bind(mode, directory) {
  execFileSync('wasm-bindgen', ['--target', mode, '--out-dir', directory, '--out-name', 'ultra_uni', compiled], {
    stdio: 'inherit',
  });
}
