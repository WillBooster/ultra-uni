import { readFileSync } from 'node:fs';
import path from 'node:path';

import { expect, test } from 'vitest';

import { call, format } from '../helpers/worker';

function readOssFixture(file: string): string {
  return readFileSync(path.resolve(import.meta.dirname, '..', 'fixtures', 'oss', file), 'utf8');
}

function nested(depth: number): string {
  return `${'['.repeat(depth)}1${']'.repeat(depth)}\n`;
}

function syntaxError(message: string, line: number, column: number, length: number): unknown {
  return { rule: 'syntax-error', message, start: { line, column }, end: { line, column: column + length } };
}

const formatted = `{
  "name": "日本語",
  "files": ["dist", "src"],

  "rules": {
    "nested": ["error", { "max": 3 }]
  },
  "rows": [
    { "id": 1, "tags": [] },
    { "id": 2, "tags": ["a", "b"] }
  ],
  "numbers": [
    1000000, 2000000, 3000000, 4000000, 5000000, 6000000, 7000000, 8000000, 9000000, 10000000, 11000000, 1.0, 1E5,
    -1234.5
  ]
}
`;

test.each(['json', 'jsonc'])('formats %s the same however it was laid out', async (language) => {
  const compact = formatted.replaceAll(/\n(?!\n)\s*/g, '');
  const spread = formatted.replaceAll(/([[{,])(?!\n)/g, '$1\r\n');
  expect(await format(language, compact)).toBe(formatted.replace('\n\n', '\n'));
  expect(await format(language, spread)).toBe(formatted);
  expect(await format(language, formatted)).toBe(formatted);
});

test('formats JSON5 with the quotes and commas that it allows, and keeps every comment in place', async () => {
  const source = `// file
{'a': 'it\\'s', "b-c": 'say "x"', "d": "\\"y\\"", "list": [1, // one
  2 /* two */, 3], /* list */
  "why": // reason
  {x: 1}, empty: [ // nothing
  ]
  // last
}`;
  const expected = `// file
{
  a: "it's",
  "b-c": 'say "x"',
  d: '"y"',
  list: [
    1, // one
    2 /* two */, 3,
  ], /* list */
  why:
    // reason
    {
      x: 1,
    },
  empty: [
    // nothing
  ],
  // last
}
`;
  expect(await format('json5', source)).toBe(expected);
  expect(await format('json5', expected)).toBe(expected);
  const ignored = '{\n  // prettier-ignore\n  "raw":  [1,0,\n           0,1],\n}\n';
  expect(await format('json5', ignored)).toBe(ignored);
});

test('reports what JSON does not allow and still formats it', async () => {
  const source = '{\n  // comment\n  "a": [1,],\n}\n';
  expect(await call('lint', 'json', source)).toMatchObject({
    body: {
      result: [
        syntaxError('JSON does not allow comments', 2, 3, 10),
        syntaxError('JSON does not allow a trailing comma', 3, 10, 1),
        syntaxError('JSON does not allow a trailing comma', 3, 12, 1),
      ],
    },
  });
  expect(await call('lint', 'jsonc', source)).toMatchObject({ body: { result: [] } });
  expect(await format('json', source)).toBe('{\n  // comment\n  "a": [1]\n}\n');
});

test.each([
  { source: '{"a" 1}', message: 'Missing :', column: 6 },
  { source: '{"a": 1 "b": 2}', message: 'Missing ,', column: 9 },
  { source: '[{"a": [1}', message: 'Missing ] to close the [ on line 1', column: 10 },
  { source: '{"a": "b\n}', message: 'Unexpected "b', column: 7 },
  { source: '[1, abc]', message: 'Unexpected abc', column: 5 },
])('locates the syntax error in $source and refuses to format it', async ({ source, message, column }) => {
  const { body } = await call('lint', 'json', source);
  expect((body as { result: unknown[] }).result[0]).toMatchObject({ message, start: { line: 1, column } });
  expect(await call('format', 'json', source)).toMatchObject({ status: 400 });
});

test('keeps each row of a JSON matrix on its own line', async () => {
  expect(await format('json', readOssFixture('vscode-shaderlab.json'))).toContain(
    '"brackets": [\n    ["{", "}"],\n    ["[", "]"],\n    ["(", ")"]\n  ]'
  );
});

test('keeps the numbers under a comment line together', async () => {
  const formattedMesh = await format('jsonc', readOssFixture('supercold-test-1.jsonc'));
  expect(formattedMesh).toContain('              // Front face\n              4, 5, 6, 6, 7, 4,\n');
});

test('leaves room for the comma after the last number of a line', async () => {
  const formattedMap = await format('json5', readOssFixture('doom-lite-demo.json5'));
  expect(formattedMap).toEqual(expect.stringMatching(/^(.{0,120}\n)+$/));
});

test('counts the lines of JSON with comments', async () => {
  const source = '{\n  /* a\n     b */\n\n  "c": 1 // d\n}\n';
  const lines = { total: 6, code: 3, comment: 2, blank: 1 };
  expect(await call('measure', 'jsonc', source)).toEqual({ status: 200, body: { result: { lines } } });
});

test('handles JSON of any depth', async () => {
  expect(await format('json', nested(498))).toContain(`\n${'  '.repeat(498)}1\n`);
  // Beyond the depth that recursion can print, the layout stays.
  expect(await format('json', nested(100_000))).toBe(nested(100_000));
  expect(await call('lint', 'json', nested(100_000))).toMatchObject({ body: { result: [] } });
});

test.each([
  { path: 'src/App.TSX', language: 'tsx' },
  { path: 'src/component.es6', language: 'javascript' },
  { path: 'manual/tool.ronn', language: 'markdown' },
  { path: 'src/.clang-format', language: 'yaml' },
  { path: 'CITATION.cff', language: 'yaml' },
  { path: 'Rust.sublime-syntax', language: 'yaml' },
  { path: String.raw`C:\repo\.VSCode\tasks.JSON`, language: 'jsonc' },
  { path: String.raw`C:\repo\Gemfile`, language: 'ruby' },
  { path: 'cmd/main.go', language: 'go' },
  { path: 'src/main.c++', language: 'cpp' },
  { path: 'src/engine.cp', language: 'cpp' },
  { path: 'include/vector.tcc', language: 'cpp' },
  { path: 'package.json', language: 'json' },
  { path: 'web/tsconfig.app.json', language: 'jsonc' },
  { path: '.vscode/settings.json', language: 'jsonc' },
  { path: 'LICENSE', language: undefined },
  { path: 'dir.rb/unknown.xyz', language: undefined },
])('detects the language of $path', async ({ path: filePath, language }) => {
  expect(await call('detectLanguage', filePath, '')).toEqual({
    status: 200,
    body: language ? { result: language } : {},
  });
});
