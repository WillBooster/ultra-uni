import { readdirSync, readFileSync } from 'node:fs';
import path from 'node:path';

import { expect, test, vi } from 'vitest';

import { call } from '../helpers/worker';

vi.setConfig({ testTimeout: 120_000 });

const OssDir = path.join(import.meta.dirname, '..', 'fixtures', 'oss');

test.each([
  { language: 'typescript', extension: '.ts' },
  { language: 'java', extension: '.java' },
  { language: 'rust', extension: '.rs' },
])('reports a removed closing brace within two lines in 90% of $language files', async ({ language, extension }) => {
  const distances: number[] = [];
  for (const file of readdirSync(OssDir).filter((name) => name.endsWith(extension))) {
    const lines = readFileSync(path.join(OssDir, file), 'utf8').split('\n');
    const braces = [...lines.keys()].filter((index) => /^\s*\}\s*$/.test(lines[index] ?? ''));
    if (braces.length === 0 || lines.length > 1000) continue;
    const existing = await syntaxErrors(language, lines.join('\n'));
    if (existing.length > 0) continue;
    const removed = braces[Math.floor(braces.length / 2)] as number;
    // A second brace breaks code, but not text in a literal or a comment.
    const doubled = await syntaxErrors(language, lines.with(removed, '}}').join('\n'));
    if (doubled.length === 0) continue;
    const errors = await syntaxErrors(language, lines.with(removed, '').join('\n'));
    distances.push(Math.min(...errors.map(({ line }) => Math.abs(line - 1 - removed))));
  }
  expect(distances.length).toBeGreaterThanOrEqual(5);
  expect(distances.filter((distance) => distance <= 2).length / distances.length).toBeGreaterThanOrEqual(0.9);
});

test.each([
  {
    mistake: 'an unclosed block',
    language: 'typescript',
    source: 'class A {\n  f() {\n    if (a) {\n      b();\n    c();\n  }\n  g() {}\n}\n',
    errors: [{ line: 4, message: 'Missing } to close the { on line 3' }],
  },
  {
    mistake: 'an unclosed call',
    language: 'typescript',
    source: 'function f() {\n  a(b(c);\n  d();\n}\nfunction g() {}\n',
    errors: [{ line: 2, message: 'Missing ) to close the ( on line 2' }],
  },
  {
    mistake: 'a surplus brace',
    language: 'java',
    source: 'class A {\n  void f() {\n    b();\n  }\n  }\n  void g() {}\n}\n',
    errors: [{ line: 5, message: 'Unexpected } that closes nothing' }],
  },
  {
    mistake: 'a missing opening brace',
    language: 'rust',
    source: 'fn f() {\n    if a\n        b();\n    }\n    c();\n}\nfn g() {}\n',
    errors: [{ line: 2, message: 'Missing { to open the } on line 4' }],
  },
  {
    mistake: 'two unclosed blocks',
    language: 'java',
    source: 'class A {\n  void f() {\n    b();\n  void g() {\n    c();\n  void h() {\n    d();\n  }\n}\n',
    errors: [
      { line: 3, message: 'Missing } to close the { on line 2' },
      { line: 5, message: 'Missing } to close the { on line 4' },
    ],
  },
  {
    mistake: 'an unclosed block beside brackets in literals',
    language: 'tsx',
    source:
      'function f() {\n  if (/[{(]/.test("}")) {\n    g(`\n}${a}{\n`);\n  return <p>) {b} (</p>;\n}\nfunction h() {} // }\n',
    errors: [{ line: 5, message: 'Missing } to close the { on line 2' }],
  },
  {
    mistake: 'an unclosed block in every configuration',
    language: 'c',
    source: 'void f(void) {\n  if (a) {\n    b();\n#ifdef X\n  c();\n#else\n  d();\n#endif\n}\nvoid g(void) {}\n',
    errors: [{ line: 3, message: 'Missing } to close the { on line 2' }],
  },
  {
    mistake: 'an unclosed object',
    language: 'json',
    source: '{\n  "a": {\n    "b": 1\n  ,\n  "c": 2\n}\n',
    errors: [{ line: 3, message: 'Missing } to close the { on line 2' }],
  },
  {
    mistake: 'an unclosed rule',
    language: 'css',
    source: '.a {\n  b: c;\n\n.d {\n  e: f;\n}\n',
    errors: [{ line: 2, message: 'Missing } to close the { on line 1' }],
  },
])('reports $mistake once in $language', async ({ language, source, errors }) => {
  expect(await syntaxErrors(language, source)).toEqual(errors);
});

test('names what it cannot parse when the brackets balance', async () => {
  expect(await syntaxErrors('typescript', 'f();\nf(a b);\nfoo bar baz;\n')).toMatchObject([
    { line: 2, message: expect.stringMatching(/\b[ab]\b/) },
    { line: 3, message: expect.stringContaining('bar') },
  ]);
});

test.each([
  ['javascript', 'const a = 1 2 /* x */ // y\n  ;\n', 'Unexpected 2 before ;'],
  ['python', 'a = 1 2 # x\nb = 3\n', 'Unexpected 2 before b'],
])('names the code after a comment in %s', async (language, source, message) => {
  expect(await syntaxErrors(language, source)).toEqual([{ line: 1, message }]);
});

test('reports an error before a conditional directive once', async () => {
  const source = 'void f(void) {\n  x = 1\n#ifdef A\n  b();\n#else\n  c();\n#endif\n}\n';
  expect(await syntaxErrors('c', source)).toEqual([{ line: 2, message: 'Unexpected 1 before b' }]);
});

test.each([
  ['typescript', '', '`\nselect 1\n`'],
  ['typescript', '', '`\n${a} 1\n`'],
  ['php', '<?php ', '<<<A\nselect 1\nA'],
])('ignores the indentation of text in %s literals', async (language, start, text) => {
  const queries = `  q(${text});\n`.repeat(8);
  const source = `${start}function f() {\n${queries}  if (1) {\n    b();\n  c();\n}\nfunction g() {}\n`;
  expect(await syntaxErrors(language, source)).toEqual([{ line: 27, message: 'Missing } to close the { on line 26' }]);
});

test('reports a stray bracket in a file without any other token', async () => {
  expect(await syntaxErrors('cpp', '\n}\\\n')).not.toEqual([]);
});

async function syntaxErrors(language: string, source: string): Promise<{ line: number; message: string }[]> {
  const { body } = await call('lint', language, source);
  const { result } = body as { result: { rule: string; message: string; start: { line: number } }[] };
  return result
    .filter(({ rule }) => rule === 'syntax-error')
    .map(({ message, start }) => ({ line: start.line, message }));
}
