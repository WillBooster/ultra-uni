import { readFileSync } from 'node:fs';
import path from 'node:path';

import { expect, test } from 'vitest';

import { call, checkProject } from '../helpers/worker';

test('resolves generic types, re-exports, declarations and JS imports in a Worker', async () => {
  const files = {
    'app.ts': `import { pick, type Cell } from './public.ts'
import { banner } from './settings.js'
import { draw } from 'renderer'
const cell: Cell<number> = { value: 4 }
const title: string = pick(cell)
draw(window.count)
draw(banner)
draw(cell.missing)
`,
    'cell.ts': 'export type Cell<T> = { value: T }; export function pick<T>(cell: Cell<T>): T { return cell.value }',
    'globals.d.ts': `declare module 'renderer' { export function draw(value: number): void }
interface Window { count: number }`,
    'public.ts': "export { pick, type Cell } from './cell.js'",
    'settings.js': "export const banner = 'hello'",
  };
  const { body } = await checkProject(files);
  expect(body).toMatchObject({
    result: {
      'app.ts': [
        { code: 'TS2322', severity: 'error', start: { line: 5, column: 7 }, end: { line: 5, column: 12 } },
        { code: 'TS2345', start: { line: 7, column: 6 } },
        { code: 'TS2339', start: { line: 8, column: 11 } },
      ],
      'cell.ts': [],
      'globals.d.ts': [],
      'public.ts': [],
      'settings.js': [],
    },
  });
});

test('narrows guarded properties and leaves ordinary linting independent of project options', async () => {
  const source = `export function size(s?: string) {
  const count = s.length
  if (s === undefined) return 0
  return s.length
}
export const id = window`;
  const files = { 'utils.ts': source };
  const strict = await checkProject(files);
  expect(strict.body).toMatchObject({
    result: { 'utils.ts': [{ code: 'TS18048', start: { line: 2 } }] },
  });
  const relaxed = await checkProject(files, { strict: false });
  expect(relaxed.body).toEqual({ result: { 'utils.ts': [] } });
  const unavailable = await checkProject(files, { strict: false, browser: false });
  expect(unavailable.body).toMatchObject({
    result: { 'utils.ts': [{ code: 'TS2304', start: { line: 6 } }] },
  });
  const linted = await call('lint', 'typescript', source);
  expect(linted.body).toMatchObject({
    result: expect.arrayContaining([expect.objectContaining({ rule: 'no-unused-vars' })]),
  });
});

test('retains UTF-16 ranges, observes TypeScript directives and accepts cyclic imports', async () => {
  const files = {
    'a.ts': `import {b} from './b.js'
export const a=b
// @ts-expect-error
export const ignored:string=4
/*🎶*/ const n: number = false
// @ts-expect-error
export const fine:number=7`,
    'b.ts': "import {a} from './a.js'; export const b=a",
  };
  const project = await checkProject(files);
  expect(project.body).toMatchObject({
    result: {
      'a.ts': [{ code: 'TS2322', start: { line: 5, column: 14 }, end: { line: 5, column: 15 } }],
      'b.ts': [],
    },
  });
});

test.each(['/app.ts', String.raw`\\server\app.ts`, String.raw`D:\app.ts`, 'C:app.ts', '../app.ts'])(
  'rejects a path outside the project, %s',
  async (path) => {
    const response = await checkProject({ [path]: 'export const a = 1' });
    expect(response.status).toBe(400);
  }
);

test('rejects lossy project keys and preserves valid Unicode paths', async () => {
  const ambiguous = await checkProject({ '\uD800.ts': 'let n: string = 1', '\uD801.ts': 'let n: number = 1' });
  expect(ambiguous.status).toBe(400);
  const invalid = await checkProject({ '\uDC00.ts': '' });
  expect(invalid.status).toBe(400);
  const valid = await checkProject({ '\uFFFD.ts': 'let n: string = 1', '🎶.ts': '' });
  expect(valid.body).toMatchObject({ result: { '\uFFFD.ts': [{ code: 'TS2322' }], '🎶.ts': [] } });
});

test('rejects ambiguous paths instead of combining their declarations', async () => {
  const response = await checkProject({ 'folder/../a.ts': 'export const a=1', 'a.ts': 'export const a=2' });
  expect(response.status).toBe(400);
  expect(response.body).toMatchObject({ error: expect.stringContaining('a.ts') });
});

