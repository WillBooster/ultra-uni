import { spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import os from 'node:os';
import path from 'node:path';

import { afterAll, beforeAll, expect, test } from 'vitest';
import { z } from 'zod';

const distribution = z.object({
  lint: z.function({
    input: [z.string(), z.string()],
    output: z.array(z.object({ rule: z.string(), start: z.object({ line: z.number() }) })),
  }),
});

const oxlintReport = z.object({
  diagnostics: z.array(
    z.object({
      code: z.string(),
      filename: z.string(),
      labels: z.array(z.object({ span: z.object({ line: z.number() }) })),
    })
  ),
});

// Code on which both linters should agree, by the kind of analysis that it exercises.
const snippets = {
  'scopes.ts': `import def, { used, unused as renamed } from 'a';
import type { T, U } from 'b';
export function f(first: T, second: number, third: number) {
  const { a, b: [c] } = used(second);
  let written = 1;
  written = 2;
  for (const key in a) { var hoisted = key; }
  function self() { self(); }
  return hoisted;
}
type V = string;
export interface W<X> { y: V }
const value = 1;
export type Y = typeof value;
{ const def = 1; def + 1; }
class Unused {}
let never: string | undefined;
export const read = () => never;
`,
  'bindings.js': `const constant = 1; constant = 2;
class Kind {} Kind = 1;
function run() {}
run = 2;
import * as names from 'names';
names.member = 1;
undefined = 1;
try { run(names, Kind); } catch (error) { run(error); }
`,
  'conditions.js': `export function f(a, b) {
  if (a = b) return 1;
  if ([] && a) return 2;
  if (a || true) return 3;
  while (typeof a === 'strnig') a = b();
  if (a === NaN || a === -0) return 4;
  if (!a in b) return 5;
  if (a > 10 && a < 5) return 6;
  if (a < b < 3) return 7;
  if (!!a) return 8;
  if (a) return 9; else if (b) return 10; else if (a) return 11;
  return a ?? b;
  f();
}
`,
  'classes.js': `export class A extends B {
  #unused = 1;
  constructor() { this.a = 1; super(); }
  method() {}
  get value() { this.b = 1; }
  set value(v) { return v; }
}
export class C extends D { constructor() {} }
`,
  'literals.js': `export const patterns = [/[]/, /[👍]/, new RegExp('('), /(a)|\\1b/, '\\d'];
export const list = [1,,2];
export const big = 9007199254740993;
export const copy = { ...[...[1]], ...(patterns || {}) };
export const { a: a } = list;
`,
  'calls.js': `export async function f(a, b) {
  JSON();
  new Symbol();
  eval(a);
  (a?.b)();
  a.toFixed(200);
  Math.min(Math.max(100, b), 0);
  a.replaceAll(/x/, b);
  new Promise(async () => {});
  await Promise.all([a]);
  new Error('lost');
  a.removeEventListener('x', () => {});
  await fetch(b, { method: 'GET', body: a });
  a = a;
  debugger;
  label: for (;;) { try { f(); } catch (error) { throw error; } finally { return a; } }
}
`,
  'sloppy.cjs': `var text = '\\8';
delete text;
with (text) debugger;
`,
  'types.ts': `export interface I { constructor(): I }
export const text: String = 'a' as 'a';
export const deep = (a: any) => [a!!.b, a?.b!, a.c];
export class P { constructor(private x: number) { this.x = x; } }
export class DeferredWrite { constructor(private x: number) { on(() => { this.x = x; }); } }
export class ReadParam { constructor(private x: number) {} read() { return this.x; } }
export class WriteField { private x = 0; write() { this.x++; } }
export class ReadField { private x = 0; read() { return this['x']; } }
export class ReadPattern { constructor(private x: number) {} read() { const {x} = this; return x; } }
module N { export const n = 1; }
export { N };
`,
  'names.js': `export function run() {
  let count = 0;
  count;
  stop;
  count > 0 && stop;
  const app = { start() { return count; } };
  app.start;
}
function stop() {}
export class Timer {
  start() {}
  restart() { this.start; }
}
`,
  'recursion.ts': `export const count = (n: number, unused: string): number => (n ? count(n - 1, unused) : 0);
`,
};

let directory: string;

beforeAll(() => {
  // Outside the repository, whose lint configuration must not apply.
  directory = mkdtempSync(path.join(os.tmpdir(), 'ultra-uni-oxlint-'));
  writeFileSync(path.join(directory, '.oxlintrc.json'), '{}');
  for (const [name, source] of Object.entries(snippets)) writeFileSync(path.join(directory, name), source);
});

afterAll(() => {
  rmSync(directory, { force: true, recursive: true });
});

test('finds what the default rules of oxlint find', async () => {
  // `dist` does not exist yet when the repository is type-checked.
  const { lint } = distribution.parse(await import(path.resolve(import.meta.dirname, '..', '..', 'dist', 'node.js')));
  const oxlint = path.resolve(import.meta.dirname, '..', '..', 'node_modules', '.bin', 'oxlint');
  const { stdout } = spawnSync(oxlint, ['--format', 'json', '.'], { cwd: directory, encoding: 'utf8' });
  const expected = oxlintReport.parse(JSON.parse(stdout)).diagnostics.map(({ code, filename, labels }) => {
    const [plugin, rule] = code.replace(')', '').split('(');
    return `${filename}:${labels[0]?.span.line} ${plugin === 'eslint' ? '' : `${plugin}/`}${rule}`;
  });
  const actual = Object.entries(snippets).flatMap(([name, source]) =>
    lint(name.endsWith('.ts') ? 'typescript' : 'javascript', source).map(
      ({ rule, start }) => `${name}:${start.line} ${rule}`
    )
  );
  expect(actual.toSorted()).toEqual(expected.toSorted());
});
