import { readFileSync } from 'node:fs';

import { format } from 'oxfmt';
import { z } from 'zod';

const schema = new URL('configuration_schema.json', import.meta.resolve('oxfmt/package.json'));
const property = z.object({ description: z.string() });
const { properties } = z
  .object({ properties: z.record(z.string(), property) })
  .parse(JSON.parse(readFileSync(schema, 'utf8')));
const layout = z.union([z.string(), z.boolean(), z.number()]);
const defaults = {};
for (const [key, { description }] of Object.entries(properties)) {
  if (key.startsWith('sort')) continue;
  Bun.markdown.render(description, {
    codespan: (text) => text,
    listItem(text) {
      const prefix = 'Default: ';
      if (text.startsWith(prefix)) {
        const value = layout.safeParse(parseDefault(text.slice(prefix.length)));
        if (value.success) defaults[key] = value.data;
      }
      return '';
    },
  });
}

// A file may accept JSON comments and still use oxfmt's ordinary JSON layout.
const json = [];
for (const name of [
  '.babelrc',
  '.ember-cli',
  '.hintrc',
  '.jsfmtrc',
  '.jshintrc',
  '.jslintrc',
  '.swcrc',
  'a.json',
  'a.jsonc',
  'a.code-workspace',
  'a.code-snippets',
]) {
  const { code, errors } = await format(name, '{\n"a":1}');
  if (errors.length === 0 && code === '{\n  "a": 1\n}\n') json.push(name.startsWith('.') ? name : name.slice(1));
}

console.log(JSON.stringify({ defaults, json }, undefined, 2));

function parseDefault(text) {
  try {
    return JSON.parse(text);
  } catch {
    return;
  }
}