test('uses imported declarations, overloads and the DOM to check a browser client', async () => {
  const files = {
    'data.d.ts': 'export interface Box<T> {value:T}',
    'counter.d.ts': `import type { Box } from './data.js'
export function read<T>(box:Box<T>):T
export function label(x:string):boolean
export function label(x:boolean):number
export class Counter {constructor(value:number); get title():string;}`,
    'app.ts': `import { read, label, Counter } from './counter.js'
import type { Box } from './data.js'
const box: Box<number> = {value:3}
const n: string = read(box)
const wrong: string = label(true)
label(42)
const counter = new Counter('oops')
const title: number = counter.title
const button = document.getElementById('save')
button.click()
if (button) {
  button.click()
  button.hidden = 'no'
}
document.title = counter.title
`,
  };
  const { body } = await checkProject(files);
  expect(body).toMatchObject({
    result: {
      'counter.d.ts': [],
      'data.d.ts': [],
      'app.ts': [
        { code: 'TS2322', start: { line: 4 } },
        { code: 'TS2322', start: { line: 5 } },
        { code: 'TS2769', start: { line: 6 } },
        { code: 'TS2345', start: { line: 7 } },
        { code: 'TS2322', start: { line: 8 } },
        { code: 'TS18047', start: { line: 10 } },
        { code: 'TS2322', start: { line: 13 } },
      ],
    },
  });
});

test('follows discriminants, predicates and optional access through a re-export', async () => {
  const files = {
    'model.ts': `export interface Point { kind: 'point'; x: number }
export interface Label { kind: 'label'; text: string }
export type Item = Point | Label
export function isPoint(item: Item): item is Point { return item.kind === 'point' }`,
    'index.ts': "export * from './model.js'",
    'main.ts': `import { isPoint, type Item } from './index.js'
export function position(item: Item) {
  if (isPoint(item)) return item.x
  return item.x
}
export function detail(item: Item) {
  switch (item.kind) {
    case 'label': return item.text
    case 'point': return item.text
  }
}
export function width(value?: { text: string }) {
  const required: number = value?.text.length
  return required
}
`,
  };
  const { body } = await checkProject(files);
  expect(body).toMatchObject({
    result: {
      'model.ts': [],
      'index.ts': [],
      'main.ts': [
        { code: 'TS2339', start: { line: 4 } },
        { code: 'TS2339', start: { line: 9 } },
        { code: 'TS2322', start: { line: 13 } },
      ],
    },
  });
});

test('merges ambient interfaces from different files and reports unavailable modules', async () => {
  const files = {
    'env.d.ts': 'interface Window { language: string }',
    'plugins.d.ts': 'export {}; declare global { interface Window { priority: number } }',
    'app.ts': `import 'missing-plugin'
const a: number = window.language
const b: string = window.priority
const c: boolean = window.innerWidth
`,
  };
  const { body } = await checkProject(files);
  expect(body).toMatchObject({
    result: {
      'app.ts': [
        { code: 'TS2882', start: { line: 1 } },
        { code: 'TS2322', start: { line: 2 } },
        { code: 'TS2322', start: { line: 3 } },
        { code: 'TS2322', start: { line: 4 } },
      ],
    },
  });
});

interface RegressionProject {
  file: string;
  paths?: Record<string, string>;
  absent: Record<string, number[]>;
}

