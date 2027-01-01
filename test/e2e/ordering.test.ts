import { readFileSync } from 'node:fs';

import { expect, test } from 'vitest';
import { z } from 'zod';

import { call, verifyFiles } from '../helpers/worker';

const options = { sortImports: true, sortPackageJson: true };
const imports = `import z from "./z";
import b from "lib12";
import a from "lib2";
import fs from "node:fs";
import type { Local } from "@/types";
import "./setup";
import x from "./x";
import y from "../y";
`;
const sorted = `import fs from "node:fs";

import a from "lib2";
import b from "lib12";

import type { Local } from "@/types";

import z from "./z";
import "./setup";
import y from "../y";
import x from "./x";
`;

test.each(['typescript', 'tsx'])(
  'sorts %s imports within side-effect boundaries only when selected',
  async (language) => {
    expect(await call('format', language, imports)).toMatchObject({ body: { result: imports } });
    expect(await call('format', language, imports, options)).toMatchObject({ body: { result: sorted } });
    expect(await call('format', language, sorted, options)).toMatchObject({ body: { result: sorted } });
    expect(await call('formatWithDiagnostics', language, imports, options)).toMatchObject({
      body: { result: { code: sorted, diagnostics: [] } },
    });
  }
);

test('keeps comments with imports and leaves bindings and same-source order intact', async () => {
  const input = `import z from "z";
// eslint-disable-next-line
import y from "y";
import { z as last, a } from "b";
import { b } from "b";
import c from "a";
`;
  const expected = `import z from "z";
// eslint-disable-next-line
import y from "y";
import c from "a";
import { z as last, a } from "b";
import { b } from "b";
`;
  expect(await call('format', 'javascript', input, options)).toMatchObject({ body: { result: expected } });
});

test('sorts package metadata and dependencies without changing conditional exports or script order', async () => {
  const input =
    '{"dependencies":{"z":"1","a":"2"},"scripts":{"z":"first","a":"last"},"exports":{"node":"./x","default":"./y"},"name":"pkg"}';
  const formatted = `{
  "name": "pkg",
  "exports": {
    "node": "./x",
    "default": "./y"
  },
  "scripts": {
    "z": "first",
    "a": "last"
  },
  "dependencies": {
    "a": "2",
    "z": "1"
  }
}
`;
  expect(await call('format', 'json', input, options)).toMatchObject({ body: { result: formatted } });
  expect(await call('format', 'json', formatted, options)).toMatchObject({ body: { result: formatted } });
  const files = {
    'src/package.json': input,
    'C:package.json': input,
    'config:package.json': input,
    'data.json': input,
  };
  const originalOrder = JSON.stringify(JSON.parse(input), undefined, 2) + '\n';
  expect(await verifyFiles(files, { format: options })).toMatchObject({
    body: {
      result: {
        files: {
          'src/package.json': formatted,
          'C:package.json': formatted,
          'config:package.json': originalOrder,
          'data.json': originalOrder,
        },
      },
    },
  });
});

test('leaves duplicate package fields in order and returns the original text for invalid imports', async () => {
  const input = '{"version":"1","name":"x","version":"2"}';
  expect(await call('format', 'json', input, options)).toEqual(await call('format', 'json', input));
  const broken = imports + 'const missing =';
  expect(await call('formatWithDiagnostics', 'typescript', broken, options)).toMatchObject({
    body: { result: { code: broken } },
  });
});

test.each([
  ['ufo-url.ts', 'typescript', './encoding', './parse'],
  ['angular-event_emitter.ts', 'typescript', 'rxjs', '../primitives/signals'],
  ['aora-index.jsx', 'javascript', 'react-native-safe-area-context', '../constants'],
])('sorts imports in one pass in %s', async (file, language, first, second) => {
  const input = readFileSync(new URL(`../fixtures/oss/${file}`, import.meta.url), 'utf8');
  const { body } = await call('format', language, input, options);
  const { result: code } = z.object({ result: z.string() }).parse(body);
  const start = code.indexOf(`from "${first}"`);
  expect(start).toBeGreaterThanOrEqual(0);
  expect(start).toBeLessThan(code.indexOf(`from "${second}"`));
  expect(await call('format', language, code, options)).toMatchObject({ body: { result: code } });
});

test('groups CSS module imports after relative code imports', async () => {
  const input = readFileSync(new URL('../fixtures/oss/lexical-GalleryCards.tsx', import.meta.url), 'utf8');
  expect(await call('format', 'tsx', input, options)).toMatchObject({
    body: { result: expect.stringContaining('from "./utils";\n\nimport styles from "./styles.module.css";') },
  });
});

test('groups value and type imports from bun with runtime built-ins', async () => {
  const input = readFileSync(new URL('../fixtures/oss/opencode-file.ts', import.meta.url), 'utf8');
  expect(await call('format', 'typescript', input, options)).toMatchObject({
    body: {
      result: expect.stringContaining(
        'import { $ } from "bun";\nimport type { BunFile } from "bun";\nimport fs from "fs";'
      ),
    },
  });
});

test.each([
  ['react', 'jest', 'packageManager'],
  ['apcach', 'nano-staged', 'size-limit'],
  ['uvu', 'modes', '_moduleAliases'],
])('orders the last two fields in the %s manifest', async (project, first, last) => {
  const input = readFileSync(new URL(`../fixtures/oss/${project}-package.json`, import.meta.url), 'utf8');
  const { body } = await call('format', 'json', input, options);
  const { result } = z.object({ result: z.string() }).parse(body);
  const keys = Object.keys(z.record(z.string(), z.unknown()).parse(JSON.parse(result)));
  expect(keys.slice(-2)).toEqual([first, last]);
});

test('sorts the extension manifest in a JSONC directory', async () => {
  const input = readFileSync(new URL('../fixtures/oss/zixir-package.json', import.meta.url), 'utf8');
  const path = '.vscode/package.json';
  const { body } = await verifyFiles({ [path]: input }, { format: options });
  const { result } = z.object({ result: z.object({ files: z.object({ [path]: z.string() }) }) }).parse(body);
  const keys = Object.keys(z.record(z.string(), z.unknown()).parse(JSON.parse(result.files[path])));
  expect(keys.filter((key) => key === 'version' || key === 'description')).toEqual(['version', 'description']);
});

test('rejects unknown formatting options even for malformed input', async () => {
  for (const unknown of [{ profile: 'oxfmt' }, { singleQuote: true }]) {
    expect(await call('formatWithDiagnostics', 'typescript', 'const x =', unknown)).toMatchObject({ status: 400 });
  }
});

test('counts the comma when moving the last manifest field to an earlier line', async () => {
  // The line of the keywords has 120 columns before the comma.
  const input = JSON.stringify({ license: 'MIT', keywords: ['f'.repeat(94), 'find'] });
  const { body } = await call('format', 'json', input, options);
  const { result } = z.object({ result: z.string() }).parse(body);
  expect(result).toContain('"keywords": [\n');
  expect(await call('format', 'json', result, options)).toMatchObject({ body: { result } });
});
