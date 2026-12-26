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

test.each([
  { file: 'mermaid-pre-push.ts', code: 'TS2322', line: 456 },
  { file: 'mermaid-pre-push.ts', code: 'TS2322', line: 459 },
  { file: 'mermaid-pre-push.ts', code: 'TS2322', line: 468 },
  { file: 'quill-clipboard.ts', code: 'TS2322', line: 547 },
  { file: 'playwright-registry.ts', code: 'TS2322', line: 1366 },
  { file: 'playwright-registry.ts', code: 'TS2322', line: 1384 },
  { file: 'mermaid-pre-push.ts', code: 'TS2322', line: 132 },
  { file: 'playwright-teleReceiver.ts', code: 'TS18048', line: 337 },
  { file: 'playwright-teleReceiver.ts', code: 'TS2345', line: 348 },
  { file: 'yaml-tags.ts', code: 'TS2741', line: 74 },
  { file: 'yaml-lexer.ts', code: 'TS2345', line: 250 },
  { file: 'yaml-lexer.ts', code: 'TS2345', line: 341 },
  { file: 'yaml-Document.ts', code: 'TS2339', line: 138 },
  { file: 'yaml-Document.ts', code: 'TS2339', line: 139 },
  { file: 'yaml-Alias.ts', code: 'TS2304', line: 67 },
  { file: 'yaml-Alias.ts', code: 'TS2304', line: 99 },
  { file: 'yaml-Document.ts', code: 'TS2322', line: 104 },
  { file: 'yaml-tags.ts', code: 'TS18048', line: 119 },
  { file: 'yaml-tags.ts', code: 'TS18048', line: 121 },
  { file: 'yaml-tags.ts', code: 'TS18048', line: 125 },
  { file: 'cordis-fiber.ts', code: 'TS2339', line: 433 },
  { file: 'cordis-fiber.ts', code: 'TS2339', line: 545 },
  { file: 'cordis-fiber.ts', code: 'TS2345', line: 512 },
  { file: 'pi-client.ts', code: 'TS2554', line: 120 },
  { file: 'pi-client.ts', code: 'TS2554', line: 135 },
  { file: 'vinext-cache.ts', code: 'TS2339', line: 763 },
  { file: 'vinext-cache.ts', code: 'TS2339', line: 766 },
  { file: 'playwright-teleReceiver.ts', code: 'TS18048', line: 277 },
  { file: 'playwright-teleReceiver.ts', code: 'TS18048', line: 281 },
  { file: 'typescript-moduleNameResolver.ts', code: 'TS2322', line: 2403 },
  { file: 'typescript-moduleNameResolver.ts', code: 'TS2322', line: 2410 },
  { file: 'angular-event_emitter.ts', code: 'TS18048', line: 171 },
  { file: 'playwright-teleReceiver.ts', code: 'TS2339', line: 830 },
  { file: 'typescript-moduleNameResolver.ts', code: 'TS2322', line: 137 },
  { file: 'typescript-moduleNameResolver.ts', code: 'TS2345', line: 141 },
  { file: 'vue-core-resolveType.ts', code: 'TS18048', line: 1105 },
  { file: 'vinext-shims.ts', code: 'TS2322', line: 6651 },
  { file: 'vinext-shims.ts', code: 'TS2322', line: 7741 },
  { file: 'typescript-moduleNameResolver.ts', code: 'TS2322', line: 2538 },
  { file: 'typescript-moduleNameResolver.ts', code: 'TS2345', line: 3130 },
  { file: 'vinext-app-ssr-entry.ts', code: 'TS18048', line: 459 },
  { file: 'vinext-hybrid-client-route-owner-direct.ts', code: 'TS18047', line: 143 },
  { file: 'typescript-moduleNameResolver.ts', code: 'TS2345', line: 1011 },
  { file: 'typescript-moduleNameResolver.ts', code: 'TS2345', line: 1016 },
  { file: 'typescript-moduleNameResolver.ts', code: 'TS2345', line: 1019 },
  { file: 'opencode-region.tsx', code: 'TS18047', line: 123 },
  { file: 'opencode-region.tsx', code: 'TS18047', line: 129 },
  { file: 'vinext-shims.ts', code: 'TS18048', line: 21_902 },
  { file: 'vinext-shims.ts', code: 'TS18048', line: 21_972 },
  { file: 'vinext-shims.ts', code: 'TS18048', line: 22_045 },
  { file: 'vinext-app-ssr-entry.ts', code: 'TS18048', line: 853 },
  { file: 'babel-asyncIterator.ts', code: 'TS2322', line: 68 },
  { file: 'rxjs-observable-polyfill.ts', code: 'TS2554', line: 974 },
  { file: 'rxjs-observable-polyfill.ts', code: 'TS2339', line: 873 },
  { file: 'rxjs-observable-polyfill.ts', code: 'TS2339', line: 885 },
  { file: 'rxjs-observable-polyfill.ts', code: 'TS2339', line: 906 },
  { file: 'rxjs-observable-polyfill.ts', code: 'TS2339', line: 916 },
  { file: 'babel-asyncIterator.ts', code: 'TS2304', line: 83 },
  { file: 'tauri-dialog.ts', code: 'TS2339', line: 483 },
  { file: 'tauri-dialog.ts', code: 'TS2339', line: 513 },
  { file: 'tauri-dialog.ts', code: 'TS2339', line: 550 },
  { file: 'xstate-devTools.ts', code: 'TS2304', line: 22 },
  { file: 'xstate-devTools.ts', code: 'TS2304', line: 23 },
  { file: 'immer-immerClass.ts', code: 'TS2454', line: 156 },
  { file: 'quill-clipboard.ts', code: 'TS2304', line: 128 },
  { file: 'quill-clipboard.ts', code: 'TS2304', line: 557 },
  { file: 'quill-clipboard.ts', code: 'TS2304', line: 581 },
  { file: 'quill-clipboard.ts', code: 'TS2304', line: 611 },
  { file: 'payload-FormsManager.tsx', code: 'TS2304', line: 48 },
  { file: 'payload-FormsManager.tsx', code: 'TS2304', line: 366 },
  { file: 'scira-page.tsx', code: 'TS2304', line: 697 },
  { file: 'scira-page.tsx', code: 'TS2304', line: 2546 },
  { file: 'vscode-npmPackage.ts', code: 'TS2304', line: 118 },
  { file: 'hono-jsx-base.ts', code: 'TS2339', line: 175 },
  { file: 'hono-serve-static.ts', code: 'TS18047', line: 101 },
  { file: 'hono-mount.ts', code: 'TS2322', line: 85 },
  { file: 'hono-etag-digest.ts', code: 'TS18048', line: 77 },
  { file: 'hono-jsx-base.ts', code: 'TS2339', line: 442 },
  { file: 'hono-jsx-base.ts', code: 'TS2339', line: 420 },
  { file: 'hono-jsx-base.ts', code: 'TS2339', line: 422 },
  { file: 'vinext-shims.ts', code: 'TS2339', line: 15_945 },
  { file: 'vinext-shims.ts', code: 'TS2339', line: 15_947 },
  { file: 'zod-util.ts', code: 'TS18048', line: 965 },
  { file: 'zod-schemas.ts', code: 'TS2339', line: 648 },
  { file: 'zod-from-json-schema.ts', code: 'TS2339', line: 908 },
])('checks $file without an erroneous $code at line $line', async ({ file, code, line }) => {
  const source = readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss', file), 'utf8');
  const { body } = await checkProject({ [file]: source }, { moduleResolution: 'bundler' });
  expect(body).toEqual({
    result: {
      [file]: expect.not.arrayContaining([expect.objectContaining({ code, start: expect.objectContaining({ line }) })]),
    },
  });
});