const projects: RegressionProject[] = [
  { file: 'neutrium-bigint.ts', absent: { TS2322: [184, 190] } },
  { file: 'angular-style-normalizer.ts', absent: { TS2322: [30] } },
  { file: 'mermaid-pre-push.ts', absent: { TS2322: [456, 459, 468, 132] } },
  { file: 'quill-clipboard.ts', absent: { TS2322: [547], TS2304: [128, 557, 581, 611] } },
  { file: 'playwright-registry.ts', absent: { TS2322: [1366, 1384] } },
  { file: 'playwright-teleReceiver.ts', absent: { TS18048: [337, 277, 281], TS2345: [348], TS2339: [830] } },
  { file: 'yaml-tags.ts', absent: { TS2741: [74], TS18048: [119, 121, 125] } },
  { file: 'yaml-lexer.ts', absent: { TS2345: [250, 341] } },
  { file: 'yaml-Document.ts', absent: { TS2339: [138, 139], TS2322: [104] } },
  { file: 'yaml-Alias.ts', absent: { TS2304: [67, 99] } },
  { file: 'cordis-fiber.ts', absent: { TS2339: [433, 545], TS2345: [512] } },
  { file: 'pi-client.ts', absent: { TS2554: [120, 135] } },
  { file: 'vinext-cache.ts', absent: { TS2339: [763, 766] } },
  {
    file: 'typescript-moduleNameResolver.ts',
    absent: { TS2322: [2403, 2410, 137, 2538], TS2345: [141, 3130, 1011, 1016, 1019] },
  },
  { file: 'angular-event_emitter.ts', absent: { TS18048: [171] } },
  { file: 'vue-core-resolveType.ts', absent: { TS18048: [1105] } },
  {
    file: 'vinext-shims.ts',
    absent: { TS2322: [6651, 7741], TS18048: [21_902, 21_972, 22_045], TS2339: [15_945, 15_947] },
  },
  { file: 'vinext-app-ssr-entry.ts', absent: { TS18048: [459, 853] } },
  { file: 'vinext-hybrid-client-route-owner-direct.ts', absent: { TS18047: [143] } },
  { file: 'opencode-region.tsx', absent: { TS18047: [123, 129] } },
  { file: 'babel-asyncIterator.ts', absent: { TS2322: [68], TS2304: [83] } },
  { file: 'rxjs-observable-polyfill.ts', absent: { TS2554: [974], TS2339: [873, 885, 906, 916, 1248] } },
  { file: 'tauri-dialog.ts', absent: { TS2339: [483, 513, 550] } },
  { file: 'xstate-devTools.ts', absent: { TS2304: [22, 23] } },
  { file: 'immer-immerClass.ts', absent: { TS2454: [156] } },
  { file: 'payload-FormsManager.tsx', absent: { TS2304: [48, 366] } },
  { file: 'scira-page.tsx', absent: { TS2304: [697, 2546] } },
  { file: 'vscode-npmPackage.ts', absent: { TS2304: [118] } },
  {
    file: 'src/jsx/components.ts',
    paths: {
      'src/jsx/components.ts': 'hono-jsx-components.ts',
      'lib.es2015.promise.d.ts': 'typescript-es2015-promise.d.ts',
    },
    absent: { TS2322: [16] },
  },
  {
    file: 'src/context.ts',
    paths: { 'src/context.ts': 'hono-context.ts', 'src/request.ts': 'hono-request.ts' },
    absent: { TS2345: [420] },
  },
  {
    file: 'src/jsx/dom/server.ts',
    paths: {
      'src/jsx/dom/server.ts': 'hono-dom-server.ts',
      'src/jsx/streaming.ts': 'hono-jsx-streaming.ts',
    },
    absent: { TS2345: [68] },
  },
  {
    file: 'src/utils/buffer.ts',
    paths: { 'src/utils/buffer.ts': 'hono-buffer.ts', 'lib.es5.d.ts': 'typescript-es5.d.ts' },
    absent: { TS2322: [70] },
  },
  {
    file: 'src/vs/workbench/contrib/chat/common/promptSyntax/languageProviders/promptFileAttributes.ts',
    paths: {
      'src/vs/base/common/uri.ts': 'vscode-uri.ts',
      'src/vs/workbench/contrib/chat/common/promptSyntax/promptFileParser.ts': 'vscode-promptFileParser.ts',
      'src/vs/workbench/contrib/chat/common/promptSyntax/languageProviders/promptFileAttributes.ts':
        'vscode-promptFileAttributes.ts',
    },
    absent: { TS2339: [623, 630] },
  },
  { file: 'hono-jsx-base.ts', absent: { TS2339: [175, 442, 420, 422] } },
  { file: 'hono-serve-static.ts', absent: { TS18047: [101] } },
  { file: 'hono-mount.ts', absent: { TS2322: [85] } },
  { file: 'hono-etag-digest.ts', absent: { TS18048: [77] } },
  { file: 'zod-util.ts', absent: { TS18048: [965] } },
  { file: 'zod-schemas.ts', absent: { TS2339: [648] } },
  { file: 'zod-from-json-schema.ts', absent: { TS2339: [908] } },
  {
    file: 'src/parse/cst-stringify.ts',
    paths: { 'src/parse/cst-stringify.ts': 'yaml-cst-stringify.ts', 'src/parse/cst.ts': 'yaml-cst.ts' },
    absent: { TS2339: [16, 37] },
  },
  {
    file: 'src/doc/anchors.ts',
    paths: { 'src/doc/anchors.ts': 'yaml-anchors.ts', 'src/rawjson.d.ts': 'yaml-rawjson.d.ts' },
    absent: { TS2339: [12] },
  },
  {
    file: 'src/compose/resolve-props.ts',
    paths: { 'src/compose/resolve-props.ts': 'yaml-resolve-props.ts', 'src/parse/cst.ts': 'yaml-cst.ts' },
    absent: { TS18048: [55] },
  },
  {
    file: 'fiber.ts',
    paths: { 'fiber.ts': 'cordis-fiber.ts', 'lib.es5.d.ts': 'typescript-es5.d.ts' },
    absent: { TS2339: [163] },
  },
  {
    file: 'dependencies.ts',
    paths: { 'dependencies.ts': 'playwright-dependencies.ts', 'index.ts': 'playwright-registry.ts' },
    absent: { TS2307: [29] },
  },
  {
    file: 'errors.ts',
    paths: { 'errors.ts': 'pi-errors.ts', 'lib.es5.d.ts': 'typescript-es5.d.ts' },
    absent: { TS2322: [28], TS2339: [8] },
  },
  {
    file: 'unix.ts',
    paths: { 'unix.ts': 'pi-unix.ts', 'lib.es5.d.ts': 'typescript-es5.d.ts' },
    absent: { TS2554: [133], TS2322: [109], TS2339: [295] },
  },
  {
    file: 'packages/rxjs/src/buffer-time.ts',
    paths: {
      'packages/rxjs/src/buffer-time.ts': 'rxjs-buffer-time.ts',
      'node_modules/@rxjs/observable-polyfill/index.ts': 'rxjs-observable-polyfill.ts',
    },
    absent: { TS2339: [17] },
  },
  {
    file: 'index.ts',
    paths: { 'index.ts': 'better-auth-api-key-index.ts', 'lib.es5.d.ts': 'typescript-es5.d.ts' },
    absent: { TS2339: [106] },
  },
  {
    file: 'ChatMessage.tsx',
    paths: { 'ChatMessage.tsx': 'excalidraw-ChatMessage.tsx', 'lib.es5.d.ts': 'typescript-es5.d.ts' },
    absent: { TS2554: [62] },
  },
  {
    file: 'index.ts',
    paths: { 'index.ts': 'xstate-index.ts', 'devTools.ts': 'xstate-devTools.ts' },
    absent: { TS1205: [16] },
  },
  {
    file: 'src/core/immerClass.ts',
    paths: {
      'src/core/immerClass.ts': 'immer-immerClass.ts',
      'src/internal.ts': 'immer-internal.ts',
      'src/utils/common.ts': 'immer-common.ts',
    },
    absent: { TS2345: [56] },
  },
  {
    file: 'src/constructFrom/index.ts',
    paths: {
      'src/constructFrom/index.ts': 'datefns-constructFrom.ts',
      'lib.es5.d.ts': 'typescript-es5.d.ts',
      'lib.es2015.core.d.ts': 'typescript-es2015.core.d.ts',
    },
    absent: { TS2769: [40], TS2339: [38] },
  },
  {
    file: 'core/compile.ts',
    paths: { 'core/compile.ts': 'zod-compile.ts', 'core/schemas.ts': 'zod-schemas.ts' },
    absent: { TS2345: [1465] },
  },
  {
    file: 'classic/schemas.ts',
    paths: {
      'classic/schemas.ts': 'zod-classic-schemas.ts',
      'core/index.ts': 'zod-core-index.ts',
      'core/registries.ts': 'zod-registries.ts',
    },
    absent: { TS2322: [351] },
  },
  {
    file: 'schemas.ts',
    paths: { 'schemas.ts': 'zod-schemas.ts', 'util.ts': 'zod-util.ts', 'lib.es5.d.ts': 'typescript-es5.d.ts' },
    absent: { TS2345: [2196] },
  },
  {
    file: 'errors.ts',
    paths: {
      'errors.ts': 'zod-errors.ts',
      'core.ts': 'zod-core.ts',
      'util.ts': 'zod-util.ts',
      'lib.es5.d.ts': 'typescript-es5.d.ts',
    },
    absent: { TS2345: [293] },
  },
];

