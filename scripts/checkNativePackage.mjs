import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import path from 'node:path';

import { packageName, platform } from './native.mjs';
import { createPackage } from './prepareNativePackages.mjs';

const temp = mkdtempSync('.tmp/native-package-');
try {
  writeFileSync(path.join(temp, 'package.json'), '{"private":true}\n');
  const modules = path.join(temp, 'node_modules');
  const root = path.join(modules, 'ultra-uni');
  const name = packageName(platform());
  const addon = path.join(modules, name);
  mkdirSync(addon, { recursive: true });
  mkdirSync(root);
  copyFileSync(process.argv[2], path.join(addon, 'ultra-uni.node'));
  const tarball = path.resolve(temp, 'main.tgz');
  execFileSync('bun', ['pm', 'pack', '--ignore-scripts', '--quiet', '--filename', tarball]);
  execFileSync('tar', ['-xzf', tarball, '-C', root, '--strip-components=1']);
  const file = path.join(root, 'package.json');
  const main = JSON.parse(readFileSync(file, 'utf8'));
  main.optionalDependencies = { [name]: main.version };
  writeFileSync(file, JSON.stringify(main));
  createPackage('.', addon, platform(), main.version, main);
  const test = `
    import assert from 'node:assert/strict';
    import * as api from 'ultra-uni';
    import { binaryPath } from './node_modules/ultra-uni/dist/engine.js';
    assert.ok(binaryPath.endsWith(process.env.EXPECT_BINARY), binaryPath);
    const source = 'function test(x){if (!!x) return "😀"; return 0;}';
    const files = { 'a.ts': source, 'b.ts': source };
    const { cloneData } = api.prepareFile('typescript', source);
    const data = structuredClone(cloneData, { transfer: [cloneData.buffer] });
    const options = { minTokens: 5 };
    const report = api.measureFiles(files, options);
    assert.deepEqual(api.findPreparedClones({ 'a.ts': data, 'b.ts': data }, options), report.clones);
    assert.throws(() => api.verifyFiles({ 'a.ts': '\\ud800' }), /UTF-16/);
    assert.throws(() => api.verifyFiles({ ['\\ud800']: source }), /UTF-16/);
    assert.throws(() => api.lint('typescript', source, { rules: { unknown: 'error' } }));
    assert.equal(api.detectLanguage('unknown.xyz'), undefined);
    console.log(JSON.stringify([
      api.supportedLanguages(), api.measureExtendedFiles(files), api.summarizeFiles(Object.entries(files)),
      report, [...data], api.verifyFiles(files, { project: {} }), api.formatFiles(files, { profile: 'oxfmt' }),
      api.formatWithDiagnostics('typescript', 'const ='), api.lintAndFix('typescript', source),
      api.syntaxTree('typescript', source), api.format('typescript', 'let a=1;'.repeat(35000)).length,
    ]));
  `;
  writeFileSync(path.join(temp, 'consumer.mjs'), test);
  for (const runtime of ['node', 'bun']) {
    const run = (wasm, suffix) =>
      execFileSync(runtime, ['consumer.mjs'], {
        cwd: temp,
        encoding: 'utf8',
        env: { ...process.env, ULTRA_UNI_WASM: wasm, EXPECT_BINARY: suffix },
      });
    const expected = run('1', '.wasm');
    assert.deepEqual(JSON.parse(run('0', '.node')), JSON.parse(expected));
    createPackage('.', addon, platform(), '0.0.0-mismatch', main);
    assert.equal(run('0', '.wasm'), expected);
    createPackage('.', addon, platform(), main.version, main);
  }
} finally {
  rmSync(temp, { recursive: true, force: true });
}
