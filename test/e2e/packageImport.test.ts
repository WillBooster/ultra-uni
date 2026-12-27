import { execFileSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import os from 'node:os';
import path from 'node:path';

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

test.each(['node', 'bun'])('a plain import of the packed package works in %s', (runtime) => {
  const output = execFileSync(runtime, ['main.mjs'], { cwd: consumerDir, encoding: 'utf8' });
  expect(JSON.parse(output)).toMatchObject({
    metrics: { functionCount: 1 },
    diagnostics: { 'app.ts': [{ code: 'TS2322' }] },
  });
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
    const instances = [];
    WebAssembly.Instance = class extends WebAssembly.Instance {
      constructor(...args) {
        super(...args);
        instances.push(this);
      }
    };
    const { format, lint } = await import('ultra-uni');
    let prior;
    assert.throws(() => format('json', '['), error => {
      prior = error;
      return error.message.includes('syntax errors');
    });
    assert.equal(format('text', 'x'), 'x\\n');
    assert.equal(instances.length, 1);
    assert.throws(() => lint('javascript', 'x;', { toJSON() { throw prior; } }), error => error === prior);
    assert.equal(format('text', 'y'), 'y\\n');
    assert.equal(instances.length, 2);
    assert.equal(instances[0].exports.memory, instances[1].exports.memory);
  `;
  execFileSync('node', ['--conditions=workerd', '--input-type=module', '--eval', script], { cwd: consumerDir });
});