test.each(projects)('checks $file in fixture project $#', async ({ paths, file, absent }) => {
  const files = Object.fromEntries(
    Object.entries(paths ?? { [file]: file }).map(([input, fixture]) => [
      input,
      readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss', fixture), 'utf8'),
    ])
  );
  const { body } = await checkProject(files, { moduleResolution: 'bundler' });
  for (const [code, lines] of Object.entries(absent)) {
    for (const line of lines) {
      expect(body, `${file}:${line} reported ${code}`).toMatchObject({
        result: {
          [file]: expect.not.arrayContaining([
            expect.objectContaining({ code, start: expect.objectContaining({ line }) }),
          ]),
        },
      });
    }
  }
});

test('returns an empty entry for an opted-out module', async () => {
  const source = readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss/solid-head.ts'), 'utf8');
  const { body } = await checkProject({ 'head.ts': source });
  expect(body).toEqual({ result: { 'head.ts': [] } });
});

test('requires a directory index path for a relative import in an ECMAScript module', async () => {
  const files = Object.fromEntries(
    ['package.json', 'index.ts', 'list-api-keys.ts'].map((name) => [
      name,
      readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss', `better-auth-api-key-${name}`), 'utf8'),
    ])
  );
  const { body } = await checkProject(files);
  expect(body).toMatchObject({
    result: {
      'list-api-keys.ts': expect.arrayContaining([
        expect.objectContaining({
          code: 'TS2307',
          start: expect.objectContaining({ line: 15 }),
          message: expect.stringContaining('./index.js'),
        }),
      ]),
    },
  });
});

