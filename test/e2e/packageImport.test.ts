import { execFileSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import os from 'node:os';
import path from 'node:path';

import ts from 'typescript6';
import { afterAll, beforeAll, expect, test } from 'vitest';

const rootDir = path.resolve(import.meta.dirname, '..', '..');
let consumerDir: string;

// The consumer lives outside the repository so that `ultra-uni` resolves only to the packed copy.
beforeAll(() => {
  consumerDir = mkdtempSync(path.join(os.tmpdir(), 'ultra-uni-consumer-'));
  const tarball = path.join(consumerDir, 'ultra-uni.tgz');
  execFileSync('bun', ['pm', 'pack', '--ignore-scripts', '--quiet', '--filename', tarball], { cwd: rootDir });
  const packageDir = path.join(consumerDir, 'node_modules', 'ultra-uni');
  mkdirSync(packageDir, { recursive: true });
  execFileSync('tar', ['-xzf', tarball, '-C', packageDir, '--strip-components=1']);
  writeFileSync(
    path.join(consumerDir, 'main.mjs'),
    `import { measure, typeCheck } from 'ultra-uni';

const diagnostics = typeCheck({"app.ts":"const n: number = false"});
console.log(JSON.stringify({ diagnostics, metrics: measure('python', 'def f(x):\\n    return 1 if x else 2\\n') }));
`
  );
});

afterAll(() => {
  rmSync(consumerDir, { force: true, recursive: true });
});

test('TypeScript can resolve the packed declarations without package exports', () => {
  const options = { moduleResolution: ts.ModuleResolutionKind.Node10 };
  for (const [name, file] of [
    ['ultra-uni', 'dist/index.d.ts'],
    ['ultra-uni/gauge', 'gauge.d.ts'],
  ] as const) {
    const { resolvedModule } = ts.resolveModuleName(name, path.join(consumerDir, 'app.ts'), options, ts.sys);
    expect(resolvedModule?.resolvedFileName).toBe(realpathSync(path.join(consumerDir, 'node_modules/ultra-uni', file)));
  }
});

test.each(['node', 'bun'])('a plain import of the packed package works in %s', (runtime) => {
  const output = execFileSync(runtime, ['main.mjs'], { cwd: consumerDir, encoding: 'utf8' });
  expect(JSON.parse(output)).toMatchObject({
    metrics: { functionCount: 1 },
    diagnostics: { 'app.ts': [{ code: 'TS2322' }] },
  });
});

const trackInstances = `
    const instances = [];
    WebAssembly.Instance = class extends WebAssembly.Instance {
      constructor(...args) {
        super(...args);
        instances.push(this);
      }
    };
`;

test('compares transferred data without keeping source strings or sharing a Wasm instance', () => {
  const script = `
    import assert from 'node:assert/strict';
    import { Worker } from 'node:worker_threads';
    import { once } from 'node:events';
    import { runInNewContext } from 'node:vm';
    import { findPreparedClones, measureExtended, measureFiles, prepareExtendedFile } from 'ultra-uni';

    const source = 'function f(x){ if (x) return x + 1; return 0; }';
    const worker = new Worker(\`
      const { parentPort, workerData } = require('node:worker_threads');
      const { prepareFile } = require('ultra-uni');
      const result = prepareFile('javascript', workerData);
      parentPort.postMessage(result, [result.cloneData.buffer]);
    \`, { eval: true, execArgv: [], workerData: source });
    const [a] = await once(worker, 'message');
    const b = prepareExtendedFile('javascript', source);
    assert.deepEqual(b.metrics, measureExtended('javascript', source));
    const options = { minTokens: 10 };
    const expected = measureFiles({ 'a.js': source, 'b.js': source }, options);
    assert.deepEqual(a.metrics, expected.metrics['a.js']);
    assert.equal(expected.clones.length, 1);
    const foreign = runInNewContext('new Uint32Array([0, ...data]).subarray(1)', { data: a.cloneData });
    assert.deepEqual(findPreparedClones({ 'b.js': b.cloneData, 'a.js': foreign }, options), expected.clones);
    for (const bad of [[], new Int32Array(a.cloneData), a.cloneData.slice(1), a.cloneData.slice(0, -1)]) {
      assert.throws(() => findPreparedClones({ 'a.js': bad }), /clone data/);
    }
  `;
  execFileSync('node', ['--input-type=module', '--eval', script], { cwd: consumerDir });
});

test('normalizes token sequences independently of earlier names in a file', () => {
  const script = `
    import assert from 'node:assert/strict';
    import { functionTokens, measureExtended } from 'ultra-uni';
    const result = measureExtended('javascript', 'let x; function a(y){return y+1} function b(x){return x+2}');
    assert.deepEqual(functionTokens(result, 0), functionTokens(result, 1));
    assert.throws(() => functionTokens(result, 2), RangeError);
  `;
  execFileSync('node', ['--input-type=module', '--eval', script], { cwd: consumerDir });
});

test('only interrupted Worker operations discard the instance', () => {
  const script = `
    import assert from 'node:assert/strict';
    import { registerHooks } from 'node:module';

    registerHooks({
      load(url, context, next) {
        if (!url.endsWith('.wasm')) return next(url, context);
        return {
          shortCircuit: true,
          format: 'module',
          source: "import { readFileSync } from 'node:fs'; export default new WebAssembly.Module(readFileSync(new URL(import.meta.url)))",
        };
      },
    });
    ${trackInstances}
    const { format, lint, typeCheck } = await import('ultra-uni');
    let prior;
    assert.throws(() => format('json', '['), error => {
      prior = error;
      return error.message.includes('syntax errors');
    });
    assert.equal(format('text', 'x'), 'x\\n');
    assert.equal(instances.length, 1);
    assert.throws(() => lint('javascript', 'x;', { toJSON() { throw prior; } }), error => error === prior);
    assert.equal(format('text', 'y'), 'y\\n');
    const getter = { get 'app.ts'() { throw prior; } };
    assert.throws(() => typeCheck(getter), error => error === prior);
    assert.throws(() => typeCheck({}, { toJSON() { throw NaN; } }), Number.isNaN);
    assert.equal(format('text', 'z'), 'z\\n');
    assert.equal(instances.length, 1);

    assert.throws(() => typeCheck({ 'large.ts': 'n();'.repeat(180_000) }), /Worker memory budget exceeded/);
    assert.equal(format('text', 'z'), 'z\\n');
    assert.equal(instances.length, 2);
    assert.equal(instances[0].exports.memory, instances[1].exports.memory);
  `;
  execFileSync('node', ['--conditions=workerd', '--input-type=module', '--eval', script], { cwd: consumerDir });
});

test('a throwing input callback releases the copied project and propagates the exception', () => {
  const script = `
    import assert from 'node:assert/strict';
    ${trackInstances}
    const { typeCheck } = await import('ultra-uni');
    const files = { 'app.ts': ' '.repeat(4_000_000) };
    const error = new Error('options unavailable');
    const fail = () => { throw error; };
    const invoke = () => typeCheck(files, { toJSON: fail });
    const check = () => assert.throws(invoke, cause => cause === error);
    check();
    const { memory } = instances[0].exports;
    const size = memory.buffer.byteLength;
    for (let i = 0; i < 10; ++i) check();
    assert.equal(memory.buffer.byteLength, size);
    const getters = Object.defineProperty({ ...files }, 'other.ts', { enumerable: true, get: fail });
    assert.throws(() => typeCheck(getters), cause => cause === error);
    assert.throws(() => typeCheck(new Proxy(files, { ownKeys: fail })), cause => cause === error);
    assert.equal(typeCheck({ 'app.ts': 'const x: string = 1' })['app.ts'][0].code, 'TS2322');
  `;
  execFileSync('node', ['--input-type=module', '--eval', script], { cwd: consumerDir });
});

test.each(['node', 'bun'])('the packed gauge adapter returns function and duplicate ranges in %s', (runtime) => {
  const script = `
    import assert from 'node:assert/strict';
    import { detectLanguage, measureCode } from 'ultra-uni/gauge';
    import { measureExtended } from 'ultra-uni';

    assert.equal(detectLanguage('index.JSX'), 'jsx');
    assert.equal(detectLanguage('main.C'), 'cpp');
    assert.equal(detectLanguage('test.css'), undefined);
    const prefix = '/*😀*/ ';
    const fn = 'function f(x){if(x) return x; return 0;}';
    const code = prefix + fn + '\\n' + fn.replace('f(', 'g(');
    const result = measureCode(code, {language:'js', duplication:{minTokens:8}, includeSyntaxTree:true});
    const file = measureExtended('javascript', code);
    assert.equal(result.language, 'javascript');
    assert.equal(result.ncssCount, file.ncss);
    assert.equal(result.cyclomaticComplexity, file.cyclomaticComplexity);
    assert.equal(result.maxCognitiveComplexity, 1);
    assert.equal(result.functions[0].startColumn, prefix.length);
    assert.equal(result.functions[0].endColumn, prefix.length + fn.length);
    assert.equal(result.functions[1].depDegree, 2);
    assert.equal(result.duplication.duplicateBlockCount, 1);
    assert.deepEqual(result.duplication.duplicateLineNumbers, [1, 2]);
    assert.equal(result.duplication.duplicationRatio, 1);
    assert.ok(result.syntaxTree.includes('function_declaration'));
    const defaults = measureCode(code, { language: 'jsx' });
    assert.equal(defaults.duplication.duplicateBlockCount, 0);
    const duplication = { minTokens: NaN, maxGapTokens: NaN, minSimilarityPercent: NaN };
    assert.deepEqual(measureCode(code, { language: 'jsx', duplication }), defaults);
    const percent = minSimilarityPercent => measureCode(code, { language: 'jsx', duplication: { minSimilarityPercent } });
    assert.deepEqual(percent(0.55 * 100), percent(55));
    assert.throws(() => percent(100.5));
    assert.throws(() => measureCode('', {language:'other'}), /Unsupported language/);
  `;
  execFileSync(runtime, ['--input-type=module', '--eval', script], { cwd: consumerDir });
});

test('gauge excludes comment-only lines from clone occurrences and file coverage', () => {
  const script = `
    import assert from 'node:assert/strict';
    import { readFileSync } from 'node:fs';
    import { measureCode } from 'ultra-uni/gauge';

    const { duplication } = measureCode(readFileSync(process.argv[1], 'utf8'), { language: 'c' });
    const covered = duplication.duplicateBlockGroups.flat().flatMap(copy => copy.lineNumbers);
    for (const line of [903, 1038]) {
      assert.ok(!covered.includes(line));
      assert.ok(!duplication.duplicateLineNumbers.includes(line));
    }
  `;
  const fixture = path.join(rootDir, 'test/fixtures/oss/curl-ldap.c');
  execFileSync('node', ['--input-type=module', '--eval', script, fixture], { cwd: consumerDir });
});

test('gauge signals incomplete complexity when conditional directives were ignored', () => {
  const script = `
    import assert from 'node:assert/strict';
    import { readFileSync } from 'node:fs';
    import { measureCode } from 'ultra-uni/gauge';

    const report = measureCode(readFileSync(process.argv[1], 'utf8'), { language: 'cpp' });
    assert.equal(report.directivesIgnored, true);
  `;
  const fixture = path.join(rootDir, 'test/fixtures/oss/simdutf-portability.h');
  execFileSync('node', ['--input-type=module', '--eval', script, fixture], { cwd: consumerDir });
});
