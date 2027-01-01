import { spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import os from 'node:os';
import path from 'node:path';

import { afterAll, beforeAll, expect, test } from 'vitest';
import { z } from 'zod';

const distribution = z.object({
  detectLanguage: z.function({ input: [z.string()], output: z.string() }),
  lint: z.function({
    input: [z.string(), z.string(), z.object({ rules: z.record(z.string(), z.string()) })],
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

const styleRules = [
  'eqeqeq',
  'typescript/no-explicit-any',
  'unicorn/no-array-for-each',
  'unicorn/no-array-reverse',
  'unicorn/no-array-sort',
  'unicorn/prefer-node-protocol',
  'unicorn/prefer-number-properties',
  'unicorn/prefer-string-slice',
  'unicorn/require-array-join-separator',
  'unicorn/require-number-to-fixed-digits-argument',
  'unicorn/throw-new-error',
];

const styles = {
  'style.ts': `export { readFile } from 'fs/promises';
export type Result<T> = { value: T };
export type Copy<T> = { [P in keyof T]: T[P] };
export function clean(items: any[], name: string) {
  const settings = { name: name, update: function() {}, __proto__: __proto__ };
  if (name == null || typeof name != 'string') throw TypeError('name');
  items.forEach(log);
  items.sort();
  items.reverse();
  const sorted = items.slice(1, items.length).sort();
  const text = sorted.reverse().flat(1).join();
  const total = parseFloat(text).toFixed();
  return [settings, total, name.substring(1).trimLeft(), name.trimRight()];
}
`,
};

const preferenceRules = [
  'promise/param-names',
  'typescript/consistent-type-imports',
  'typescript/explicit-function-return-type',
  'unicorn/explicit-length-check',
  'unicorn/new-for-builtins',
  'unicorn/no-array-method-this-argument',
  'unicorn/no-object-as-default-parameter',
  'unicorn/prefer-code-point',
  'unicorn/prefer-global-this',
  'unicorn/prefer-structured-clone',
  'unicorn/prefer-top-level-await',
];

const preferences = {
  'names.ts': `import Default, { type Marked, First, value } from 'a';
import { Both, run } from 'b';
import * as space from 'c';
import type { Known } from 'd';
export type All = [Marked, First, Known, space.Inner, typeof Both, import('e').Late];
export const made: Default = run(new Both(value));
new Promise((ok, reject) => ok(reject));
new Promise((_resolve, fail) => fail(_resolve));
`,
  'functions.ts': `import { use } from 'a';
export function outer(own: number) { function free(a: number) { return use(a); } return free(own); }
export function other(own: number) { const bound = () => own; return bound(); }
export class Box { #size = 1; read() { const size = () => this.#size; return size(); } }
export const typed: () => number = () => 1;
export const arrow = () => 1;
export const curried = () => (): number => 1;
export const named = (): number => use(() => 1);
export const settings = { get size() { return 1; }, run(): void {} };
export function defaults(options = { deep: true }, plain = {}): void { use(options, plain); }
export function none(): undefined { return undefined; }
export const nothing = (): void => { let empty = undefined; use(empty, undefined); return undefined; };
`,
  'methods.js': `if (items.length || !set.size) run();
if (items.length > 0) run();
if (items.length >= 1) run();
export const kept = items.filter(check, context);
export const code = text.charCodeAt(0) + String.fromCharCode(1);
export const cloned = JSON.parse(JSON.stringify(items));
export const built = [Array(2), Map(), new String('a'), new Map(), Object(items) === items];
export const width = window.innerWidth + window.document.title + self.name + typeof window;
`,
  'promises.js': `run().then(finish);
(async () => { await run(); })();
`,
};

const jsxRules = [
  'jsx-a11y/alt-text',
  'jsx-a11y/anchor-has-content',
  'jsx-a11y/heading-has-content',
  'jsx-a11y/html-has-lang',
  'jsx-a11y/iframe-has-title',
  'jsx-a11y/img-redundant-alt',
  'jsx-a11y/media-has-caption',
  'jsx-a11y/mouse-events-have-key-events',
  'jsx-a11y/no-access-key',
  'jsx-a11y/no-autofocus',
  'jsx-a11y/no-distracting-elements',
  'jsx-a11y/scope',
  'jsx-a11y/tabindex-no-positive',
  'react/jsx-key',
  'react/jsx-no-comment-textnodes',
  'react/jsx-no-undef',
  'react/no-children-prop',
  'react/no-danger-with-children',
  'react/no-string-refs',
];

const views = {
  'view.tsx': `export const View = ({ items, reveal }) => <>
  <img />
  <img alt="Photo of a lake" />
  <area />
  <input type="image" />
  <object />
  <a href="/about" />
  <h1 />
  <html />
  <iframe title="" />
  <video />
  <div onMouseOver={reveal} onMouseOut={reveal} />
  <input accessKey="n" autoFocus tabIndex={2} />
  <marquee>News</marquee>
  <td scope="row">Name</td>
  {items.map(item => <span>{item}</span>)}
  <span>// rendered text</span>
  <Unknown />
  <div children="text" />
  <div dangerouslySetInnerHTML={{ __html: "" }}>Text</div>
  <span ref="name" />
</>;
`,
};

let directory: string;

beforeAll(() => {
  // Outside the repository, whose lint configuration must not apply.
  directory = mkdtempSync(path.join(os.tmpdir(), 'ultra-uni-oxlint-'));
});

afterAll(() => {
  rmSync(directory, { force: true, recursive: true });
});

test.each([
  { name: 'default', sources: { ...snippets, ...styles }, enabled: [], config: {} },
  { name: 'opt-in', sources: styles, enabled: styleRules, config: {} },
  {
    name: 'preference',
    sources: preferences,
    enabled: preferenceRules,
    config: { plugins: ['promise', 'typescript', 'unicorn'], categories: { correctness: 'off' } },
  },
  {
    name: 'JSX',
    sources: views,
    enabled: jsxRules,
    config: { plugins: ['react', 'jsx-a11y'], categories: { correctness: 'off' } },
  },
])('finds what the $name rules of oxlint find', async ({ sources, enabled, config }) => {
  const rules = Object.fromEntries(enabled.map((name) => [name, 'error']));
  writeFileSync(path.join(directory, '.oxlintrc.json'), JSON.stringify({ ...config, rules }));
  for (const [name, source] of Object.entries(sources)) writeFileSync(path.join(directory, name), source);
  // `dist` does not exist yet when the repository is type-checked.
  const { detectLanguage, lint } = distribution.parse(
    await import(path.resolve(import.meta.dirname, '..', '..', 'dist', 'node.js'))
  );
  const oxlint = path.resolve(import.meta.dirname, '..', '..', 'node_modules', '.bin', 'oxlint');
  const { stdout } = spawnSync(oxlint, ['--format', 'json', ...Object.keys(sources)], {
    cwd: directory,
    encoding: 'utf8',
  });
  const expected = oxlintReport.parse(JSON.parse(stdout)).diagnostics.map(({ code, filename, labels }) => {
    const [plugin, rule] = code.replace(')', '').split('(');
    return `${filename}:${labels[0]?.span.line} ${plugin === 'eslint' ? '' : `${plugin}/`}${rule}`;
  });
  const actual = Object.entries(sources).flatMap(([name, source]) =>
    lint(detectLanguage(name), source, { rules }).map(({ rule, start }) => `${name}:${start.line} ${rule}`)
  );
  expect(actual.toSorted()).toEqual(expected.toSorted());
});