test('narrows an optional receiver after matching a required ID in a supplied declaration', async () => {
  const files = {
    'client.ts': readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss/pi-client.ts'), 'utf8'),
    'node_modules/@earendil-works/pi-protocol/index.d.ts': `
      export interface SessionTarget {serverId: string; sessionId: string; attachmentId: string}
      export type RpcTarget = SessionTarget | {serverId: string}
    `,
  };
  const { body } = await checkProject(files, { moduleResolution: 'bundler' });
  expect(body).toMatchObject({
    result: {
      'client.ts': expect.not.arrayContaining([
        expect.objectContaining({ code: 'TS18048', start: expect.objectContaining({ line: 428 }) }),
      ]),
    },
  });
});

test.each([
  {
    file: 'vscode-npmPackage.ts',
    dependency: 'path.d.ts',
    declaration: `declare module 'path' {
      namespace path { interface PlatformPath { join(...paths: string[]): string; dirname(path: string): string } }
      const path: path.PlatformPath;
      export = path;
    }`,
    consumer: "import * as path from 'path';\nconst invalid: number = path.dirname('dir');",
    lines: [32, 37],
  },
  {
    file: 'babylon-pathTransform.ts',
    dependency: 'node_modules/typescript/index.d.ts',
    declaration: `declare namespace ts {
      function isSourceFile(node: unknown): boolean
      function isCallExpression(node: unknown): boolean
      enum SyntaxKind { ImportKeyword }
    }
    export = ts`,
    consumer: "import * as ts from 'typescript';\nconst invalid: number = ts.isSourceFile({});",
    lines: [139, 144],
  },
])(
  'exposes the assigned value of $dependency to a namespace import',
  async ({ file, dependency, declaration, consumer, lines }) => {
    const files = {
      [file]: readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss', file), 'utf8'),
      [dependency]: declaration,
      'consumer.ts': consumer,
    };
    const { body } = await checkProject(files, { moduleResolution: 'bundler' });
    expect(body).toMatchObject({ result: { 'consumer.ts': [{ code: 'TS2322', start: { line: 2, column: 7 } }] } });
    for (const line of lines) {
      expect(body).toMatchObject({
        result: {
          [file]: expect.not.arrayContaining([
            expect.objectContaining({ code: 'TS2339', start: expect.objectContaining({ line }) }),
          ]),
        },
      });
    }
  }
);

