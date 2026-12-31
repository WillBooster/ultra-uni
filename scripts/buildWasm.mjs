import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { build } from 'rolldown';

import { buildResolver } from './buildResolver.mjs';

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

const compact = new Set(['apollo-parser', 'libyaml-rs', 'pulldown-cmark', 'smtlite']);
const sizeFlags = metadata.packages.flatMap(({ name }) =>
  compact.has(name) || name.startsWith('willbooster-tree-sitter-')
    ? ['--config', `profile.release.package.${name}.opt-level="s"`]
    : []
);
execFileSync('cargo', ['build', '--release', '--target', target, '--package', 'ultra-uni', ...sizeFlags], {
  cwd: rootDir,
  env: {
    ...process.env,
    CARGO_PROFILE_RELEASE_OPT_LEVEL: '2',
    // Formatters recurse up to `MAX_DEPTH`, which the default stack of 1 MiB does not hold. The
    // relocations come with the symbols that `grammar-packer` needs. Cargo prefers this variable to
    // the caller's `RUSTFLAGS`, which would replace the flags in any other place.
    CARGO_ENCODED_RUSTFLAGS: [
      '-Clink-arg=-zstack-size=3145728',
      '-Clink-arg=--import-memory',
      '-Clink-arg=--emit-relocs',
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

const linked = path.join(metadata.target_directory, target, 'release', 'ultra_uni.wasm');
const compiled = path.join(metadata.target_directory, target, 'release', 'ultra_uni.packed.wasm');
runTool('grammar-packer', linked, compiled);
fs.rmSync(distDir, { force: true, recursive: true });
bind('web', distDir);
const binary = path.join(distDir, 'ultra_uni_bg.wasm');
const bindings = workerBindings();
runTool('worker-memory', binary);
await buildResolver(distDir);
await bundleArgs();
for (const helper of ['cloneData', 'functionTokens', 'oxlintDiagnostics', 'summary']) {
  fs.copyFileSync(path.join(import.meta.dirname, `${helper}.mjs`), path.join(distDir, `${helper}.js`));
}
for (const notice of ['typescript-LICENSE.txt', 'typescript-ThirdPartyNoticeText.txt']) {
  fs.copyFileSync(path.join(rootDir, 'test/fixtures/oss/LICENSES', notice), path.join(distDir, notice));
}

const operations = [
  'checkProject',
  'detectLanguage',
  'findClones',
  'fix',
  'format',
  'formatFiles',
  'formatWithDiagnostics',
  'lint',
  'lintAndFix',
  'measure',
  'measureDetailed',
  'measureExtended',
  'measureExtendedFiles',
  'measureFiles',
  'measureSummary',
  'prepareExtendedFile',
  'prepareFile',
  'supportedLanguages',
  'syntaxTree',
  'typeCheck',
  'verifyFiles',
];
const exports = `export { ${operations.join(', ')} } from './ultra_uni.js';\n`;
const helpers = `import { cloneData } from './cloneData.js';
import { createSummarizeFiles } from './summary.js';
export { functionTokens } from './functionTokens.js';
export { oxlintDiagnostics } from './oxlintDiagnostics.js';
export const summarizeFiles = createSummarizeFiles(detectMetricLanguage, measureSummary);
`;
const entryPoints = {
  // Wrangler turns a `.wasm` import into a compiled WebAssembly.Module.
  'workerd.js': `import wasmModule from './ultra_uni_bg.wasm';
const marker = Object.create(null);
let memory;
let initial;
let active = false;
let api = start();
const detectMetricLanguage = checked('detectMetricLanguage');
export const measureGauge = checked('measureGauge');
export const findPreparedClones = checked('findPreparedClones');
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
        let invoked = false;
        try {
            if (operation === 'findPreparedClones') args[0] = cloneData(args[0]);
            invoked = true;
            return api[operation](...args);
        } catch (error) {
            if (!invoked || ('returnedError' in marker && Object.is(error, marker.returnedError))) throw error;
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
  const bindings =
    fileName === 'workerd.js'
      ? ''
      : `import { detectMetricLanguage, findPreparedClones as compare, measureSummary } from './ultra_uni.js';
export { measureGauge } from './ultra_uni.js';
export const findPreparedClones = (files, options) => compare(cloneData(files), options);
${exports}`;
  fs.writeFileSync(path.join(distDir, fileName), `${setup}\n${bindings}${helpers}`);
}
fs.writeFileSync(
  path.join(distDir, 'index.d.ts'),
  `${exports}export { findPreparedClones } from './ultra_uni.js';
export type {
  CloneCopy,
  CloneGroup,
  CloneOptions,
  CognitiveBlock,
  CognitiveContribution,
  DetailedFunctionMetrics,
  DetailedMetrics,
  Diagnostic,
  EditResult,
  ExtendedMetrics,
  FixOptions,
  FormatOptions,
  FormatResults,
  FunctionExtras,
  FunctionMetrics,
  Halstead,
  Language,
  LintOptions,
  Metrics,
  MetricsSummary,
  Position,
  PreparedFile,
  ProjectMetrics,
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

import type { ExtendedMetrics, MetricsSummary, Severity, TypeDiagnostic, VerifyResults } from './ultra_uni.js';

/** Normalize the identifiers of one function by order of first use. */
export function functionTokens(metrics: ExtendedMetrics, index: number): Int32Array;

export interface ProjectSummary extends Omit<MetricsSummary, 'directivesIgnored'> {
  directivesIgnored: string[];
}

/** Aggregate a sequence of [path, source] pairs, counting repeated paths each time. */
export function summarizeFiles(files: Iterable<readonly [path: string, source: string]>): ProjectSummary;

export interface OxlintDiagnostic {
  filename: string;
  message: string;
  severity: Severity;
  code: string;
  labels: [{ span: { offset: number; length: number; line: number; column: number } }];
}

/** Convert findings for the supplied source to oxlint JSON with UTF-8 byte spans. */
export function oxlintDiagnostics(
  filename: string,
  source: string,
  findings: readonly (VerifyResults['lint'][string][number] | TypeDiagnostic)[]
): OxlintDiagnostic[];
`
);

// As a dependency, the parser would keep the package from installing where a release-age limit or the
// Node.js versions in its `engines` refuse it.
async function bundleArgs() {
  const entry = fileURLToPath(import.meta.resolve('@willbooster/args'));
  await build({ input: entry, platform: 'node', output: { file: path.join(distDir, 'args.js'), format: 'esm' } });
  for (const notice of ['LICENSE', 'NOTICE']) {
    fs.copyFileSync(path.join(path.dirname(entry), '..', notice), path.join(distDir, `args-${notice}.txt`));
  }
}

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
