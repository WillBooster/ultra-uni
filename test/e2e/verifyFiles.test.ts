import { expect, test } from 'vitest';

import { formatFiles, projectDiagnostics, verifyFiles } from '../helpers/worker';

const service = 'export const get = async () => 1;\n';
const floating = 'typescript/no-floating-promises';

test('formats a batch without linting and isolates syntax rejections', async () => {
  const files = { 'a.ts': 'debugger;', 'bad.json': '{"x":', 'notes.unknown': 'text  ' };
  expect(await formatFiles(files)).toMatchObject({
    status: 200,
    body: {
      result: {
        files: { ...files, 'a.ts': 'debugger;\n' },
        diagnostics: {
          'a.ts': [],
          'bad.json': expect.arrayContaining([expect.objectContaining({ rule: 'syntax-error' })]),
          'notes.unknown': [],
        },
      },
    },
  });
});

test('rejects lossy source conversion even without edits and preserves literal replacement characters', async () => {
  for (const file of ['raw.unknown', 'app.js']) {
    const invalid = await verifyFiles({ [file]: '//\uD800' });
    expect(invalid).toMatchObject({ status: 400, body: { error: expect.stringContaining('UTF-16') } });
    const files = { [file]: '//\uFFFD' };
    expect(await verifyFiles(files)).toMatchObject({ status: 200, body: { result: { files } } });
  }
});

test('formats, fixes and checks the resulting project at the returned locations', async () => {
  const files = {
    'lib.ts': service,
    'main.ts': 'import {get} from "./lib.js"; if(!!ready) get(); export const x:number="x";',
    'notes.unknown': 'plain  ',
  };
  const result = await verifyFiles(files, {
    format: {},
    fix: 'safe',
    project: { rules: { [floating]: 'error' } },
  });
  expect(result).toMatchObject({
    status: 200,
    body: {
      result: {
        files: {
          'lib.ts': service,
          'main.ts': 'import { get } from "./lib.js";\nif (ready) get();\nexport const x: number = "x";\n',
          'notes.unknown': 'plain  ',
        },
        lint: {
          'lib.ts': [],
          'main.ts': [{ rule: floating, severity: 'error', start: { line: 2, column: 12 } }],
          'notes.unknown': [],
        },
        types: {
          'lib.ts': [],
          'main.ts': [
            { code: 'TS2304', start: { line: 2 } },
            { code: 'TS2322', start: { line: 3 } },
          ],
          'notes.unknown': [],
        },
      },
    },
  });
});

test('shares JavaScript and TypeScript analysis and keeps rule settings separate', async () => {
  const files = {
    'lib.ts': service,
    'main.ts': "import {get} from './lib.js'; debugger; get(); if (!!x) get(); export const y: number = false;",
    'view.tsx': 'export const view = <img src="x" />;',
    'index.js': 'if (a == b) debugger;',
    'helpers.d.ts': 'declare const x: boolean;',
    'data.json': '{"x":2}  ',
  };
  const lint = { rules: { 'no-debugger': 'off', 'jsx-a11y/alt-text': 'error', eqeqeq: 'error' } };
  const project = { typeCheck: false };
  const empty = Object.fromEntries(Object.keys(files).map((file) => [file, []]));
  const checks = await verifyFiles(files, { lint, project });
  expect(checks).toMatchObject({
    status: 200,
    body: {
      result: {
        files,
        lint: {
          ...empty,
          'main.ts': [{ rule: floating }, { rule: 'no-extra-boolean-cast', fix: 'safe' }, { rule: floating }],
          'view.tsx': [{ rule: 'jsx-a11y/alt-text', severity: 'error' }],
          'index.js': [{ rule: 'eqeqeq', severity: 'error' }],
          'data.json': [{ rule: 'trailing-whitespace' }],
        },
        types: empty,
      },
    },
  });
  expect(await projectDiagnostics(files, project)).toMatchObject({
    body: { result: { types: empty, lint: { ...empty, 'main.ts': [{ rule: floating }, { rule: floating }] } } },
  });
});

test('keeps malformed and unrecognized inputs while processing other files', async () => {
  const files = { 'broken.ts': 'export const n = ;', 'app.js': 'if (!!x) f();', 'raw.bin': 'raw' };
  for (const format of [undefined, {}]) {
    expect(await verifyFiles(files, { format, project: {} })).toMatchObject({
      status: 200,
      body: {
        result: {
          files: { 'broken.ts': files['broken.ts'], 'raw.bin': files['raw.bin'] },
          types: { 'broken.ts': [{ code: 'TS1109' }] },
          lint: { 'broken.ts': [{ rule: 'syntax-error' }], 'app.js': [{ rule: 'no-extra-boolean-cast' }] },
        },
      },
    });
  }
});

test('reports the syntax error that only the formatter finds', async () => {
  const files = { 'a.c': 'void run(void) {\n  prepare(1);\n  start(2)\n  return;\n}\n' };
  for (const options of [{ format: {} }, { format: {}, fix: 'safe', project: {} }] as const) {
    expect(await verifyFiles(files, options)).toMatchObject({
      status: 200,
      body: { result: { files, lint: { 'a.c': [{ message: 'Missing ;', start: { line: 3, column: 11 } }] } } },
    });
  }
});

test('keeps edits and project checks opt-in and rejects invalid settings', async () => {
  const files = { 'app.ts': 'if (!!x) f(); export const n: number = false;' };
  expect(await verifyFiles(files)).toMatchObject({
    body: { result: { files, types: { 'app.ts': [] }, lint: { 'app.ts': [{ rule: 'no-extra-boolean-cast' }] } } },
  });
  for (const options of [{ lint: { rules: { unknown: 'off' } } }, { fix: true }, { format: { unknown: true } }]) {
    expect(await verifyFiles({}, options)).toMatchObject({ status: 400 });
  }
  expect(await verifyFiles({ 'a.ts': '', './a.ts': '' }, { project: {} })).toMatchObject({ status: 400 });
});