test('named imports and re-exports see merged declarations in an assigned namespace', async () => {
  const files = {
    'src/consumer.ts': `import type { Node } from './index';
declare const root: Node;
root.parent.noMember;`,
    'src/ast.ts': readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss/tsquery-ast.ts'), 'utf8'),
    'src/index.ts': readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss/tsquery-index.ts'), 'utf8'),
    'node_modules/typescript/index.d.ts': `declare namespace ts {
      interface Node { parent: Node }
      interface Node { getSourceFile(): SourceFile }
      interface SourceFile extends Node {}
      function createSourceFile(name: string, text: string, target: ScriptTarget, parents?: boolean, kind?: ScriptKind): SourceFile
      enum ScriptTarget { Latest }
      enum ScriptKind { TSX }
    }
    export = ts`,
  };
  const { body } = await checkProject(files, { moduleResolution: 'bundler' });
  expect(body).toMatchObject({ result: { 'src/consumer.ts': [{ code: 'TS2339', start: { line: 3, column: 13 } }] } });
  for (const [code, line] of [
    ['TS2305', 3],
    ['TS2339', 45],
  ]) {
    expect(body).toMatchObject({
      result: {
        'src/ast.ts': expect.not.arrayContaining([
          expect.objectContaining({ code, start: expect.objectContaining({ line }) }),
        ]),
      },
    });
  }
});

test.each(['nodenext', 'bundler'])(
  'resolves the merged Express declaration from @types under %s',
  async (moduleResolution) => {
    const files = {
      'consumer.ts': `import create, { type Express } from 'express';
const app: Express = create();
app.listen('bad');
const n: number = create();`,
      'application.ts': readFileSync(
        path.resolve(import.meta.dirname, '../fixtures/oss/nest-application.interface.ts'),
        'utf8'
      ),
      'node_modules/express/index.js': 'module.exports = () => ({})',
      'node_modules/@types/express/index.d.ts': `declare function create(): create.Express
declare namespace create { interface Express { listen(port: number): void } }
export = create`,
    };
    const { body } = await checkProject(files, { moduleResolution });
    expect(body).toMatchObject({
      result: {
        'consumer.ts': [
          { code: 'TS2345', start: { line: 3 } },
          { code: 'TS2322', start: { line: 4 } },
        ],
        'application.ts': expect.not.arrayContaining([
          expect.objectContaining({ start: expect.objectContaining({ line: 6 }) }),
        ]),
      },
    });
  }
);

test('follows an import-require alias to the namespace and keeps its module type', async () => {
  const files = {
    'hover.ts': readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss/workflow-hover.ts'), 'utf8'),
    'code-fixes.ts': readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss/workflow-code-fixes.ts'), 'utf8'),
    'node_modules/typescript/lib/tsserverlibrary.d.ts': `import ts = require('./typescript.js')
export = ts`,
    'node_modules/typescript/lib/typescript.d.ts': `declare namespace ts {
  interface Program { getSourceFile(fileName:string): unknown }
  interface QuickInfo {}
  interface Node {}
  interface CodeFixAction {}
  interface FileTextChanges { fileName:string }
}
export = ts`,
    'calls.ts': `import { getCodeFixes } from './code-fixes';
import { getHoverInfo } from './hover';
import type { Program } from 'typescript/lib/tsserverlibrary';
declare const program: Program;
declare const ts: typeof import('typescript/lib/tsserverlibrary');
getCodeFixes("workflow.ts", 0, 1, 9008, program, ts);
getCodeFixes("workflow.ts", 0, 1, 9008, program, 42);
getHoverInfo("workflow.ts", 0, program, ts);
getHoverInfo("workflow.ts", 0, program, 42);`,
    'consumer.ts': `import type { FileTextChanges } from 'typescript/lib/tsserverlibrary';
declare const patch: FileTextChanges;
const count: number = patch.fileName;`,
  };
  const { body } = await checkProject(files, { moduleResolution: 'bundler' });
  expect(body).toMatchObject({
    result: {
      'calls.ts': [
        { code: 'TS2345', start: { line: 7 } },
        { code: 'TS2345', start: { line: 9 } },
      ],
      'hover.ts': expect.not.arrayContaining([expect.objectContaining({ code: 'TS2305' })]),
      'code-fixes.ts': expect.not.arrayContaining([expect.objectContaining({ code: 'TS2305' })]),
      'consumer.ts': [{ code: 'TS2322', start: { line: 3, column: 7 } }],
    },
  });
  for (const line of [23, 25]) {
    expect(body).toMatchObject({
      result: {
        'code-fixes.ts': expect.not.arrayContaining([
          expect.objectContaining({ code: 'TS2345', start: expect.objectContaining({ line }) }),
        ]),
      },
    });
  }
});

