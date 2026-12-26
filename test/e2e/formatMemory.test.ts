import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import path from 'node:path';

import { expect, test } from 'vitest';

const timeout = 30_000;

test.each([
  ['typescript', 'vinext-shims.ts'],
  ['go', 'kubernetes-generated.pb.go'],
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

function checkMemory(commands: string, args: string[] = [], input?: Buffer): void {
  const script = `
    import assert from "node:assert/strict";
    import { readFileSync } from "node:fs";
    import { format, initSync } from "./dist/ultra_uni.js";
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
