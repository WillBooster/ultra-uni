import { execFileSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import os from 'node:os';
import path from 'node:path';

import { afterAll, beforeAll, expect, test } from 'vitest';

const rootDir = path.resolve(import.meta.dirname, '..', '..');
let consumerDir: string;
let bundleDir: string;

// The consumer lives outside the repository so that `ultra-uni` resolves only to the packed copy.
beforeAll(() => {
  consumerDir = mkdtempSync(path.join(os.tmpdir(), 'ultra-uni-consumer-'));
  bundleDir = mkdtempSync(path.join(os.tmpdir(), 'ultra-uni-bundle-'));
  const tarball = path.join(consumerDir, 'ultra-uni.tgz');
  execFileSync('bun', ['pm', 'pack', '--ignore-scripts', '--quiet', '--filename', tarball], { cwd: rootDir });
  const packageDir = path.join(consumerDir, 'node_modules', 'ultra-uni');
  mkdirSync(packageDir, { recursive: true });
  execFileSync('tar', ['-xzf', tarball, '-C', packageDir, '--strip-components=1']);
  writeFileSync(
    path.join(consumerDir, 'main.mjs'),
    `import { measure } from 'ultra-uni';

console.log(JSON.stringify(measure('python', 'def f(x):\\n    return 1 if x else 2\\n')));
`
  );
});

afterAll(() => {
  rmSync(consumerDir, { force: true, recursive: true });
  rmSync(bundleDir, { force: true, recursive: true });
});

test.each(['node', 'bun'])('a plain import of the packed package works in %s', (runtime) => {
  const output = execFileSync(runtime, ['main.mjs'], { cwd: consumerDir, encoding: 'utf8' });
  expect(JSON.parse(output)).toMatchObject({ functionCount: 1 });
});

// The bundle runs from a directory with no installed package, so only what it embeds can load.
test('a server bundle of the packed package works on its own', () => {
  const bundle = path.join(bundleDir, 'main.mjs');
  execFileSync('bun', ['build', 'main.mjs', '--target=node', '--outfile', bundle], { cwd: consumerDir });
  const output = execFileSync('node', [bundle], { encoding: 'utf8' });
  expect(JSON.parse(output)).toMatchObject({ functionCount: 1 });
});