test('relative module declarations augment only the module they resolve to', async () => {
  const files = {
    'src/utils.ts': readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss/cordis-utils.ts'), 'utf8'),
    'src/predicate.ts': `import {isObject} from './utils.ts'
function use(value: string | undefined) {
  if (isObject(value)) {
    const valid: string = value
    const invalid: number = value
  }
}`,
    'src/events.ts': readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss/cordis-events.ts'), 'utf8'),
    'src/callback.ts': `import type {Context} from './context.ts'
class Controller {
  build() {
    return function(this:Context) {
      const read=()=>this.baseUrl
      const invalid: number=read()
    }
  }
}`,
    'src/fiber.ts': readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss/cordis-fiber.ts'), 'utf8'),
    'src/context.ts': readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss/cordis-context.ts'), 'utf8'),
    'src/reflect.ts': readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss/cordis-reflect.ts'), 'utf8'),
    'src/client.ts': `import type { Context } from './context.ts'
declare const ctx: Context
const url: number = ctx.baseUrl
ctx.accessor(42, {})`,
    'other/context.ts': 'export interface Context { other:string }',
    'other/client.ts': `import type { Context } from './context.ts'
declare const ctx: Context
ctx.other
ctx.accessor`,
    'missing/client.ts': "import type { Context } from './context.ts'",
  };
  const { body } = await checkProject(files, { moduleResolution: 'bundler' });
  for (const line of [124, 235, 534]) {
    expect(body).toMatchObject({
      result: {
        'src/fiber.ts': expect.not.arrayContaining([
          expect.objectContaining({ code: 'TS2339', start: expect.objectContaining({ line }) }),
        ]),
      },
    });
  }
  expect(body).toMatchObject({
    result: {
      'src/predicate.ts': [{ code: 'TS2322', start: { line: 5 } }],
      'src/events.ts': expect.not.arrayContaining([
        expect.objectContaining({ code: 'TS2339', start: expect.objectContaining({ line: 142 }) }),
      ]),
      'src/callback.ts': [{ code: 'TS2322', start: { line: 6 } }],
      'src/client.ts': [
        { code: 'TS2322', start: { line: 3 } },
        { code: 'TS2345', start: { line: 4 } },
      ],
      'other/client.ts': [{ code: 'TS2339', start: { line: 4 } }],
      'missing/client.ts': [{ code: 'TS2307' }],
    },
  });
});

test.each([false, true])('keeps the narrowed Promise payload with supplied library=%s', async (library) => {
  const files = {
    ...(library
      ? {
          'lib.es5.d.ts': readFileSync(
            path.resolve(import.meta.dirname, '../fixtures/oss/typescript-es5.d.ts'),
            'utf8'
          ),
          'lib.es2015.promise.d.ts': readFileSync(
            path.resolve(import.meta.dirname, '../fixtures/oss/typescript-es2015-promise.d.ts'),
            'utf8'
          ),
        }
      : {}),
    'src/jsx/jsx-runtime.ts': readFileSync(
      path.resolve(import.meta.dirname, '../fixtures/oss/hono-jsx-runtime.ts'),
      'utf8'
    ),
    'src/jsx/intrinsic-element/components.ts': readFileSync(
      path.resolve(import.meta.dirname, '../fixtures/oss/hono-intrinsic-components.ts'),
      'utf8'
    ),
    'src/jsx/base.ts': readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss/hono-jsx-base.ts'), 'utf8'),
    'src/utils/html.ts': readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss/hono-html.ts'), 'utf8'),
    'src/helper/html/index.ts': readFileSync(
      path.resolve(import.meta.dirname, '../fixtures/oss/hono-helper-html.ts'),
      'utf8'
    ),
    'probe.ts': `import {html} from './src/helper/html'
async function use() {
 const result=html(['hello'] as unknown as TemplateStringsArray)
 if (result instanceof Promise) {
   const valid: string = await result
   const invalid: number = await result
 } else {
   const valid: string = result
   const invalid: number = result
 }
}`,
  };
  const { body } = await checkProject(files, { moduleResolution: 'bundler' });
  expect(body).toMatchObject({
    result: {
      'src/jsx/jsx-runtime.ts': expect.not.arrayContaining([
        expect.objectContaining({ start: expect.objectContaining({ line: 19 }) }),
      ]),
      'src/jsx/intrinsic-element/components.ts': expect.not.arrayContaining([
        expect.objectContaining({ code: 'TS2345', start: expect.objectContaining({ line: 117 }) }),
      ]),
      'probe.ts': [
        { code: 'TS2322', start: { line: 6 } },
        { code: 'TS2322', start: { line: 9 } },
      ],
    },
  });
});

