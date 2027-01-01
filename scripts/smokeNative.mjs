import assert from 'node:assert/strict';
import { createRequire } from 'node:module';

import { nativeEngine, platform } from './native.mjs';

const require = createRequire(import.meta.url);
assert.equal(platform(), process.argv[2]);
const api = nativeEngine(require('../ultra-uni.node'));
const source = 'function test(x){if (!!x) return 1; return 0;}';
const files = { 'a.ts': source, 'b.ts': source };
const options = { minTokens: 5 };
assert.equal(api.detectLanguage('a.ts'), 'typescript');
assert.equal(api.measureSummary('typescript', source).functionCount, 1);
assert.ok(api.lint('typescript', source).length);
assert.ok(api.format('typescript', source).endsWith('\n'));
assert.equal(api.typeCheck({ 'a.ts': 'const n: number = false' })['a.ts'][0].code, 'TS2322');
const { metrics, cloneData } = api.prepareExtendedFile('typescript', source);
const report = api.measureExtendedFiles(files, options);
assert.deepEqual(metrics, report.metrics['a.ts']);
assert.equal(report.clones.length, 1);
assert.deepEqual(api.findPreparedClones({ 'a.ts': cloneData, 'b.ts': cloneData }, options), report.clones);
assert.throws(() => api.format('javascript', 'const ='), /syntax errors/);
