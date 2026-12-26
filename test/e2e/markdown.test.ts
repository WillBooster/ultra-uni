import { readFileSync } from 'node:fs';
import path from 'node:path';

import { expect, test } from 'vitest';

import { call, format } from '../helpers/worker';

test('separates Markdown blocks and aligns markers without flattening lists or hard breaks', async () => {
  const source = '#    Notes  ###\r\nFirst   \r\nsecond\\\r\nthird\r\n*   [X]    Done\r\n    *  Child\r\n*   [ ]  Next';
  const expected = '# Notes\n\nFirst  \nsecond\\\nthird\n\n- [x] Done\n  - Child\n- [ ] Next\n';
  expect(await format('markdown', source)).toBe(expected);
  expect(await format('markdown', expected)).toBe(expected);
  expect(await call('lint', 'markdown', expected)).toEqual({ status: 200, body: { result: [] } });
});

test('keeps Markdown references, escapes, code spans and raw HTML', async () => {
  const text =
    '[docs][intro] and \\*literal\\* and `x  y`\n\n[intro]: https://example.org/docs "See more"\n\n<pre>\n indented  \n</pre>\n';
  const source = '##  The *guide*\n' + text;
  expect(await format('markdown', source)).toBe('## The *guide*\n\n' + text);
});

test('aligns table columns by display width and keeps the escaped pipe inside a code span', async () => {
  const source = 'Price|Type|Menu\n:--|:-:|--:\n¥100|soup|今日\n`a\\|b`|tea|A';
  const expected =
    '| Price  | Type | Menu |\n| :----- | :--: | ---: |\n| ¥100   | soup | 今日 |\n| `a\\|b` | tea  |    A |\n';
  expect(await format('markdown', source)).toBe(expected);
  expect(await format('markdown', expected)).toBe(expected);
});

test('formats complete examples while preserving front matter, partial code and ignore directives', async () => {
  const metadata = "---\ntitle:  'Examples'\n---\n";
  const rest = '```js\nconst =\n```\n\n    keep   this\n\n<!-- prettier-ignore -->\n#    ignored\n';
  const source = metadata + 'Test\n====\n```js\nconst  answer=42\n```\n' + rest;
  const expected = metadata + '\n# Test\n\n```js\nconst answer = 42;\n```\n\n' + rest;
  expect(await format('markdown', source)).toBe(expected);
  expect(await format('markdown', expected)).toBe(expected);
});

test.each([
  { template: 'vscode-pull_request_template.md', comment: 7 },
  { template: 'crunchy-containers-pull_request_template.md', comment: 2 },
])('counts comment lines in $template', async ({ template, comment }) => {
  const file = path.resolve(import.meta.dirname, '..', 'fixtures', 'oss', template);
  const source = readFileSync(file, 'utf8');
  expect(await call('measure', 'markdown', source)).toMatchObject({ body: { result: { lines: { comment } } } });
});

test('keeps the trailing comma in an invalid JSON example in Copilot instructions', async () => {
  const file = path.resolve(import.meta.dirname, '..', 'fixtures', 'oss', 'awesome-copilot-power-bi.instructions.md');
  const source = readFileSync(file, 'utf8');
  expect(await format('markdown', source)).toContain('"id": "fff1a505-xxxx-xxxx-xxxx-e69f81e5b974",');
});

test('exposes the survey report reference definition between the final paragraph and chart scripts', async () => {
  const file = path.resolve(import.meta.dirname, '..', 'fixtures', 'oss', 'rust-blog-annual-survey.md');
  const source = readFileSync(file, 'utf8');
  const { body } = await call('syntaxTree', 'markdown', source);
  expect(body).toMatchObject({ result: expect.stringContaining('(link_definition) (html_block') });
});

test('trims the space before a soft break in the Rust release announcement', async () => {
  const file = path.resolve(import.meta.dirname, '..', 'fixtures', 'oss', 'rust-blog-release-1.101.0.md');
  const source = readFileSync(file, 'utf8');
  expect(await format('markdown', source)).toContain('For example,\na speed-optimized function');
});
