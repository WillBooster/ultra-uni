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

test('counts the complete multiline comment in the VS Code pull request template', async () => {
  const file = path.resolve(import.meta.dirname, '..', 'fixtures', 'oss', 'vscode-pull_request_template.md');
  const source = readFileSync(file, 'utf8');
  expect(await call('measure', 'markdown', source)).toMatchObject({ body: { result: { lines: { comment: 7 } } } });
});