test('distributes a direct type parameter and checks a wrapped union as a whole', async () => {
  const files = {
    'lib.es5.d.ts': readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss/typescript-es5.d.ts'), 'utf8'),
    'core/errors.ts': readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss/zod-errors.ts'), 'utf8'),
    'core/util.ts': readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss/zod-util.ts'), 'utf8'),
    'core/checks.ts': readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss/zod-checks.ts'), 'utf8'),
    'locales/en.ts': readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss/zod-en.ts'), 'utf8'),
    'consumer.ts': `type Formats = 'short' | 'long'
const good: Exclude<Formats,'long'> = 'short'
const bad: Exclude<Formats,'long'> = 'long'
type Whole<T,U> = [T] extends [U] ? 1 : 2
const valid: Whole<Formats,'short'> = 2
const invalid: Whole<Formats,'short'> = 1`,
  };
  const { body } = await checkProject(files, { moduleResolution: 'bundler' });
  for (const line of [102, 104, 105]) {
    expect(body).toMatchObject({
      result: {
        'locales/en.ts': expect.not.arrayContaining([
          expect.objectContaining({ code: 'TS2339', start: expect.objectContaining({ line }) }),
        ]),
      },
    });
  }
  expect(body).toMatchObject({
    result: {
      'consumer.ts': [
        { code: 'TS2322', start: { line: 3 } },
        { code: 'TS2322', start: { line: 6 } },
      ],
    },
  });
});

test('a bare arrow parameter shadows a global declaration when checking its body', async () => {
  const files = {
    'npmPackage.ts': readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss/vscode-npmPackage.ts'), 'utf8'),
    'env.d.ts': 'declare const name: void;',
  };
  const { body } = await checkProject(files);
  expect(body).toMatchObject({
    result: {
      'npmPackage.ts': expect.not.arrayContaining([
        expect.objectContaining({ code: 'TS2339', start: expect.objectContaining({ line: 122 }) }),
      ]),
    },
  });
});

test('a supplied DOM constructor narrows optional receivers on the successful branch', async () => {
  const files = {
    'shims.ts': readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss/vinext-shims.ts'), 'utf8'),
    'dom.d.ts': 'interface AbortSignal {} declare var AbortSignal: { prototype: AbortSignal; new(): AbortSignal };',
  };
  const { body } = await checkProject(files, { moduleResolution: 'bundler' });
  for (const line of [21_902, 21_972, 22_045]) {
    expect(body).toMatchObject({
      result: {
        'shims.ts': expect.not.arrayContaining([
          expect.objectContaining({ code: 'TS18048', start: expect.objectContaining({ line }) }),
        ]),
      },
    });
  }
});

test('a terminating instance guard excludes a merged interface regardless of declaration order', async () => {
  const files = {
    'chat.ts': readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss/vscode-chat.contribution.ts'), 'utf8'),
    'lib.es5.d.ts': readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss/typescript-es5.d.ts'), 'utf8'),
    'lib.es2022.error.d.ts': 'interface Error { cause?: unknown }',
  };
  const { body } = await checkProject(files, { moduleResolution: 'bundler' });
  expect(body).toMatchObject({
    result: {
      'chat.ts': expect.not.arrayContaining([
        expect.objectContaining({ code: 'TS2339', start: expect.objectContaining({ line: 298 }) }),
      ]),
    },
  });
});

test('unrelated conditional exits retain the constructor used in a later guard', async () => {
  const files = {
    'serve.ts': readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss/hono-serve-static.ts'), 'utf8'),
    'dom.d.ts': 'interface Response { body: unknown } declare var Response: { prototype: Response; new(): Response };',
  };
  const { body } = await checkProject(files);
  expect(body).toMatchObject({
    result: {
      'serve.ts': expect.not.arrayContaining([
        expect.objectContaining({ code: 'TS18047', start: expect.objectContaining({ line: 101 }) }),
      ]),
    },
  });
});
