import { expect, test } from 'vitest';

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
    expect(await call('formatWithDiagnostics', language, sorted, options)).toMatchObject({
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
  const files = { 'src/package.json': input, 'data.json': input };
  const originalOrder = `{
  "dependencies": {
    "z": "1",
    "a": "2"
  },
  "scripts": {
    "z": "first",
    "a": "last"
  },
  "exports": {
    "node": "./x",
    "default": "./y"
  },
  "name": "pkg"
}
`;
  expect(await verifyFiles(files, { format: options })).toMatchObject({
    body: { result: { files: { 'src/package.json': formatted, 'data.json': originalOrder } } },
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