test.each([
  {
    paths: { 'src/parse/cst-stringify.ts': 'yaml-cst-stringify.ts', 'src/parse/cst.ts': 'yaml-cst.ts' },
    file: 'src/parse/cst-stringify.ts',
    code: 'TS2339',
    line: 16,
  },
  {
    paths: { 'src/doc/anchors.ts': 'yaml-anchors.ts', 'src/rawjson.d.ts': 'yaml-rawjson.d.ts' },
    file: 'src/doc/anchors.ts',
    code: 'TS2339',
    line: 12,
  },
  {
    paths: { 'src/compose/resolve-props.ts': 'yaml-resolve-props.ts', 'src/parse/cst.ts': 'yaml-cst.ts' },
    file: 'src/compose/resolve-props.ts',
    code: 'TS18048',
    line: 55,
  },
  {
    paths: { 'src/parse/cst-stringify.ts': 'yaml-cst-stringify.ts', 'src/parse/cst.ts': 'yaml-cst.ts' },
    file: 'src/parse/cst-stringify.ts',
    code: 'TS2339',
    line: 37,
  },
  {
    paths: { 'fiber.ts': 'cordis-fiber.ts', 'lib.es5.d.ts': 'typescript-es5.d.ts' },
    file: 'fiber.ts',
    code: 'TS2339',
    line: 163,
  },
  {
    paths: { 'dependencies.ts': 'playwright-dependencies.ts', 'index.ts': 'playwright-registry.ts' },
    file: 'dependencies.ts',
    code: 'TS2307',
    line: 29,
  },
  {
    paths: { 'errors.ts': 'pi-errors.ts', 'lib.es5.d.ts': 'typescript-es5.d.ts' },
    file: 'errors.ts',
    code: 'TS2322',
    line: 28,
  },
  {
    paths: { 'unix.ts': 'pi-unix.ts', 'lib.es5.d.ts': 'typescript-es5.d.ts' },
    file: 'unix.ts',
    code: 'TS2554',
    line: 133,
  },
  {
    paths: { 'unix.ts': 'pi-unix.ts', 'lib.es5.d.ts': 'typescript-es5.d.ts' },
    file: 'unix.ts',
    code: 'TS2322',
    line: 109,
  },
  {
    paths: { 'errors.ts': 'pi-errors.ts', 'lib.es5.d.ts': 'typescript-es5.d.ts' },
    file: 'errors.ts',
    code: 'TS2339',
    line: 8,
  },
  {
    paths: { 'unix.ts': 'pi-unix.ts', 'lib.es5.d.ts': 'typescript-es5.d.ts' },
    file: 'unix.ts',
    code: 'TS2339',
    line: 295,
  },
  {
    paths: {
      'packages/rxjs/src/buffer-time.ts': 'rxjs-buffer-time.ts',
      'node_modules/@rxjs/observable-polyfill/index.ts': 'rxjs-observable-polyfill.ts',
    },
    file: 'packages/rxjs/src/buffer-time.ts',
    code: 'TS2339',
    line: 17,
  },
  {
    paths: { 'index.ts': 'better-auth-api-key-index.ts', 'lib.es5.d.ts': 'typescript-es5.d.ts' },
    file: 'index.ts',
    code: 'TS2339',
    line: 106,
  },
  {
    paths: { 'ChatMessage.tsx': 'excalidraw-ChatMessage.tsx', 'lib.es5.d.ts': 'typescript-es5.d.ts' },
    file: 'ChatMessage.tsx',
    code: 'TS2554',
    line: 62,
  },
  {
    paths: { 'index.ts': 'xstate-index.ts', 'devTools.ts': 'xstate-devTools.ts' },
    file: 'index.ts',
    code: 'TS1205',
    line: 16,
  },
  {
    paths: {
      'src/core/immerClass.ts': 'immer-immerClass.ts',
      'src/internal.ts': 'immer-internal.ts',
      'src/utils/common.ts': 'immer-common.ts',
    },
    file: 'src/core/immerClass.ts',
    code: 'TS2345',
    line: 56,
  },
  {
    paths: {
      'src/constructFrom/index.ts': 'datefns-constructFrom.ts',
      'lib.es5.d.ts': 'typescript-es5.d.ts',
      'lib.es2015.core.d.ts': 'typescript-es2015.core.d.ts',
    },
    file: 'src/constructFrom/index.ts',
    code: 'TS2769',
    line: 40,
  },
  {
    paths: {
      'src/constructFrom/index.ts': 'datefns-constructFrom.ts',
      'lib.es5.d.ts': 'typescript-es5.d.ts',
      'lib.es2015.core.d.ts': 'typescript-es2015.core.d.ts',
    },
    file: 'src/constructFrom/index.ts',
    code: 'TS2339',
    line: 38,
  },
  {
    paths: { 'core/compile.ts': 'zod-compile.ts', 'core/schemas.ts': 'zod-schemas.ts' },
    file: 'core/compile.ts',
    code: 'TS2345',
    line: 1465,
  },
  {
    paths: {
      'classic/schemas.ts': 'zod-classic-schemas.ts',
      'core/index.ts': 'zod-core-index.ts',
      'core/registries.ts': 'zod-registries.ts',
    },
    file: 'classic/schemas.ts',
    code: 'TS2322',
    line: 351,
  },
  {
    paths: { 'schemas.ts': 'zod-schemas.ts', 'util.ts': 'zod-util.ts', 'lib.es5.d.ts': 'typescript-es5.d.ts' },
    file: 'schemas.ts',
    code: 'TS2345',
    line: 2196,
  },
  {
    paths: {
      'errors.ts': 'zod-errors.ts',
      'core.ts': 'zod-core.ts',
      'util.ts': 'zod-util.ts',
      'lib.es5.d.ts': 'typescript-es5.d.ts',
    },
    file: 'errors.ts',
    code: 'TS2345',
    line: 293,
  },
])('checks project source $file without an erroneous $code at line $line', async ({ paths, file, code, line }) => {
  const files = Object.fromEntries(
    Object.entries(paths).map(([input, fixture]) => [
      input,
      readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss', fixture), 'utf8'),
    ])
  );
  const { body } = await checkProject(files, { moduleResolution: 'bundler' });
  expect(body).toMatchObject({
    result: {
      [file]: expect.not.arrayContaining([expect.objectContaining({ code, start: expect.objectContaining({ line }) })]),
    },
  });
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
