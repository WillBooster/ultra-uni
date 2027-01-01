import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import path from 'node:path';

import { expect, test } from 'vitest';

const timeout = 30_000;

test.each([
  ['typescript', 'vinext-shims.ts'],
  ['go', 'kubernetes-generated.pb.go'],
  ['ruby', 'mail-address_lists_parser.rb'],
])('formats a large %s file within the Worker memory budget', { timeout }, (language, file) => {
  const input = readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss', file));
  checkMemory('format(process.argv[1], readFileSync(0, "utf8"));', [language], input);
});

test('lays out wide JSON and minified CSS in one Worker memory budget', { timeout }, () => {
  checkMemory(String.raw`
    const rows = 150_000;
    const rules = 90_000;
    const array = item => '[\n' + (item + ',\n').repeat(rows - 1) + item + '\n]\n';
    const css = '.row{display:block;color:red}'.repeat(rules);
    assert.ok(format('json', array('{"k":0}')) === array('  { "k": 0 }'), 'expected every JSON row to be formatted');
    assert.ok(format('css', css) === '.row {\n  display: block;\n  color: red;\n}\n'.repeat(rules), 'expected every CSS rule to be formatted');
  `);
});

test('checks, formats and fixes dense JavaScript in the same Wasm instance', { timeout }, () => {
  checkMemory(String.raw`
    const count = 100_000;
    const calls = 'n();'.repeat(count);
    const source = calls + 'debugger;';
    assert.ok(format('javascript', source) === 'n();\n'.repeat(count) + 'debugger;\n');
    assert.deepEqual(lint('javascript', source).map(diagnostic => diagnostic.rule), ['no-debugger']);
    assert.equal(measure('javascript', source).ncss, count + 1);
    assert.ok(fix('javascript', source, { unsafe: true }) === calls);
  `);
});

test('reports a missing bracket of a large file without another copy of the file', { timeout }, () => {
  checkMemory(String.raw`
    const source = 'class A {\n  int n;\n/*' + 'x'.repeat(20_000_000) + '*/';
    assert.deepEqual(lint('java', source).map(diagnostic => diagnostic.message), ['Missing }']);
    assert.ok(memory.buffer.byteLength < 2 * source.length);
  `);
});

test.each([
  ['lines', String.raw`'0,\n'.repeat(530_000)`],
  ['brackets', String.raw`'[],[],[],[],[],\n'.repeat(131_000)`],
])('reports a missing bracket of a JSON file with many %s', { timeout }, (_, rows) => {
  checkMemory(String.raw`
    const source = '[' + ${rows} + '0';
    assert.deepEqual(lint('json', source).map(diagnostic => diagnostic.message), ['Missing ]']);
  `);
});

function checkMemory(commands: string, args: string[] = [], input?: Buffer): void {
  const script = `
    import assert from "node:assert/strict";
    import { readFileSync } from "node:fs";
    import { fix, format, initSync, lint, measure } from "./dist/ultra_uni.js";
    const { memory } = initSync({ module: readFileSync("./dist/ultra_uni_bg.wasm") });
    ${commands}
    process.stdout.write(String(memory.buffer.byteLength));
  `;
  const bytes = execFileSync('node', ['--input-type=module', '--eval', script, ...args], {
    input,
    encoding: 'utf8',
    timeout,
    killSignal: 'SIGKILL',
  });
  expect(Number(bytes)).toBeLessThan(128 * 1024 * 1024);
}
