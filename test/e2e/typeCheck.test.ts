import { readFileSync } from 'node:fs';
import path from 'node:path';

import { expect, test } from 'vitest';
import { z } from 'zod';

import { call, checkProject, format } from '../helpers/worker';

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
        {
          code: 'TS2322',
          severity: 'error',
          start: { line: 5, column: 7 },
          end: { line: 5, column: 12 },
        },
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

test('keeps checking a call whose missing import comes from a global augmentation', async () => {
  const project = await checkProject({
    'a.d.ts': "export {}; declare global { import { ok } from 'missing'; }",
    'b.ts': "import 'unresolved'; const x = 1; const y = 2; const z = 3; ok(x); const bad: string = x;",
  });
  expect(project.body).toMatchObject({
    result: { 'b.ts': expect.arrayContaining([expect.objectContaining({ code: 'TS2322' })]) },
  });
});

test('keeps checking the file when repeated tuple spreads expand exponentially', async () => {
  const tuples = Array.from({ length: 8 }, (_, i) => `const a${i + 1} = [${`...a${i},`.repeat(10)}] as const;`);
  const project = await checkProject({
    'a.ts': `const a0 = [1, 'a'] as const;
${tuples.join('\n')}
export const expanded: [boolean] = a8;
export const wrong: number = 'a';`,
  });
  expect(project.body).toMatchObject({
    result: {
      'a.ts': expect.arrayContaining([expect.objectContaining({ code: 'TS2322', start: { line: 11, column: 14 } })]),
    },
  });
});

test('reads a member of deeply nested intersections with index signatures', async () => {
  const types = Array.from(
    { length: 10 },
    (_, i) => `type A${i + 1} = { b${i}: string } & A${i} & Record<string, any> & { [k: string]: any };`
  );
  const project = await checkProject({
    'a.ts': `type A0 = { a: number };\n${types.join('\n')}\nexport const f = (t: A10): string => t.a;`,
  });
  expect(project.body).toMatchObject({ result: { 'a.ts': [{ code: 'TS2322', start: { line: 12 } }] } });
});

test.each([
  { form: 'a named import', source: "import { x } from './next'; export = x;" },
  { form: 'a default import', source: "import x from './next'; export = x;" },
  { form: 'an alias of a member', source: "import { x } from './next'; import y = x.y; export = y;" },
])('ends for modules that export $form of each other', async ({ source }) => {
  const files = {
    'a.ts': source.replace('./next', './b'),
    'b.ts': source.replace('./next', './a'),
    'use.ts': "import { x } from './a'; import y from './b'; let z: x = y; const n: number = 'a';",
  };
  const project = await checkProject(files);
  expect(project.body).toMatchObject({
    result: { 'use.ts': expect.arrayContaining([expect.objectContaining({ code: 'TS2322' })]) },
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
  const ambiguous = await checkProject({
    '\uD800.ts': 'let n: string = 1',
    '\uD801.ts': 'let n: number = 1',
  });
  expect(ambiguous.status).toBe(400);
  const invalid = await checkProject({ '\uDC00.ts': '' });
  expect(invalid.status).toBe(400);
  const valid = await checkProject({ '\uFFFD.ts': 'let n: string = 1', '🎶.ts': '' });
  expect(valid.body).toMatchObject({ result: { '\uFFFD.ts': [{ code: 'TS2322' }], '🎶.ts': [] } });
});

test('rejects ambiguous paths instead of combining their declarations', async () => {
  const response = await checkProject({
    'folder/../a.ts': 'export const a=1',
    'a.ts': 'export const a=2',
  });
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
  { file: 'zod-core.ts', absent: { TS7010: [10] } },
  { file: 'valtio-applyChanges.ts', absent: { TS2345: [120, 128] } },
  { file: 'valtio-vanilla.ts', absent: { TS2345: [268] } },
  { file: 'konva-Stage.ts', absent: { TS2339: [515, 526, 578, 841] } },
  { file: 'konva-Node.ts', absent: { TS2339: [566, 567, 568, 569, 2185, 2186] } },
  {
    file: 'src/shapes/Text.ts',
    paths: {
      'src/shapes/Text.ts': 'konva-Text.ts',
      'src/Shape.ts': 'konva-Shape.ts',
      'src/Node.ts': 'konva-Node.ts',
    },
    absent: { TS2339: [201, 202, 203, 204] },
  },
  { file: 'reselect-createSelectorCreator.ts', absent: { TS2304: [58, 89, 320] } },
  { file: 'reselect-utils.ts', absent: { TS2345: [90] } },
  { file: 'reselect-weakMapMemoize.ts', absent: { TS18047: [284, 287, 297, 300, 313, 321] } },
  { file: 'ufo-utils.ts', absent: { TS2339: [78] } },
  { file: 'hono-base.ts', absent: { TS18048: [424] } },
  { file: 'algorithmsTS-swap_sort.ts', absent: { TS2538: [23, 24] } },
  {
    file: 'src/core/finalize.ts',
    paths: {
      'src/core/finalize.ts': 'immer-finalize.ts',
      'src/internal.ts': 'immer-internal.ts',
      'src/utils/common.ts': 'immer-common.ts',
    },
    absent: { TS7006: [272, 538] },
  },
  { file: 'neutrium-bigint.ts', absent: { TS2322: [184, 190] } },
  { file: 'angular-style-normalizer.ts', absent: { TS2322: [30] } },
  { file: 'mermaid-pre-push.ts', absent: { TS2322: [456, 459, 468, 132] } },
  { file: 'quill-clipboard.ts', absent: { TS2322: [547], TS2304: [128, 557, 581, 611] } },
  { file: 'playwright-registry.ts', absent: { TS2322: [1366, 1384] } },
  {
    file: 'playwright-teleReceiver.ts',
    absent: { TS18048: [337, 277, 281], TS2345: [348], TS2339: [830] },
  },
  { file: 'yaml-tags.ts', absent: { TS2741: [74], TS18048: [119, 121, 125] } },
  { file: 'yaml-lexer.ts', absent: { TS2345: [250, 341] } },
  { file: 'yaml-Document.ts', absent: { TS2339: [138, 139], TS2322: [104] } },
  { file: 'yaml-Alias.ts', absent: { TS2304: [67, 99] } },
  { file: 'cordis-fiber.ts', absent: { TS2339: [433, 545], TS2345: [512, 622] } },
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
  {
    file: 'rxjs-observable-polyfill.ts',
    absent: { TS2554: [974], TS2339: [873, 885, 906, 916, 1248] },
  },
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
  { file: 'vscode-markdownRenderer.ts', absent: { TS18047: [453] } },
  {
    file: 'partials.ts',
    paths: { 'partials.ts': 'fresh-partials.ts', 'reviver.ts': 'fresh-reviver.ts' },
    absent: { TS2339: [546] },
  },
  { file: 'hono-dom-render.ts', absent: { TS2322: [168, 275] } },
  { file: 'hono-jsx-base.ts', absent: { TS2339: [175, 442, 420, 422] } },
  { file: 'hono-serve-static.ts', absent: { TS18047: [101] } },
  { file: 'tanstack-router-manifest.ts', absent: { TS2322: [26] } },
  { file: 'ant-design-useLocalStorage.ts', absent: { TS2339: [38] } },
  { file: 'lexical-commenting.ts', absent: { TS2339: [270, 271, 272] } },
  { file: 'excalibur-bezier-curve.ts', absent: { TS2322: [32, 47], TS2345: [158] } },
  { file: 'actual-openid.ts', absent: { TS18048: [273] } },
  { file: 'storybook-prepare-trial.ts', absent: { TS2322: [50] } },
  { file: 'hono-mount.ts', absent: { TS2322: [85] } },
  { file: 'hono-etag-digest.ts', absent: { TS18048: [77] } },
  { file: 'zod-util.ts', absent: { TS18048: [965] } },
  { file: 'zod-schemas.ts', absent: { TS2339: [648] } },
  { file: 'zod-from-json-schema.ts', absent: { TS2339: [908] } },
  {
    file: 'src/parse/cst-stringify.ts',
    paths: {
      'src/parse/cst-stringify.ts': 'yaml-cst-stringify.ts',
      'src/parse/cst.ts': 'yaml-cst.ts',
    },
    absent: { TS2339: [16, 37] },
  },
  {
    file: 'src/doc/anchors.ts',
    paths: { 'src/doc/anchors.ts': 'yaml-anchors.ts', 'src/rawjson.d.ts': 'yaml-rawjson.d.ts' },
    absent: { TS2339: [12] },
  },
  {
    file: 'src/compose/resolve-props.ts',
    paths: {
      'src/compose/resolve-props.ts': 'yaml-resolve-props.ts',
      'src/parse/cst.ts': 'yaml-cst.ts',
    },
    absent: { TS18048: [55] },
  },
  {
    file: 'fiber.ts',
    paths: { 'fiber.ts': 'cordis-fiber.ts', 'lib.es5.d.ts': 'typescript-es5.d.ts' },
    absent: { TS2339: [163] },
  },
  {
    file: 'dependencies.ts',
    paths: {
      'dependencies.ts': 'playwright-dependencies.ts',
      'index.ts': 'playwright-registry.ts',
    },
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
    paths: {
      'ChatMessage.tsx': 'excalidraw-ChatMessage.tsx',
      'lib.es5.d.ts': 'typescript-es5.d.ts',
    },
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
    paths: {
      'schemas.ts': 'zod-schemas.ts',
      'util.ts': 'zod-util.ts',
      'lib.es5.d.ts': 'typescript-es5.d.ts',
    },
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
    expect(body).toMatchObject({
      result: { 'consumer.ts': [{ code: 'TS2322', start: { line: 2, column: 7 } }] },
    });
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

test('a namespace import sees star exports inside an ambient module', async () => {
  const { body } = await checkProject({
    'pathTransform.ts': fixture('babylon-pathTransform.ts'),
    'fs.d.ts': `declare module 'node:fs' {
      export function existsSync(path: string): boolean;
      export function writeFileSync(path: string, text: string): void;
    }
    declare module 'fs' { export * from 'node:fs'; }`,
  });
  for (const line of [227, 228]) {
    const missing = expect.objectContaining({ code: 'TS2339', start: expect.objectContaining({ line }) });
    expect(body).toMatchObject({ result: { 'pathTransform.ts': expect.not.arrayContaining([missing]) } });
  }
});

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
  expect(body).toMatchObject({
    result: { 'src/consumer.ts': [{ code: 'TS2339', start: { line: 3, column: 13 } }] },
  });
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
        expect.objectContaining({
          code: 'TS2345',
          start: expect.objectContaining({ line: 117 }),
        }),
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

test.each(['nodenext', 'bundler'])('applies explicit import and export policy under %s', async (moduleResolution) => {
  const files = {
    'api.ts': 'export interface Config { id: string }\nexport const ready = true',
    'barrel.ts': "export { Config as Options } from './api.js'",
    'entry.ts': `import { ready } from './api.ts'
import type { Config } from './api.ts'
export type { Config as Safe } from './api.ts'
export { Config as Alias } from './api.js'
export { Options } from './barrel.js'
const later = import('./api.ts')
const valid: Config = { id: 'ok' }
const wrong: string = ready`,
  };
  const { body } = await checkProject(files, {
    moduleResolution,
    isolatedModules: true,
    allowImportingTsExtensions: false,
  });
  expect(body).toMatchObject({
    result: {
      'api.ts': [],
      'barrel.ts': [{ code: 'TS1205', start: { line: 1, column: 10 } }],
      'entry.ts': [
        { code: 'TS5097', start: { line: 1, column: 23 }, end: { line: 1, column: 33 } },
        { code: 'TS1205', start: { line: 4, column: 10 }, end: { line: 4, column: 25 } },
        { code: 'TS1205', start: { line: 5, column: 10 } },
        { code: 'TS5097', start: { line: 6, column: 22 } },
        { code: 'TS2322', start: { line: 8, column: 7 } },
      ],
    },
  });
  const defaults = await checkProject(files, { moduleResolution });
  expect(defaults.body).toMatchObject({
    result: { 'barrel.ts': [], 'entry.ts': [{ code: 'TS2322' }] },
  });
});

test.each([true, false])(
  'tracks suppressed diagnostics and unused scalar expectations with strict=%s',
  async (strict) => {
    const files = {
      'score.ts': 'export const score = 4',
      'app.ts': `// @ts-expect-error
import { score } from './score.ts'
// @ts-expect-error
const bad: string = score
// @ts-expect-error
// verified against the import above
const stale: number = score
// @ts-ignore @ts-expect-error
const ignored: number = score
const check: string = score`,
    };
    const { body } = await checkProject(files, {
      strict,
      moduleResolution: strict ? 'nodenext' : 'bundler',
      allowImportingTsExtensions: false,
      reportUnusedExpectError: true,
    });
    expect(body).toMatchObject({
      result: {
        'app.ts': [
          { code: 'TS2578', start: { line: 5, column: 1 }, end: { line: 5, column: 20 } },
          { code: 'TS2322', start: { line: 10, column: 7 } },
        ],
      },
    });
  }
);

test.each(['quill-clipboard.ts', 'babel-setPrototypeOf.ts', 'rxjs-observable-polyfill.ts'])(
  'does not report an unused expectation without enough evidence in %s',
  async (file) => {
    const source = readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss', file), 'utf8');
    const { body } = await checkProject({ [file]: source }, { reportUnusedExpectError: true });
    expect(body).toMatchObject({
      result: { [file]: expect.not.arrayContaining([expect.objectContaining({ code: 'TS2578' })]) },
    });
  }
);

test('checks structural generic inputs and explicit browser declarations', async () => {
  const files = {
    'globals.d.ts': `declare module 'catalog' { export function unwrap<T>(input: { item: T }): T; }
interface Window { items: number }`,
    'main.ts': `import { unwrap } from 'catalog'
export const valid: number = unwrap({ item: 7 })
export const wrong: string = unwrap({ item: 7 })
export const quantity: string = window.items
export const missing = window.unlisted
window.fetch('/items')`,
  };
  const { body } = await checkProject(files);
  expect(body).toMatchObject({
    result: {
      'globals.d.ts': [],
      'main.ts': [
        { code: 'TS2322', start: { line: 3 } },
        { code: 'TS2322', start: { line: 4 } },
        { code: 'TS2339', start: { line: 5, column: 31 } },
      ],
    },
  });
});

test.each(['js', 'ts'])('points a missing expression at the following token in %s', async (extension) => {
  const file = 'syntax.' + extension;
  const { body } = await checkProject({ [file]: 'const item = /* placeholder */\n  ;' });
  expect(body).toMatchObject({
    result: {
      [file]: [{ code: 'TS1109', start: { line: 2, column: 3 }, end: { line: 2, column: 4 } }],
    },
  });
});

test('requires constructors to initialize fields typed through a namespace export', async () => {
  const files = {
    'menu.ts': fixture('phaser-MainMenu.ts'),
    'scene.d.ts': `declare namespace Phaser {
      class Scene {}
      namespace GameObjects { class Image {} class Text {} }
    }
    declare module 'phaser' { export = Phaser }`,
  };
  const { body } = await checkProject(files);
  expect(body).toMatchObject({
    result: {
      'menu.ts': expect.arrayContaining(
        [5, 6, 7].map((line) =>
          expect.objectContaining({
            code: 'TS2564',
            start: expect.objectContaining({ line, column: 5 }),
          })
        )
      ),
    },
  });
});

test('reports untyped callback bindings when an imported function is unavailable', async () => {
  const source = fixture('phaser-PhaserGame.tsx');
  const { body } = await checkProject({ 'ui.tsx': source });
  expect(body).toMatchObject({
    result: {
      'ui.tsx': expect.arrayContaining([
        expect.objectContaining({
          code: 'TS7031',
          start: expect.objectContaining({ line: 16, column: 84 }),
        }),
        expect.objectContaining({
          code: 'TS7006',
          start: expect.objectContaining({ line: 16, column: 106 }),
        }),
      ]),
    },
  });
});

test('checks JSX attributes independently of whether JSX compilation is enabled', async () => {
  const files = {
    'jsx.d.ts': 'declare namespace JSX {interface IntrinsicElements { output: { title: string } } }',
    'panel.tsx': `export const Panel = (props: { count:number }) => <output title={props.count} />
export const view = <Panel count="one" />`,
    'main.ts': "import {view} from './panel.js'; export {view}",
  };
  const disabled = await checkProject(files, { jsx: false });
  expect(disabled.body).toMatchObject({
    result: {
      'panel.tsx': [{ code: 'TS17004' }, { code: 'TS2322' }, { code: 'TS17004' }, { code: 'TS2322' }],
      'main.ts': [{ code: 'TS6142' }],
    },
  });
  const enabled = await checkProject(files, { jsx: true });
  expect(enabled.body).toMatchObject({
    result: { 'panel.tsx': [{ code: 'TS2322' }, { code: 'TS2322' }], 'main.ts': [] },
  });
});

test.each([true, false])('checks false branches of boolean discriminants with strict=%s', async (strict) => {
  const source = fixture('zod-schemas.ts');
  const { body } = await checkProject({ 'schemas.ts': source }, { strict, moduleResolution: 'bundler' });
  for (const line of [2880, 2902, 2962]) {
    const expected = expect.objectContaining({
      code: 'TS2339',
      start: expect.objectContaining({ line }),
    });
    expect(body).toMatchObject({
      result: {
        'schemas.ts': strict ? expect.not.arrayContaining([expected]) : expect.arrayContaining([expected]),
      },
    });
  }
});

test.each([true, false])('checks symbol-keyed function fallbacks with strict=%s', async (strict) => {
  const files = {
    'src/jsx/base.ts': fixture('hono-jsx-base.ts'),
    'src/jsx/constants.ts': fixture('hono-jsx-constants.ts'),
    'src/jsx/dom/render.ts': fixture('hono-dom-render.ts'),
  };
  const { body } = await checkProject(files, { strict, moduleResolution: 'bundler' });
  for (const line of [168, 275]) {
    const mismatch = expect.objectContaining({
      code: 'TS2322',
      start: expect.objectContaining({ line }),
    });
    expect(body).toMatchObject({
      result: { 'src/jsx/dom/render.ts': expect.not.arrayContaining([mismatch]) },
    });
  }
  for (const line of [355, 357]) {
    const member = expect.objectContaining({
      code: 'TS2339',
      start: expect.objectContaining({ line }),
    });
    expect(body).toMatchObject({
      result: {
        'src/jsx/dom/render.ts': strict ? expect.not.arrayContaining([member]) : expect.arrayContaining([member]),
      },
    });
  }
});

test('checks implicit declarations, nullable physics objects and merged namespace classes', async () => {
  const files = {
    'Shooter.ts': fixture('ourcade-Shooter.ts'),
    'Ball.ts': fixture('ourcade-Ball.ts'),
    'PlayerController.ts': fixture('ourcade-PlayerController.ts'),
    'game.ts': fixture('catchthecat-game.ts'),
    'phaser.d.ts': `declare namespace Phaser {
      namespace Physics { namespace Arcade { class Sprite { x: number; y: number; body: {x: number; y: number; enable: boolean} | null } } }
      namespace Display {
        namespace Color { namespace Interpolate { function ColorWithColor(...args: unknown[]): unknown } }
        class Color { static ValueToColor(v: number): Color; static GetColor(...args: unknown[]): number }
      }
    }
    declare module 'phaser' { export = Phaser }`,
  };
  const { body } = await checkProject(files);
  expect(body).toMatchObject({
    result: {
      'Shooter.ts': expect.arrayContaining(lines('TS7010', 21, 22, 24, 25, 26)),
      'Ball.ts': expect.arrayContaining(lines('TS2531', 98, 99, 101)),
      'game.ts': expect.arrayContaining(lines('TS7008', 77)),
    },
  });
  expect(body).toMatchObject({
    result: { 'game.ts': expect.not.arrayContaining(lines('TS7006', 83)) },
  });
  for (const item of lines('TS2339', 222, 223, 234, 241, 274, 275, 286, 293)) {
    expect(body).toMatchObject({
      result: { 'PlayerController.ts': expect.not.arrayContaining([item]) },
    });
  }
});

test('resolves the global Buffer declaration and its value inside an ambient module', async () => {
  const { body } = await checkProject({
    'redis.ts': fixture('socketio-redis.ts'),
    'node_modules/@types/node/buffer.d.ts': `declare module "node:buffer" {
      global {
        interface Buffer extends Uint8Array {}
        var Buffer: { from(data: unknown): Buffer };
      }
    }`,
  });
  const missing = expect.objectContaining({ code: 'TS2591', message: expect.stringContaining("'Buffer'") });
  for (const diagnostic of [missing, ...lines('TS2693', 177)]) {
    expect(body).toMatchObject({ result: { 'redis.ts': expect.not.arrayContaining([diagnostic]) } });
  }
});

test('keeps the possibly missing value of a variable that a string extends', async () => {
  const { body } = await checkProject({ 'server.ts': fixture('socketio-engine.io-server.ts') }, { strict: true });
  expect(body).toMatchObject({ result: { 'server.ts': expect.arrayContaining(lines('TS18048', 1175)) } });
});

test('gives values the types that they have without null checks', async () => {
  const files = {
    'elements/element.line.ts': fixture('chartjs-element.line.ts'),
    'elements/element.point.ts': fixture('chartjs-element.point.ts'),
    'core/core.element.ts': fixture('chartjs-core.element.ts'),
    'picker-gradient.ts': fixture('playcanvas-picker-gradient.ts'),
    'use.ts': `const state = { list: [] }; state.list = [1, 2];
const take = (list = []) => list; take([1]);
export const last = (list: string[]): string => list.length && list[0];
export const bad = (list: string[]): string => list.length;`,
  };
  const { body } = await checkProject(files, { browser: true, moduleResolution: 'bundler', strict: false });
  const { result } = body as { result: Record<string, { code: string; start: { line: number } }[]> };
  const errors = Object.values(result)
    .flat()
    .filter(({ code }) => code === 'TS2322' || code === 'TS2345');
  expect(errors).toMatchObject([{ code: 'TS2322', start: { line: 4 } }]);
});

test('checks optional style values and callbacks, array removal and ShadowRoot guards', async () => {
  const files = {
    'panzoom.ts': fixture('panzoom-panzoom.ts'),
    'types.ts': fixture('panzoom-types.ts'),
    'isAttached.ts': fixture('panzoom-isAttached.ts'),
    'pointers.ts': fixture('panzoom-pointers.ts'),
  };
  const { body } = await checkProject(files, { browser: true, moduleResolution: 'bundler' });
  for (const issue of lines('TS18048', 138, 542)) {
    expect(body).toMatchObject({ result: { 'panzoom.ts': expect.not.arrayContaining([issue]) } });
  }
  expect(body).toMatchObject({
    result: {
      'panzoom.ts': expect.arrayContaining([
        ...lines('TS2322', 78, 82, 88),
        ...lines('TS2345', 277, 279, 284),
        ...lines('TS2722', 446),
        ...lines('TS18048', 112),
      ]),
      'pointers.ts': expect.arrayContaining(lines('TS2322', 59)),
      'isAttached.ts': expect.not.arrayContaining(lines('TS2339', 11)),
    },
  });
});

test('resolves merged namespace members and pinpoints nested object and nullable arithmetic errors', async () => {
  const files = {
    'gameScene.ts': fixture('starfall-gameScene.ts'),
    'scoreScene.ts': fixture('starfall-scoreScene.ts'),
    'welcomeScene.ts': fixture('starfall-welcomeScene.ts'),
    'src/Game.ts': fixture('ourcade-Game.ts'),
    'config.ts': fixture('ourcade-config.ts'),
    'factory.d.ts': fixture('ourcade-GameObjectFactory.d.ts'),
    'DescentController.ts': fixture('ourcade-DescentController.ts'),
    'early.d.ts':
      'declare namespace Phaser { namespace GameObjects { class Image { original: true } } class Game { scene: Scene } }',
    'later.d.ts': `declare namespace Phaser {
      namespace GameObjects {
        class Text { text:string }
        class GameObjectFactory { text(x:number,y:number,value:string,style?:{font?: string}): Phaser.GameObjects.Text }
      }
      namespace Tweens { class Tween {getValue(): number | null} }
      namespace Types { namespace Core { type GameConfig = {physics?: {arcade?: {gravity?: {x: number;y:number}}}} } }
      class Scene { add: Phaser.GameObjects.GameObjectFactory; input: { on(name: string, callback: Function, context: unknown): void } }
    }
    declare module 'phaser' { export = Phaser }`,
  };

  const { body } = await checkProject(files, { moduleResolution: 'bundler' });
  expect(body).toMatchObject({
    result: {
      'gameScene.ts': expect.arrayContaining([
        ...lines('TS2353', 41),
        ...lines('TS2683', 62, 63, 65, 72, 73, 75, 76, 78),
        ...lines('TS7006', 63, 73),
      ]),
      'scoreScene.ts': expect.arrayContaining([...lines('TS2353', 21, 25), ...lines('TS2683', 28)]),
      'welcomeScene.ts': expect.arrayContaining(lines('TS2353', 16, 20)),
      'config.ts': expect.arrayContaining(lines('TS2741', 14)),
      'DescentController.ts': expect.arrayContaining(lines('TS18047', 131)),
    },
  });
  for (const member of lines('TS2339', 56, 59, 63)) {
    expect(body).toMatchObject({ result: { 'src/Game.ts': expect.not.arrayContaining([member]) } });
  }
});

test.each([true, false])(
  'reports redeclarations that overwrite or hide inherited fields with strict=%s',
  async (strict) => {
    const files = {
      'src/sprites/block.ts': fixture('catchthecat-block.ts'),
      'src/sprites/cat.ts': fixture('catchthecat-cat.ts'),
      'src/scenes/mainScene.ts': fixture('catchthecat-mainScene.ts'),
      'phaser.d.ts': `declare namespace Phaser {
 class Scene { game: unknown }
 namespace GameObjects { class GameObject { scene: Scene } class Arc extends GameObject {} class Sprite extends GameObject {} }
 }`,
    };
    const { body } = await checkProject(files, { strict, moduleResolution: 'bundler' });
    expect(body).toMatchObject({
      result: {
        'src/sprites/block.ts': expect.arrayContaining([...lines('TS2415', 3), ...lines('TS2612', 7)]),
        'src/sprites/cat.ts': expect.arrayContaining([...lines('TS2415', 7), ...lines('TS2612', 8)]),
        'src/scenes/mainScene.ts': expect.arrayContaining(lines('TS2612', 38)),
      },
    });
  }
);

test('private names of different classes do not share an inherited field', async () => {
  const { body } = await checkProject({
    'replay-subject.ts': fixture('rxjs-replay-subject.ts'),
    'per-subscription-subject-base.ts': fixture('rxjs-per-subscription-subject-base.ts'),
  });
  expect(body).toMatchObject({
    result: { 'replay-subject.ts': expect.not.arrayContaining(lines('TS2612', 13)) },
  });
});

test.each([
  ['what await gives', `${interfaceLayers()}\nexport async function f(a: L16_0) { const n: string = await a; }`],
  ['whether it can be called', `${interfaceLayers()}\nexport function f(a: L16_0) { const n: () => void = a; }`],
  ['calls that take a long union', callsWithUnion()],
])(
  'checks types with many shared bases for %s without looking at a base again',
  async (_, code) => {
    const { body } = await checkProject({ 'a.ts': code }, {});
    expect(body).toMatchObject({ result: { 'a.ts': [{ start: { line: code.split('\n').length } }] } });
  },
  10_000
);

test('checks calls to the resolver of an untyped Promise inside nested callbacks', async () => {
  const { body } = await checkProject(
    {
      'BallGrid.ts': fixture('ourcade-BallGrid.ts'),
      'DescentController.ts': fixture('ourcade-DescentController.ts'),
    },
    { moduleResolution: 'bundler' }
  );
  expect(body).toMatchObject({
    result: {
      'BallGrid.ts': expect.arrayContaining(lines('TS2794', 242, 448)),
      'DescentController.ts': expect.arrayContaining(lines('TS2794', 78)),
    },
  });
});

test('checks dynamic keys and optional array indices inside a callback', async () => {
  const { body } = await checkProject(
    {
      'src/i18n.ts': fixture('catchthecat-i18n.ts'),
      'src/data.ts': fixture('catchthecat-data.ts'),
      'src/index.ts': fixture('catchthecat-index.ts'),
      'src/scenes/mainScene.ts': fixture('catchthecat-mainScene.ts'),
      'src/solvers/defaultSolver.ts': fixture('catchthecat-defaultSolver.ts'),
    },
    { moduleResolution: 'bundler', browser: true }
  );
  expect(body).toMatchObject({
    result: {
      'src/i18n.ts': expect.arrayContaining(lines('TS7053', 4)),
      'src/index.ts': expect.arrayContaining(lines('TS7015', 5)),
      'src/solvers/defaultSolver.ts': expect.arrayContaining(lines('TS2538', 8, 9, 10)),
    },
  });
});

test('an assignment inside a condition only narrows the assigned name', async () => {
  const { body } = await checkProject({
    'intlFormatDistance/index.ts': fixture('datefns-intlFormatDistance.ts'),
    'differenceInCalendarDays/index.ts': 'export declare function differenceInCalendarDays(a:unknown,b:unknown):number',
  });
  for (const member of lines('TS2339', 175, 178, 181, 184)) {
    expect(body).toMatchObject({
      result: { 'intlFormatDistance/index.ts': expect.not.arrayContaining([member]) },
    });
  }
});

test('a parameter initializer permits undefined when calling a decoder', async () => {
  const { body } = await checkProject(
    {
      'url.ts': fixture('ufo-url.ts'),
      'parse.ts': fixture('ufo-parse.ts'),
      'encoding.ts': 'export function decode(text:string|number=""):string { return String(text) }',
    },
    { moduleResolution: 'bundler' }
  );
  for (const member of lines('TS2345', 32, 33, 34)) {
    expect(body).toMatchObject({ result: { 'url.ts': expect.not.arrayContaining([member]) } });
  }
});

test('writing through an assertion preserves the original canvas style declaration', async () => {
  const { body } = await checkProject(
    {
      'Canvas.ts': fixture('konva-Canvas.ts'),
      'Util.ts': 'export declare const Util:{createCanvasElement():HTMLCanvasElement}',
    },
    { browser: true, moduleResolution: 'bundler' }
  );
  for (const member of lines('TS2339', 54, 55, 56, 57, 58, 59, 60)) {
    expect(body).toMatchObject({ result: { 'Canvas.ts': expect.not.arrayContaining([member]) } });
  }
});

function lines(code: string, ...numbers: number[]): unknown[] {
  return numbers.map((line) => expect.objectContaining({ code, start: expect.objectContaining({ line }) }));
}

function fixture(name: string): string {
  return readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss', name), 'utf8');
}

test('checks resolved side-effect imports under an explicit extension policy', async () => {
  const files = {
    'mod.ts': fixture('fresh-mod.ts'),
    'polyfills.ts': fixture('fresh-polyfills.ts'),
    'preact_hooks_client.ts': fixture('fresh-preact_hooks_client.ts'),
    'partials.ts': fixture('fresh-partials.ts'),
  };
  const { body } = await checkProject(files, {
    allowImportingTsExtensions: false,
    moduleResolution: 'bundler',
  });
  for (const line of [1, 2, 3]) {
    const banned = expect.objectContaining({
      code: 'TS5097',
      start: expect.objectContaining({ line, column: 8 }),
    });
    expect(body).toMatchObject({ result: { 'mod.ts': expect.arrayContaining([banned]) } });
  }
});

test.each([true, false])(
  'checks JSX on lazy imports with allowImportingTsExtensions=%s',
  async (allowImportingTsExtensions) => {
    const files = {
      'ImageNode.tsx': fixture('lexical-ImageNode.tsx'),
      'ImageComponent.tsx': fixture('lexical-ImageComponent.tsx'),
    };
    const { body } = await checkProject(files, {
      allowImportingTsExtensions,
      jsx: false,
      moduleResolution: 'bundler',
    });
    const missing = expect.objectContaining({
      code: 'TS6142',
      start: expect.objectContaining({ line: 60, column: 48 }),
    });
    expect(body).toMatchObject({ result: { 'ImageNode.tsx': expect.arrayContaining([missing]) } });
  }
);

test('uses supplied React JSX declarations for intrinsic elements', async () => {
  const files = {
    'LexicalErrorBoundary.tsx': fixture('lexical-LexicalErrorBoundary.tsx'),
    'node_modules/@types/react/index.d.ts': fixture('definitely-typed-react-index.d.ts'),
    'node_modules/@types/react/jsx-runtime.d.ts': fixture('definitely-typed-react-jsx-runtime.d.ts'),
    'node_modules/@types/react/global.d.ts': fixture('definitely-typed-react-global.d.ts'),
    'ui.tsx': 'const valid = <div id="menu" />; const invalid = <div id={5} />;',
  };
  const { body } = await checkProject(files, { moduleResolution: 'bundler' });
  expect(body).toMatchObject({
    result: {
      'LexicalErrorBoundary.tsx': expect.not.arrayContaining([expect.objectContaining({ code: 'TS7026' })]),
      'ui.tsx': [{ code: 'TS2322' }],
    },
  });
});

test('finds intrinsic declarations through classic React factory bindings', async () => {
  const files = {
    'ExampleErrorBoundary.tsx': fixture('lexical-ExampleErrorBoundary.tsx'),
    'CopyButton.tsx': fixture('lexical-CopyButton.tsx'),
    'node_modules/@lexical/react/LexicalErrorBoundary.tsx': fixture('lexical-LexicalErrorBoundary.tsx'),
    'node_modules/@types/react/index.d.ts': fixture('definitely-typed-react-index.d.ts'),
    'node_modules/@types/react/global.d.ts': fixture('definitely-typed-react-global.d.ts'),
  };
  const { body } = await checkProject(files, { moduleResolution: 'bundler' });
  const missing = expect.objectContaining({ code: 'TS7026' });
  expect(body).toMatchObject({
    result: {
      'ExampleErrorBoundary.tsx': expect.not.arrayContaining([missing]),
      'CopyButton.tsx': expect.not.arrayContaining([missing]),
    },
  });
});

interface ConsumerError {
  code: string;
  start: { line: number };
}

test.each<{
  name: string;
  files: Record<string, string>;
  use: string;
  useError: ConsumerError | ConsumerError[];
  absent: [file: string, text: string][];
}>([
  {
    name: 'names from a destructured export',
    files: { 'ComputerStore.ts': fixture('SkyOffice-ComputerStore.ts') },
    use: "import { openComputerDialog, missing } from './ComputerStore';\nopenComputerDialog;",
    useError: { code: 'TS2305', start: { line: 1 } },
    absent: [['use.ts', 'openComputerDialog']],
  },
  {
    name: 'members that a global augmentation adds to a namespace',
    files: {
      'MyPlayer.ts': fixture('SkyOffice-MyPlayer.ts'),
      'phaser.d.ts': `declare namespace Phaser {
  namespace GameObjects { class GameObjectFactory { existing(): void } }
  class Scene { add: GameObjects.GameObjectFactory }
}`,
    },
    use: "export const run = (scene: Phaser.Scene) => {\n  scene.add.myPlayer(0, 0, 'a', 'b');\n  scene.add.missing();\n};",
    useError: { code: 'TS2339', start: { line: 3 } },
    absent: [['use.ts', 'myPlayer']],
  },
  {
    name: 'members that a module augmentation adds to an interface',
    files: {
      'prototypes.ts': fixture('zod-prototypes-test.ts'),
      'node_modules/zod/mini.d.ts':
        "export * as core from './v4/core';\nimport { $ZodType } from './v4/core';\nexport function string(): $ZodType;",
      'node_modules/zod/v4/core.d.ts':
        'export interface $ZodType { a: string }\nexport declare const $ZodType: { prototype: $ZodType };',
    },
    use: "import * as z from 'zod/mini';\nz.string()._core();\nz.string().missing;",
    useError: { code: 'TS2339', start: { line: 3 } },
    absent: [['prototypes.ts', "'_core'"]],
  },
  {
    name: 'a decorated class that a cycle of modules exports',
    files: {
      'index.ts': fixture('mario-html5-powers-index.ts'),
      'fire.ts': fixture('mario-html5-powers-fire.ts'),
    },
    use: "import { Fire, Missing } from './fire';\nFire;",
    useError: { code: 'TS2305', start: { line: 1 } },
    absent: [['index.ts', "'Fire'"]],
  },
  {
    name: 'the members that every class has as a function',
    files: {
      'achievement.ts': fixture('openfarm-achievement.plugin.ts'),
      'node_modules/phaser/index.d.ts': `declare namespace Phaser {
  namespace Plugins {
    class PluginManager { game: string }
    class BasePlugin { constructor(manager: PluginManager) }
  }
  namespace Types { namespace Plugins { interface GlobalPlugin { key: string } } }
}
export = Phaser;`,
    },
    use: "import { AchievementsPlugin } from './achievement';\nconst size: number = AchievementsPlugin.name;",
    useError: { code: 'TS2322', start: { line: 2 } },
    absent: [['achievement.ts', "'name'"]],
  },
  {
    name: 'a string for a property whose setter takes one',
    files: { 'lazyLoadPage.ts': fixture('HtmlParser-lazyLoadPage.ts') },
    use: "document.body.style = 'top: 0';\ndocument.body.style = 1;",
    useError: { code: 'TS2322', start: { line: 2 } },
    absent: [['lazyLoadPage.ts', 'CSSStyleDeclaration']],
  },
  {
    name: 'a property whose setter comes before its getter',
    files: { 'drawille.ts': fixture('drawille-drawille.ts') },
    use: `class Box {
  set size(value: number | string) {}
  get size(): number { return 1; }
}
const box = new Box();
box.size = '1';
const size: number = box.size;
const text: string = box.size;`,
    useError: { code: 'TS2322', start: { line: 8 } },
    absent: [['drawille.ts', "'function'"]],
  },
  {
    name: 'a value that passed an instanceof test with an unknown constructor',
    files: { 'utils.ts': fixture('excalidraw-common-utils.ts') },
    use: 'export const run = (value: Element | null, view: { Any: unknown }) => {\n  value instanceof HTMLElement && value.dataset;\n  value.id;\n};',
    useError: { code: 'TS18047', start: { line: 3 } },
    absent: [
      ['utils.ts', "'target' is possibly"],
      ['utils.ts', "type 'Element"],
    ],
  },
  {
    name: 'tuples with optional and rest elements',
    files: {
      'platform.ts': fixture('zeta-platform.ts'),
      'sparklines.ts': fixture('AirAutomatica-sparklines.ts'),
    },
    use: "const pair: [string, number] = ['a', 'b'];",
    useError: { code: 'TS2322', start: { line: 1 } },
    absent: [
      ['platform.ts', "to 'array'"],
      ['sparklines.ts', "to 'array'"],
    ],
  },
  {
    name: 'no argument for a parameter that can be void',
    files: {
      'utils.ts': fixture('trpc-ws-utils.ts'),
      'wsConnection.ts': fixture('trpc-wsConnection.ts'),
    },
    use: 'function run<T>(value: T) { return value; }\nrun();',
    useError: { code: 'TS2554', start: { line: 2 } },
    absent: [['wsConnection.ts', 'Expected 1 arguments']],
  },
  {
    name: 'other values where a literal was inferred',
    files: {
      'behaviorSubject.ts': fixture('trpc-behaviorSubject.ts'),
      'behaviorSubject.test.ts': fixture('trpc-behaviorSubject-test.ts'),
      'observable.ts': `import type { Observable, Observer } from './types';
export declare function observable<T, E = unknown>(run: (observer: Observer<T, E>) => void): Observable<T, E>;`,
      'types.ts': `export interface Observer<T, E> { next: (value: T) => void; error: (error: E) => void; complete: () => void }
export interface Observable<T, E> { subscribe(observer?: Partial<Observer<T, E>>): { unsubscribe(): void } }`,
    },
    use: "import { behaviorSubject } from './behaviorSubject';\nbehaviorSubject(1).next('a');",
    useError: { code: 'TS2345', start: { line: 2 } },
    absent: [['behaviorSubject.test.ts', 'TS2345']],
  },
  {
    name: 'a union narrowed by a discriminant that is not known in each member',
    files: {
      'core/errors.ts': fixture('zod-errors.ts'),
      'core/util.ts': fixture('zod-util.ts'),
      'core/checks.ts': fixture('zod-checks.ts'),
      'locales/en.ts': fixture('zod-en.ts'),
    },
    use: "type A = { kind: 'a'; a: 1 } | { kind: 'b'; b: 1 };\nexport const run = (value: A) => value.kind === 'a' && value.b;",
    useError: { code: 'TS2339', start: { line: 2 } },
    absent: [['locales/en.ts', 'TS2339']],
  },
  {
    name: 'void after a test for undefined',
    files: {
      'primes.ts': fixture('algorithmsTS-primes.ts'),
      'test/primes.ts': fixture('algorithmsTS-primes-test.ts'),
    },
    use: "import { isPrime } from './primes';\nisPrime('a');",
    useError: { code: 'TS2345', start: { line: 2 } },
    absent: [['test/primes.ts', 'TS2345']],
  },
  {
    name: 'a test that a constant or an import holds',
    files: {
      'directives/vOn.ts': fixture('vue-vOn.ts'),
      'node_modules/@vue/shared/index.d.ts': `export declare const isArray: typeof Array.isArray;
export declare function hyphenate(text: string): string;`,
      'node_modules/@vue/runtime-core/index.d.ts': `export interface ComponentInternalInstance { appContext: { config: object } }
export type LegacyConfig = { keyCodes?: Record<string, number | number[]> };
export declare enum DeprecationTypes { CONFIG_KEY_CODES, V_ON_KEYCODE_MODIFIER }
export declare const compatUtils: any;
export type Directive<A, B, C> = object;
export declare function getCurrentInstance(): ComponentInternalInstance | null;`,
    },
    use: `const isArray = Array.isArray;
export const run = (value: number | number[]) => !isArray(value) && value.length;`,
    useError: { code: 'TS2339', start: { line: 2 } },
    absent: [['directives/vOn.ts', "'some'"]],
  },
  {
    name: 'a loop variable that its condition narrows',
    files: {
      'components/TransitionGroup.ts': fixture('vue-TransitionGroup.ts'),
      'node_modules/@vue/runtime-core/index.d.ts': `export interface VNode { el: object | null; key: string | null; type: unknown }
export interface ComponentInternalInstance { parent: ComponentInternalInstance | null; vnode: VNode; subTree: VNode }`,
    },
    use: `interface Item { next: Item | null }
export const run = (item: Item | null) => {
  for (let part = item; part; part = part.next) {}
  return item.next;
};`,
    useError: { code: 'TS18047', start: { line: 4 } },
    absent: [['components/TransitionGroup.ts', "'group'"]],
  },
  {
    name: 'an instance of a constructor from another window',
    files: { 'textWysiwyg.tsx': fixture('excalidraw-textWysiwyg.tsx') },
    use: 'export const run = (target: EventTarget, view: Window) => {\n  target.classList;\n};',
    useError: { code: 'TS2339', start: { line: 2 } },
    absent: [
      ['textWysiwyg.tsx', "'classList'"],
      ['textWysiwyg.tsx', "'closest'"],
      ['textWysiwyg.tsx', "'target' is possibly"],
    ],
  },
  {
    name: 'the type of a setter where the getter has none',
    files: {
      'graphics/transform-interpolation.ts': fixture('Excalibur-transform-interpolation.ts'),
      'math/transform.ts': `export class Vector { x = 0; scale(by: number): Vector { return this; } add(other: Vector): Vector { return this; } clone(): Vector { return this; } }
class VectorView extends Vector { view = 1; }
export class Transform {
  private view = new VectorView();
  parent: Transform | null = null;
  rotation = 0;
  globalRotation = 0;
  get pos() { return this.view; }
  set pos(value: Vector) {}
  get scale() { return this.view; }
  set scale(value: Vector) {}
  get globalPos() { return this.view; }
  set globalPos(value: Vector) {}
  get globalScale() { return this.view; }
  set globalScale(value: Vector) {}
  clone(): Transform { return this; }
  setTransform(pos: Vector, rotation: number, scale: Vector) {}
}`,
    },
    use: "import { Transform } from './math/transform';\nnew Transform().pos = 1;",
    useError: { code: 'TS2322', start: { line: 2 } },
    absent: [['graphics/transform-interpolation.ts', 'TS2322']],
  },
  {
    name: 'a class with an unknown base in an instanceof test',
    files: {
      'stepper/step-header.ts': fixture('angular-step-header.ts'),
      'stepper/step-label.ts': `import { CdkStepLabel } from '@angular/cdk/stepper';
@Directive({ selector: '[matStepLabel]' })
export class MatStepLabel extends CdkStepLabel {}
declare const Directive: (options: object) => ClassDecorator;`,
      'node_modules/@angular/cdk/stepper.d.ts': `export declare const CdkStepLabel: any;
export declare class CdkStepHeader { _elementRef: any }
export type StepState = string;`,
    },
    use: `import { MatStepLabel } from './stepper/step-label';
export const run = (label: MatStepLabel | string): string => label;`,
    useError: { code: 'TS2322', start: { line: 2 } },
    absent: [['stepper/step-header.ts', 'TS2322']],
  },
  {
    name: 'interfaces of one name that parts of a namespace keep to themselves',
    files: {
      'codefixes/convertConstToLet.ts': fixture('TypeScript-convertConstToLet.ts'),
      'codefixes/convertLiteralTypeToMappedType.ts': fixture('TypeScript-convertLiteralTypeToMappedType.ts'),
    },
    use: `namespace ts.codefix {
  export interface Fix { id: string }
}
namespace ts.codefix {
  export const fix: Fix = { id: 1 };
}`,
    useError: { code: 'TS2322', start: { line: 5 } },
    absent: [
      ['codefixes/convertConstToLet.ts', 'TS2339'],
      ['codefixes/convertConstToLet.ts', 'TS2322'],
      ['codefixes/convertConstToLet.ts', 'TS2741'],
      ['codefixes/convertLiteralTypeToMappedType.ts', 'TS2339'],
      ['codefixes/convertLiteralTypeToMappedType.ts', 'TS2322'],
      ['codefixes/convertLiteralTypeToMappedType.ts', 'TS2353'],
    ],
  },
  {
    name: 'overloads that another part of a namespace adds',
    files: {
      'sourceControl.ts': fixture('vscode-sourceControl.ts'),
      'vscode.d.ts': `declare module 'vscode' {
  export class Uri { static file(path: string): Uri }
  export namespace scm { export function createSourceControl(id: string, label: string, rootUri?: Uri): any; }
}`,
      'vscode.proposed.d.ts': `declare module 'vscode' {
  export namespace scm { export function createSourceControl(id: string, label: string, rootUri?: Uri, iconPath?: any, parent?: any): any; }
}`,
    },
    use: "import { scm } from 'vscode';\nscm.createSourceControl(1, 'a');",
    useError: { code: 'TS2769', start: { line: 2 } },
    absent: [
      ['sourceControl.ts', 'TS2554'],
      ['sourceControl.ts', 'TS2769'],
    ],
  },
  {
    name: 'what a type that extends a promise resolves to',
    files: {
      'askpass.ts': fixture('vscode-askpass.ts'),
      'vscode.d.ts': `interface Thenable<T> extends PromiseLike<T> {}
declare module 'vscode' {
  export interface InputBoxOptions { password?: boolean }
  export namespace window {
    export function showInputBox(options?: InputBoxOptions): Thenable<string | undefined>;
    export function showQuickPick(items: string[], options?: object): Thenable<string | undefined>;
  }
}`,
    },
    use: `import { window } from 'vscode';
export const run = async (): Promise<string> => {
  return await window.showInputBox();
};`,
    useError: { code: 'TS2322', start: { line: 3 } },
    absent: [['askpass.ts', 'TS2322']],
  },
  {
    name: 'a literal that the expected type of a generic call allows',
    files: {
      'stores/shell-store.ts': fixture('term-llm-shell-store.ts'),
      'node_modules/@preact/signals/index.d.ts': `export interface Signal<T = any> { value: T; peek(): T }
export declare function signal<T>(value: T): Signal<T>;`,
    },
    use: "import { signal } from '@preact/signals';\nexport const count = signal(1);\ncount.value = 'a';",
    useError: { code: 'TS2322', start: { line: 3 } },
    absent: [['stores/shell-store.ts', 'TS2322']],
  },
  {
    name: 'labelled tuples with optional elements',
    files: { 'core/builtins.ts': fixture('nuxt-builtins.ts') },
    use: "const pair: [name: string, size: number] = ['a', 'b'];",
    useError: { code: 'TS2322', start: { line: 1 } },
    absent: [
      ['core/builtins.ts', "to 'array'"],
      ['core/builtins.ts', 'TS2322'],
    ],
  },
  {
    name: 'parts of a dotted namespace',
    files: {
      'devtools.ts': fixture('shopify-theme-inspector-devtools.ts'),
      'node_modules/@types/chrome/index.d.ts': `declare namespace chrome {
  export namespace devtools.inspectedWindow { export function eval(code: string, done: (result: any) => void): void }
}
declare namespace chrome {
  export namespace devtools.panels { export function create(title: string, icon: string, page: string): void }
  export namespace devtools.network { export const onNavigated: { addListener(run: () => void): void } }
}`,
    },
    use: "chrome.devtools.panels.create('a', 'b', 'c');\nchrome.devtools.panels.missing;",
    useError: { code: 'TS2339', start: { line: 2 } },
    absent: [
      ['devtools.ts', "'chrome"],
      ['devtools.ts', "'devtools'"],
      ['devtools.ts', "'panels'"],
      ['devtools.ts', "'inspectedWindow'"],
      ['devtools.ts', "'create'"],
      ['devtools.ts', "'network'"],
      ['devtools.ts', "'eval'"],
    ],
  },
  {
    name: 'members that an augmentation adds to a nested namespace',
    files: {
      'types/react.ts': fixture('altcha-react.ts'),
      'types/index.d.ts': `export interface WidgetAttributes { challenge?: string }
export interface CSSVariables { color?: string }`,
      'node_modules/react/index.d.ts': `export = React;
export as namespace React;
declare namespace React {
  interface Ref<T> { current: T }
  interface CSSProperties {}
  interface HTMLAttributes<T> {}
  namespace JSX { interface IntrinsicElements { div: object } }
}`,
    },
    use: `import type * as React from 'react';
export const run = (all: React.JSX.IntrinsicElements) => [all.div, all['altcha-widget']];
export const no = (all: React.JSX.IntrinsicElements) => all.span;
export const widget = (all: React.JSX.IntrinsicElements): number => all['altcha-widget'];`,
    useError: [
      { code: 'TS2339', start: { line: 3 } },
      { code: 'TS2322', start: { line: 4 } },
    ],
    absent: [['use.ts', "'div'"]],
  },
  {
    name: 'a discriminant of a union inside an intersection',
    files: {
      'bidi/bidiConnection.ts': fixture('playwright-bidiConnection.ts'),
      'bidi/third_party/bidiProtocol.d.ts': `type Realm = { method: 'script.realmCreated'; params: { realm: string; type: 'window'; context: string } | { realm: string; type: 'dedicated-worker'; owners: [string] } };
type Destroyed = { method: 'script.realmDestroyed'; params: { realm: string } };
type Log = { method: 'log.entryAdded' | 'script.message'; params: { source?: { realm: string; context?: string } } };
interface Extensible { [key: string]: any }
export type Event = { type: 'event' } & (Realm | Destroyed | Log) & Extensible;
export type Message = Event | ({ type: 'success' | 'error' } & Extensible);`,
      'transport.d.ts': `export type ProtocolRequest = any;
export type ProtocolResponse = any;
export type ConnectionTransport = any;`,
    },
    use: `import type { Event } from './bidi/third_party/bidiProtocol';
export const run = (event: Event) => {
  if (event.method === 'script.realmDestroyed') event.params.source;
};`,
    useError: { code: 'TS2339', start: { line: 3 } },
    absent: [
      ['bidi/bidiConnection.ts', 'TS2339'],
      ['bidi/bidiConnection.ts', 'TS2345'],
    ],
  },
  {
    name: 'an argument for an intersection with a conditional type',
    files: {
      'store/spec/edge.spec.ts': fixture('ngrx-edge-spec.ts'),
      'store/spec/fixtures/edge_todos.ts': 'export const todos = 1;\nexport const todoCount = 1;',
      'store/index.ts': `export interface Action<Type extends string = string> { type: Type }
type ActionCreator<T extends string = string, C extends Function = Function> = C & Action<T>;
type Check<T> = T extends ActionCreator ? 'no creator' : unknown;
export interface EffectRef { destroy(): void }
export declare class Store<T = object> {
  dispatch<V extends Action>(action: V & Check<V>): void;
  dispatch<V extends () => Action>(run: V & Check<V>, config?: { injector: object }): EffectRef;
  pipe(select: unknown): { subscribe(run: (value: any) => void): void };
}
export declare const StoreModule: any;
export declare function select(name: string): unknown;`,
    },
    use: `import type { Store } from './store';
export const run = (store: Store) => {
  store.dispatch({ type: 'a' });
  store.missing();
};`,
    useError: { code: 'TS2339', start: { line: 4 } },
    absent: [
      ['store/spec/edge.spec.ts', 'TS2769'],
      ['store/spec/edge.spec.ts', 'TS2345'],
    ],
  },
  {
    name: 'static members of an augmented class behind export *',
    files: {
      'pointer.ts': fixture('xr-pointer.ts'),
      'node_modules/@types/three/index.d.ts': "export * from './src/Three.js';",
      'node_modules/@types/three/src/Three.d.ts': `export class Object3D { id: number }
export class PerspectiveCamera extends Object3D {}
export class OrthographicCamera extends Object3D {}`,
    },
    use: "import { Object3D } from 'three';\nconst id: string = new Object3D().id;",
    useError: { code: 'TS2322', start: { line: 2 } },
    absent: [['pointer.ts', "'prototype'"]],
  },
  {
    name: 'a member that one part of an intersection requires',
    files: {
      'graphics/rectangle.ts': fixture('Excalibur-rectangle.ts'),
      'graphics/raster.ts': `export interface RasterOptions { width?: number; height?: number; color?: string }
export abstract class Raster {
  constructor(options?: RasterOptions) {}
  width = 0;
  height = 0;
  color?: string;
  strokeColor?: string;
  rasterize() {}
  cloneGraphicOptions(): object { return {}; }
  cloneRasterOptions(): RasterOptions { return {}; }
}`,
    },
    use: `export const run = (size: { width?: number } & { height?: number }) => {
  const width: number = size.width;
};`,
    useError: { code: 'TS2322', start: { line: 2 } },
    absent: [['graphics/rectangle.ts', 'TS2322']],
  },
  {
    name: 'items of the arrays in an intersection',
    files: { 'isomorphic/testTree.ts': fixture('playwright-testTree.ts') },
    use: `import type { TreeItem } from './isomorphic/testTree';
export const run = (item: TreeItem) => {
  if (item.kind === 'case') item.missing;
};`,
    useError: { code: 'TS2339', start: { line: 3 } },
    absent: [
      ['isomorphic/testTree.ts', "'project'"],
      ['isomorphic/testTree.ts', "'test'"],
    ],
  },
  {
    name: '?? after a string',
    files: {
      'bidi/bidiPage.ts': fixture('playwright-bidiPage.ts'),
      'bidi/bidiBrowser.d.ts':
        'export declare class BidiBrowserContext { _browser: { downloadCreated(page: object, uuid: string, url: string, name?: string, file?: string): void; downloadFinished(uuid: string, error?: string): void } }',
      'bidi/third_party/bidiProtocol.d.ts': `export namespace BrowsingContext {
  type Info = { context: string; navigation: string | null; url: string };
  export type DownloadWillBeginParams = { download: string; suggestedFilename: string } & Info;
  export type DownloadEndParams = ({ status: 'canceled'; download: string } & Info) | ({ status: 'complete'; download: string } & Info);
}`,
    },
    use: 'export const run = (a: string | null, b: string | null): string => {\n  return a ?? b;\n};',
    useError: { code: 'TS2322', start: { line: 2 } },
    absent: [['bidi/bidiPage.ts', 'string | ']],
  },
  {
    name: 'a default type argument',
    files: {
      'effects/entity-effects.ts': fixture('ngrx-entity-effects.ts'),
      'actions/entity-action.ts': `interface Payload<P = any> { entityName: string; entityOp: number; httpOptions?: object; data?: P }
export interface EntityAction<P = any> { type: string; payload: Payload<P> }`,
      'dataservices/entity-data.service.ts': `interface Service<T> {
  getAll(options?: object): any;
  getById(id: any, options?: object): any;
  getWithQuery(params: object | string, options?: object): any;
  add(entity: T, options?: object): any;
  delete(id: number | string, options?: object): any;
  update(update: object, options?: object): any;
}
export declare class EntityDataService { getService(name: string): Service<any> }`,
    },
    use: `import type { EntityAction } from './actions/entity-action';
export const run = (action: EntityAction<string>): number => action.payload.entityName;`,
    useError: { code: 'TS2322', start: { line: 2 } },
    absent: [['effects/entity-effects.ts', 'TS2345']],
  },
  {
    name: 'an overload whose constraint the argument meets',
    files: {
      'store/spec/store.spec.ts': fixture('ngrx-store-spec.ts'),
      'store/index.ts': `export interface Action<Type extends string = string> { type: Type }
export interface EffectRef { destroy(): void }
export declare class Store<T = object> {
  dispatch<V extends Action>(action: V): void;
  dispatch<V extends () => Action>(run: V, config?: { injector: object }): EffectRef;
}`,
    },
    use: `import type { Store } from './store';
export const run = (store: Store) => {
  store.dispatch({ type: 'a' }).destroy();
};`,
    useError: { code: 'TS2339', start: { line: 3 } },
    absent: [['store/spec/store.spec.ts', "'destroy'"]],
  },
  {
    name: 'members that an augmentation adds to a class that the module exports by name',
    files: {
      'polyfill.ts': fixture('awesome-nest-boilerplate-polyfill.ts'),
      'node_modules/typeorm/index.d.ts': "export { SelectQueryBuilder } from './query-builder/SelectQueryBuilder';",
      'node_modules/typeorm/query-builder/SelectQueryBuilder.d.ts':
        'export declare class SelectQueryBuilder<Entity> { getCount(): Promise<number> }',
    },
    use: "import { SelectQueryBuilder } from 'typeorm';\nexport const run = (query: SelectQueryBuilder<string>) => {\n  query.searchByString('a', []);\n  query.missing;\n};",
    useError: { code: 'TS2339', start: { line: 4 } },
    absent: [
      ['polyfill.ts', 'TS2339'],
      ['use.ts', 'searchByString'],
    ],
  },
  {
    name: 'a guarded value for the union that the guard names',
    files: {
      'helpers.ts': fixture('signia-helpers.ts'),
      'types.ts': `interface Children { isEmpty: boolean; add(child: Child): boolean; remove(child: Child): boolean }
export interface Signal<T> { value: T; lastChangedEpoch: number; children: Children; __unsafe__getWithoutCapture(): T }
interface Parents { parents: Signal<any>[]; parentEpochs: number[] }
export type Child = (Parents & { schedule(): void }) | (Parents & { compute(): void });`,
    },
    use: "import { attach } from './helpers';\nimport type { Child, Signal } from './types';\nexport const run = (signal: Signal<1>, child: Child) => {\n  attach(signal, child);\n  attach(signal, signal);\n};",
    useError: { code: 'TS2345', start: { line: 5 } },
    absent: [['helpers.ts', 'TS2345']],
  },
  {
    name: 'signals in objects, overloads that are ambient, and interfaces that inherit a call signature',
    files: {
      'new-job.component.ts': fixture('skia-buildbot-new-job.component.ts'),
      'node_modules/@angular/core/index.d.ts': `declare const SIGNAL: unique symbol;
export declare type Signal<T> = (() => T) & { [SIGNAL]: unknown };
export declare interface WritableSignal<T> extends Signal<T> { set(value: T): void }
export declare function signal<T>(initialValue: T): WritableSignal<T>;
export declare class HostAttributeToken { constructor(name: string) }
export declare function inject<T>(token: abstract new (...args: any[]) => T): T;
export declare function inject(token: HostAttributeToken, options: { optional: true }): string | null;`,
    },
    use: "import { signal, type Signal } from '@angular/core';\nconst state = { isOpen: signal(false) };\nstate.isOpen.set(true);\nexport const names: Signal<string[]> = signal(['a']);\nstate.isOpen.set('yes');",
    useError: { code: 'TS2345', start: { line: 5 } },
    absent: [
      ['new-job.component.ts', 'TS2345'],
      ['new-job.component.ts', 'TS2339'],
      ['new-job.component.ts', 'TS2554'],
    ],
  },
  {
    name: 'a type and a namespace of one name that a namespace exports again',
    files: {
      'threads/threads.ts': fixture('openai-node-threads.ts'),
      'threads/runs/runs.ts': `export interface Run { id: string; thread_id: string }
export namespace Run { export interface LastError { code: string } }
export declare class Runs { constructor(client: any); poll(id: string, params: object, options?: object): Promise<Run> }`,
    },
    use: "import type { Threads } from './threads/threads';\nimport type { Run } from './threads/runs/runs';\nexport const run = (value: Threads.Run, error: Run.LastError) => [value.id, error.code];\nexport const bad = (value: Threads.Run) => value.code;",
    useError: { code: 'TS2339', start: { line: 4 } },
    absent: [['threads/threads.ts', "The awaited return type 'Run'"]],
  },
  {
    name: 'the own members of a class whose interface extends another',
    files: {
      'culling/Culler.ts': fixture('pixijs-Culler.ts'),
      'scene/container/Container.ts': `export interface Container extends PixiMixins.Container {}
export class Container {
  children: Container[] = [];
}`,
      'scene/SceneMixins.d.ts': `declare global {
  namespace PixiMixins {
    interface Container extends Target { cullable: boolean }
  }
}
interface Target { readonly children?: ReadonlyArray<Target>; label?: string }
export {};`,
    },
    use: "import type { Container } from './scene/container/Container';\nexport const run = (value: Container) => value.children.length;\nexport const bad = (value: Container) => value.label.length;",
    useError: { code: 'TS18048', start: { line: 3 } },
    absent: [['culling/Culler.ts', 'TS18048']],
  },
  {
    name: 'alternatives in an intersection, boolean options and keys from template literals',
    files: {
      'module-runner/runner.ts': fixture('vite-runner.ts'),
      'module-runner/evaluatedModules.ts': `export interface EvaluatedModuleNode { id: string; url: string; meta?: object }
export declare class EvaluatedModules {
  ensureModule(id: string, url: string): EvaluatedModuleNode;
  invalidateModule(module: EvaluatedModuleNode): void;
}`,
      'module-runner/constants.ts': `export const ssrModuleExportsKey = \`__vite_ssr_exports__\`;
export const ssrImportKey = \`__vite_ssr_import__\`;
export const ssrDynamicImportKey = \`__vite_ssr_dynamic_import__\`;
export const ssrExportAllKey = \`__vite_ssr_exportAll__\`;
export const ssrExportNameKey = \`__vite_ssr_exportName__\`;
export const ssrImportMetaKey = \`__vite_ssr_import_meta__\`;
export const ssrRolldownRuntimeKey = \`__rolldown_runtime__\`;`,
      'module-runner/types.ts': `import { ssrDynamicImportKey, ssrExportAllKey, ssrExportNameKey, ssrImportKey, ssrImportMetaKey, ssrModuleExportsKey, ssrRolldownRuntimeKey } from './constants';
export interface ModuleRunnerContext {
  [ssrModuleExportsKey]: Record<string, any>;
  [ssrImportKey]: (id: string) => Promise<any>;
  [ssrDynamicImportKey]: (id: string) => Promise<any>;
  [ssrExportAllKey]: (obj: any) => void;
  [ssrExportNameKey]: (name: string, getter: () => unknown) => void;
  [ssrImportMetaKey]: object;
  [ssrRolldownRuntimeKey]?: object;
}
export type ResolvedResult = ({ externalize: string; type: 'module' } | { code: string; invalidate: boolean }) & { url: string; id: string };
export interface ModuleRunnerOptions { hmr?: boolean | { logger?: false | object; partialAccept?: boolean }; rolldownRuntime?: boolean }`,
    },
    use: `type Value = { url: string } & ({ text: string } | { size: number });
export const run = (value: Value) => ('text' in value ? value.text.trim() : value.size.toFixed());
export const bad = (value: Value) => ('text' in value ? value.size : 0);`,
    useError: { code: 'TS2339', start: { line: 3 } },
    absent: [
      ['module-runner/runner.ts', 'TS2322'],
      ['module-runner/runner.ts', 'TS2345'],
      ['module-runner/runner.ts', "'externalize'"],
      ['module-runner/runner.ts', "'logger'"],
    ],
  },
  {
    name: 'a test for a member that a symbol names',
    files: {
      'common/QueryHandler.ts': fixture('puppeteer-QueryHandler.ts'),
      'api/ElementHandleSymbol.ts': "export const _isElementHandle = Symbol('_isElementHandle');",
      'api/ElementHandle.ts': `import { _isElementHandle } from './ElementHandleSymbol.js';
import type { Frame } from './Frame.js';
export declare abstract class ElementHandle<T> { readonly [_isElementHandle]: true; get frame(): Frame; move(): ElementHandle<T> }`,
      'api/Frame.ts': 'export declare abstract class Frame { isolatedRealm(): any; }',
    },
    use: `const key = Symbol('key');
class A { readonly [key] = 1; a = 1 }
class B { b = 1 }
export const run = (value: A | B) => (key in value ? 1 : value.b);
export const bad = (value: A | B) => value.b;`,
    useError: { code: 'TS2339', start: { line: 5 } },
    absent: [
      ['common/QueryHandler.ts', 'TS2322'],
      ['common/QueryHandler.ts', "'frame'"],
    ],
  },
  {
    name: 'a comparison with void 0 and an object that two assignments take',
    files: {
      'inmemory/policies.ts': fixture('apollo-client-policies.ts'),
      'core/types/common.ts': `export interface FieldSpecifier { typename?: string; fieldName: string; field?: object; args?: Record<string, any>; variables?: Record<string, any> }`,
    },
    use: "export const run = (value?: string) => (value !== void 0 ? value.trim() : '');\nexport const bad = (value?: string | null) => (value !== void 0 ? value.trim() : '');",
    useError: { code: 'TS18047', start: { line: 2 } },
    absent: [
      ['inmemory/policies.ts', "to 'Record | null'"],
      ['inmemory/policies.ts', 'TS2339'],
    ],
  },
  {
    name: 'members of an object whose key is computed',
    files: {
      'styled-system/utility.ts': fixture('chakra-ui-utility.ts'),
      'styled-system/types.ts': `type ThemeFn = (token: (path: string) => any) => Dict | undefined;
type Dict<T = any> = Record<string, T>;
export interface UtilityPropertyConfig { values?: string[] | { type: string } | ThemeFn }
export type UtilityConfig = { [property: string]: UtilityPropertyConfig };
export interface TokenDictionary { getCategoryValues(category: string): Dict | undefined }`,
      'utils/index.ts': `export type Dict<T = any> = Record<string, T>;
export declare const isString: (value: any) => value is string;
export declare const isFunction: (value: any) => value is Function;`,
    },
    use: "export const run = (key: string) => ({ [key]: 1 }).size;\nexport const bad = () => ({ ['key']: 1 }).size;",
    useError: { code: 'TS2339', start: { line: 2 } },
    absent: [['styled-system/utility.ts', "'type'"]],
  },
  {
    name: 'Array.isArray beside a namespace that declares only types under the name',
    files: {
      'ast/spec.ts': fixture('bugc-spec.ts'),
      'format.d.ts': `declare module '@ethdebug/format' { export namespace Materials { interface SourceRange { range?: { offset: number; length: number } } } }`,
    },
    use: `namespace N { export interface List { size: number } export namespace Type { export type List = string[] } const a = 1; export const read = (value: unknown) => Array.isArray(value) && a; export interface Array { own: 1 } }
export const bad = N.read(1) && N.missing;`,
    useError: { code: 'TS2339', start: { line: 2 } },
    absent: [['ast/spec.ts', "'isArray'"]],
  },
  {
    name: 'an object asserted as one part of an intersection, and tests of an enum member',
    files: { 'redis.ts': fixture('socketio-redis.ts'), 'engine.ts': fixture('socketio-engine.ts') },
    use: `enum Kind { Text, List }
type Item = { id: string } & ({ kind: Kind.Text; text: string } | { kind: Kind.List; items: string[] });
export const run = (item: Item) => (item.kind === Kind.Text ? item.text : item.id);
export const bad = (item: Item) => item.text;`,
    useError: { code: 'TS2339', start: { line: 4 } },
    absent: [
      ['redis.ts', "'_source'"],
      ['redis.ts', "'_primaryId'"],
      ['engine.ts', "'sid'"],
      ['engine.ts', "'requestId'"],
    ],
  },
  {
    name: 'a member that two parts of an intersection declare, and guards given as function types',
    files: {
      'http-api/HttpApiClient.ts': fixture('effect-HttpApiClient.ts'),
      'http-api/HttpApiSchema.ts': `import type * as Schema from '../Schema.ts';
export interface StreamSse extends Schema.Top { readonly _tag: 'StreamSse'; readonly contentTypes: string[] }
export interface StreamUint8Array extends Schema.Top { readonly _tag: 'StreamUint8Array'; readonly contentTypes: string[] }
export interface StreamNdjson<S extends Schema.Top> extends Schema.Top { readonly _tag: 'StreamNdjson'; readonly schema: S; readonly contentTypes: string[] }
export type StreamSchema = StreamSse | StreamUint8Array | StreamNdjson<Schema.Top>;
export interface WithHeaders<S extends Schema.Top, H extends Schema.Top> extends Schema.Top { readonly schema: S; readonly headers: H }
export declare const isWithHeaders: (u: unknown) => u is WithHeaders<Schema.Top, Schema.Top>;
export declare const isStreamSchema: (u: unknown) => u is StreamSchema;
export declare const isStreamUint8Array: (u: unknown) => u is StreamUint8Array;
export declare const isStreamNdjson: (u: unknown) => u is StreamNdjson<Schema.Top>;`,
      'Schema.ts': 'export interface Top { readonly ast: object }',
    },
    use: `interface A { a: number } interface B extends A { b: string } declare const length: (value: B) => number;
declare const isB: (value: A | string) => value is B;
export const run = (value: { part: A } & { part: B }, other: A | string) => length(value.part) + (isB(other) ? other.b.length : 0);
export const bad = (value: { part: A } & { part: B }) => value.part.c;`,
    useError: { code: 'TS2339', start: { line: 4 } },
    absent: [['http-api/HttpApiClient.ts', 'TS2345']],
  },
  {
    name: 'members of the alternatives that an enum member selects',
    files: {
      'parser/ast.ts': fixture('lithent-ast.ts'),
      'parser/tokens.ts': 'export interface Position { offset: number; line: number; column: number }',
    },
    use: `enum Kind { Text = 'text', List = 'list' }
type Item = { kind: Kind.Text; text: string } | { kind: Kind.List; items: string[] };
export const run = (item: Item) => (item.kind === Kind.Text ? item.text : item.items);
export const bad = (item: Item) => item.items;`,
    useError: { code: 'TS2339', start: { line: 4 } },
    absent: [['parser/ast.ts', 'TS2339']],
  },
  {
    name: 'a variable that a comparison of an optional call shows to be defined',
    files: { 'datepicker/calendar-body.ts': fixture('angular-components-calendar-body.ts') },
    use: `export const run = (value?: string) => (value?.trim() != null ? value.length : 0);
export const bad = (value?: string) => (value?.trim() == null ? value.length : 0);`,
    useError: { code: 'TS18048', start: { line: 2 } },
    absent: [['datepicker/calendar-body.ts', 'TS2322']],
  },
  {
    name: 'an element that takes an object whose type is known in part',
    files: {
      'app/composables/asyncData.ts': fixture('nuxt-asyncData.ts'),
      'app/nuxt.ts': `export interface NuxtApp { _asyncData: Record<string, { data: { value: unknown }; _init: boolean; _deps: number; execute(options?: object): Promise<void>; _execute(options?: object): Promise<void>; _abortController?: AbortController; _initialCachedData?: unknown } | undefined>; _asyncDataPromises: Record<string, Promise<unknown> | undefined> }
export declare const useNuxtApp: () => NuxtApp;`,
    },
    use: `export const run = (values: Record<string, { size: number } | undefined>, key: string) => { values[key] = { size: 1 }; return values[key].size; };
export const bad = (values: Record<string, { size: number } | undefined>, key: string) => values[key].size;`,
    useError: { code: 'TS18048', start: { line: 2 } },
    absent: [['app/composables/asyncData.ts', "'nuxtApp._asyncData[newKey]' is possibly"]],
  },
  {
    name: 'a string that a loop extends',
    files: { 'route-rules.ts': fixture('nuxt-route-rules.ts') },
    use: `export const run = (value?: string) => { while (!value) { value = Math.random() > 0.5 ? 'a' : undefined; } return value.length; };
export const bad = (value?: string) => { while (!value) { if (Math.random() > 0.5) break; } return value.length; };`,
    useError: { code: 'TS18048', start: { line: 2 } },
    absent: [['route-rules.ts', "to a parameter of type 'string'"]],
  },
  {
    name: 'a member that only the alternatives of a given type have',
    files: { 'excalidraw/clipboard.ts': fixture('excalidraw-clipboard.ts') },
    use: `type Item = { type: 'file'; file: File } | { type: 'text'; value: string };
export const run = (item: Item & { type: 'text' }) => item.value;
export const bad = (item: Item & { other: 1 }) => item.value;`,
    useError: { code: 'TS2339', start: { line: 3 } },
    absent: [['excalidraw/clipboard.ts', "'value'"]],
  },
  {
    name: 'writes to an object that a call returns as it is',
    files: {
      'toast.svelte.ts': fixture('takeoverbench-toast.svelte.ts'),
      'svelte.d.ts': 'declare function $state<T>(initial: T): T;\ndeclare function $state<T>(): T | undefined;',
    },
    use: `const state = $state({ kind: 'a', on: false });
export const run = () => { state.kind = 'b'; state.on = true; };
export const exact: { kind: 'a' } = $state({ kind: 'a' });
export const bad = () => { state.on = 1; };`,
    useError: { code: 'TS2322', start: { line: 4 } },
    absent: [['toast.svelte.ts', 'TS2322']],
  },
  {
    name: 'an interface that an ambient module exports together with a constant',
    files: {
      'src/rocksDb.ts': fixture('skandha-rocksDb.ts'),
      'rocksdb.d.ts': `declare module '@farcaster/rocksdb' {
  export interface RocksDB {
    get(key: string, done: (error: Error | undefined, value: unknown) => void): void;
    getMany(keys: string[], done: (error: Error | undefined, values: unknown[]) => void): void;
    put(key: string, value: unknown, done: (error: Error | undefined) => void): void;
    del(key: string, done: (error: Error | undefined) => void): void;
    open(done: (error: Error | undefined) => void): void;
    close(done: (error: Error | undefined) => void): void;
  }
  export namespace RocksDB { interface Constructor { new (path: string): RocksDB; (path: string): RocksDB } }
  export const RocksDB: RocksDB.Constructor;
  export default RocksDB;
}`,
    },
    use: `import rocks from '@farcaster/rocksdb';
export const run = (db: rocks) => db.close(() => {});
export const bad = (db: rocks) => db.missing;`,
    useError: { code: 'TS2339', start: { line: 3 } },
    absent: [['src/rocksDb.ts', "on type 'Constructor'"]],
  },
  {
    name: 'an option of an unresolved type that an intersection makes required',
    files: {
      'core/QueryManager.ts': fixture('apollo-client-QueryManager.ts'),
      'core/ApolloClient.d.ts': `import type { MutationFetchPolicy } from './watchQueryOptions.js';
export declare namespace ApolloClient { interface MutateOptions<TData, TVariables, TCache> { fetchPolicy?: MutationFetchPolicy } }
export declare class ApolloClient { version: string }`,
      'core/watchQueryOptions.d.ts': `export type FetchPolicy = 'cache-first' | 'network-only' | 'cache-only' | 'no-cache' | 'standby';
export type WatchQueryFetchPolicy = FetchPolicy | 'cache-and-network';
export type MutationFetchPolicy = Extract<FetchPolicy, 'network-only' | 'no-cache'>;`,
    },
    use: `import type { MutationFetchPolicy } from './core/watchQueryOptions.js';
type Options = { policy?: MutationFetchPolicy; name?: string };
export const run = ({ policy }: Options & { policy: MutationFetchPolicy }): 'network-only' | 'no-cache' => policy;
export const bad = ({ name }: Options & { policy: MutationFetchPolicy }): string => name;`,
    useError: { code: 'TS2322', start: { line: 4 } },
    absent: [['core/QueryManager.ts', "Argument of type 'any | undefined'"]],
  },
  {
    name: 'variables that a call of an unknown type fills',
    files: {
      'core/QueryManager.ts': fixture('apollo-client-QueryManager.ts'),
      'local-state/LocalState.ts': fixture('apollo-client-LocalState.ts'),
    },
    use: `declare const load: any;
declare function store(value: object): void;
export const run = () => { let value: unknown; value = load(); if (value == null) return; store(value); };
export const bad = (value: unknown) => store(value);`,
    useError: { code: 'TS2345', start: { line: 4 } },
    absent: [
      ['core/QueryManager.ts', "'entry.observable'"],
      ['local-state/LocalState.ts', "Argument of type 'unknown"],
    ],
  },
  {
    name: 'alternatives whose discriminant is optional',
    files: { 'FillGradient.ts': fixture('pixijs-FillGradient.ts') },
    use: `type Line = { kind?: 'line'; length: number };
type Circle = { kind?: 'circle'; radius: number };
export const run = (shape: Line | Circle) => (shape.kind === 'circle' ? shape.radius : 0);
export const bad = (shape: Line | Circle) => (shape.kind === 'circle' ? 0 : shape.length);`,
    useError: { code: 'TS2339', start: { line: 4 } },
    absent: [['FillGradient.ts', "Property 'outerCenter' does not exist"]],
  },
  {
    name: 'a function that is created after the last assignment to a variable',
    files: { 'store.ts': fixture('xstate-store.ts') },
    use: `export const run = (all: Map<string, Set<number>>) => {
  let set = all.get('a');
  if (!set) { set = new Set(); all.set('a', set); }
  return () => set.size;
};
export const bad = (set?: Set<number>) => { set = new Set(); const size = () => set.size; set = undefined; return size; };`,
    useError: { code: 'TS18048', start: { line: 6 } },
    absent: [['store.ts', "'eventListeners' is possibly"]],
  },
  {
    name: 'a member that a part of an intersection requires and narrows',
    files: { 'generate-contentmapper.ts': fixture('typescript-generate-contentmapper.ts') },
    use: `interface Options { names?: string | string[]; size?: number }
export const run = (options: Options & { names: string[] }) => options.names.map((name) => name.length);
export const bad = (options: Options & { names: string[] }) => options.size.toFixed();`,
    useError: { code: 'TS18048', start: { line: 3 } },
    absent: [['generate-contentmapper.ts', "Property 'map' does not exist"]],
  },
  {
    name: 'discriminants compared with members of constant objects',
    files: { 'instrument.ts': fixture('redux-devtools-instrument.ts') },
    use: `const Kind = { Line: 'line', Circle: 'circle' } as const;
type Shape = { kind: typeof Kind.Line; length: number } | { kind: typeof Kind.Circle; radius: number };
export const run = (shape: Shape) => { switch (shape.kind) { case Kind.Line: return shape.length; default: return shape.radius; } };
export const bad = (shape: Shape) => (shape.kind === Kind.Line ? shape.radius : 0);`,
    useError: { code: 'TS2339', start: { line: 4 } },
    absent: [['instrument.ts', "on type 'PerformAction"]],
  },
  {
    name: 'branches that end in a call of a function that never returns',
    files: {
      'stateUtils.ts': fixture('xstate-stateUtils.ts'),
      'utils.ts': 'export function fail(message: string): never { throw new Error(message); }',
      'types.ts':
        'export interface AnyStateNode extends StateNode {}\nimport type { StateNode } from "./StateNode.ts";',
      'StateNode.ts': `export declare class StateNode<TContext = any, TEvent = any> {
  parent?: StateNode<TContext, TEvent>;
  key: string;
}`,
    },
    use: `import { fail } from './utils.ts';
export const run = (name?: string) => { if (!name) { fail('missing'); } return name.length; };
const warn = (message: string) => message;
export const bad = (name?: string) => { if (!name) { warn('missing'); } return name.length; };`,
    useError: { code: 'TS18048', start: { line: 4 } },
    absent: [['stateUtils.ts', "Argument of type 'StateNode | undefined"]],
  },
  {
    name: 'a type named like the constant declared before it',
    files: {
      'template-transform.ts': fixture('lit-template-transform.ts'),
      'ast-fragments.ts': fixture('lit-ast-fragments.ts'),
    },
    use: `const Kind = { A: 1, B: 2 } as const;
type Kind = 1 | 2;
export const run = (kind: Kind): number => kind;
export const bad = (kind: Kind): string => kind;`,
    useError: { code: 'TS2322', start: { line: 4 } },
    absent: [['template-transform.ts', "to a parameter of type 'never'"]],
  },
  {
    name: 'the literals that are left after typeof',
    files: {
      'messageReader.ts': fixture('vscode-jsonrpc-messageReader.ts'),
      'ral.ts': fixture('vscode-jsonrpc-ral.ts'),
    },
    use: `type Name = 'a' | 'b';
enum Kind { A = 'x' }
export const run = (value: Name | { size: 1 }): Name => (typeof value === 'string' ? value : 'a');
export const bad = (value: Name | Kind | { size: 1 }): number => (typeof value === 'string' ? value : 1);
export const all = (value: unknown): string => (typeof value === 'string' ? value : '');`,
    useError: { code: 'TS2322', start: { line: 4 } },
    absent: [['messageReader.ts', "Cannot assign 'string"]],
  },
  {
    name: 'a class merged with an interface that is exported by its name',
    files: {
      'animation/basicTransition.ts': fixture('echarts-basicTransition.ts'),
      'model/Model.ts': fixture('echarts-Model.ts'),
      'model/mixin/lineStyle.ts': 'export class LineStyleMixin { a: number }',
      'model/mixin/itemStyle.ts': 'export class ItemStyleMixin { b: number }',
      'model/mixin/areaStyle.ts': 'export class AreaStyleMixin { c: number }',
      'model/mixin/textStyle.ts': 'export default class TextStyleMixin { d: number }',
      'data.ts': `class Data { get(): number { return 1; } }
interface Data { other: string }
export { Data };`,
    },
    use: `import { Data } from './data.ts';
export const run = (data: Data): number => data.get() + data.other.length;
export const bad = (data: Data) => data.missing;`,
    useError: { code: 'TS2339', start: { line: 3 } },
    absent: [['animation/basicTransition.ts', "on type 'Model'"]],
  },
  {
    name: 'a type predicate that excludes a part of a union in an intersection',
    files: {
      'coord/axisNiceTicks.ts': fixture('echarts-axisNiceTicks.ts'),
      'scale/Scale.ts': 'export default class Scale { type: string; }',
      'scale/Interval.ts': `import Scale from './Scale';
export default class IntervalScale extends Scale { interval: number; }`,
      'scale/Log.ts': `import IntervalScale from './Interval';
import Scale from './Scale';
export default class LogScale extends Scale { intervalStub: IntervalScale; }`,
      'scale/helper.ts': `import LogScale from './Log';
import Scale from './Scale';
export function isLogScale(scale: Scale): scale is LogScale { return scale.type === 'log'; }`,
    },
    use: `class Scale { type = ''; }
class Line extends Scale { size = 1; }
class Log extends Scale { base = 1; }
declare const isLog: (scale: Scale) => scale is Log;
export const run = (scale: (Line | Log) & Scale): Line => (isLog(scale) ? new Line() : scale);
export const bad = (scale: (Line | Log) & Scale): Log => (isLog(scale) ? new Log() : scale);`,
    useError: { code: 'TS2322', start: { line: 6 } },
    absent: [['coord/axisNiceTicks.ts', "to a parameter of type 'IntervalScale'"]],
  },
  {
    name: 'a value that every run of a loop tests again',
    files: {
      'InputHandler.ts': fixture('xterm-InputHandler.ts'),
      'buffer/Types.ts': `export interface IBuffer { x: number; y: number; ybase: number; lines: { get(index: number): IBufferLine | undefined } }
export interface IBufferLine { getWidth(index: number): number }`,
    },
    use: `interface Row { size: number }
declare function get(): Row | undefined;
export const run = (count: number) => {
  let row = get();
  if (!row) return 0;
  for (let i = 0; i < count; i++) { row = get(); if (!row) return 0; if (i > 4) break; }
  return row.size;
};
export const bad = () => { const row = get(); return row.size; };`,
    useError: { code: 'TS18048', start: { line: 9 } },
    absent: [['InputHandler.ts', "'bufferRow' is possibly"]],
  },
  {
    name: 'a value assigned many statements before',
    files: { 'DomRendererRowFactory.ts': fixture('xterm-DomRendererRowFactory.ts') },
    use: `declare function get(): string | undefined;
export const run = (value = get()) => { if (!value) { value = ''; } else { value = 'a'; } ${'get(); '.repeat(20)} return value.length; };
export const bad = (value = get()) => { if (!value) { get(); } else { value = 'a'; } ${'get(); '.repeat(20)} return value.length; };`,
    useError: { code: 'TS18048', start: { line: 3 } },
    absent: [['DomRendererRowFactory.ts', "'HTMLSpanElement | undefined'"]],
  },
  {
    name: 'members of a library namespace that a project adds types to',
    files: {
      'index.ts': fixture('formatjs-pluralrules-index.ts'),
      'should-polyfill.ts': fixture('formatjs-pluralrules-should-polyfill.ts'),
    },
    use: `declare global { namespace Own { interface Item { size: number } } }
export const run = (item: Own.Item) => Intl.PluralRules.supportedLocalesOf(['en']).length + item.size;
export const bad = (item: Own.Item) => item.length;`,
    useError: { code: 'TS2339', start: { line: 3 } },
    absent: [['should-polyfill.ts', "Property 'supportedLocalesOf'"]],
  },
  {
    name: 'null beside a value of type any',
    files: {
      'PostgrestBuilder.ts': fixture('supabase-js-PostgrestBuilder.ts'),
      'PostgrestError.ts': fixture('supabase-js-PostgrestError.ts'),
      'cli/commands/telemetry/disable.ts': fixture('strapi-disable.ts'),
      'utils/telemetry.ts': 'export const sendEvent = async (event: string, uuid: string, installId?: string) => {};',
    },
    use: `declare const data: any;
declare function take(value: string): void;
export const run = (is: boolean) => { take(is ? data.name : null); take(is ? data.get() : null); };
export const bad = (is: boolean) => { take(is ? 'a' : null); };`,
    useError: { code: 'TS2345', start: { line: 4 } },
    absent: [
      ['PostgrestBuilder.ts', "Argument of type 'any"],
      ['cli/commands/telemetry/disable.ts', "Argument of type 'any"],
    ],
  },
  {
    name: 'discriminants compared with ==',
    files: {
      'Interpolation.ts': fixture('react-spring-Interpolation.ts'),
      'FrameValue.ts': fixture('react-spring-FrameValue.ts'),
    },
    use: `type Event = { type: 'change'; idle: boolean } | { type: 'idle' };
export const run = (event: Event) => (event.type == 'change' ? event.idle : event.type == 'idle');
export const bad = (event: Event) => (event.type != 'change' ? event.idle : true);`,
    useError: { code: 'TS2339', start: { line: 3 } },
    absent: [['Interpolation.ts', "Property 'idle' does not exist"]],
  },
  {
    name: 'an assigned value that can be several alternatives',
    files: {
      'ColorGradientFilter.ts': fixture('pixi-filters-ColorGradientFilter.ts'),
      'CssGradientParser.ts': `import type { ColorGradientFilterOptions } from './ColorGradientFilter';
export declare function parseCssGradient(css: string): ColorGradientFilterOptions;`,
    },
    use: `interface Options { stops: number[]; alpha?: number }
interface Css { css: string; alpha?: number }
declare const parse: (css: string) => Options;
export const run = (options: Options | Css) => {
  if ('css' in options) { options = { ...parse(options.css), alpha: options.alpha }; } else { options = { ...options }; }
  return options.stops;
};
export const bad = (options: Options | Css) => { options = { css: '' }; return options.stops; };`,
    useError: { code: 'TS2339', start: { line: 8 } },
    absent: [['ColorGradientFilter.ts', "on type 'ColorGradientFilterOptions"]],
  },
  {
    name: 'the alternative that an assigned value is declared as, and interfaces that extend an alternative',
    files: {
      'constructors.ts': fixture('pyright-constructors.ts'),
      'types.ts': fixture('pyright-types.ts'),
      'typeUtils.ts': `import { ClassType, TupleTypeArg, Type, UnknownType } from './types';
export declare function isTupleClass(type: ClassType): boolean;
export declare function specializeTupleClass(type: ClassType, args: TupleTypeArg[]): ClassType;
export interface InferenceContext { expectedType: Type }
export declare function makeInferenceContext(type: undefined): undefined;
export declare function makeInferenceContext(type: Type): InferenceContext;
export declare function makeInferenceContext(type?: Type): InferenceContext | undefined;`,
      'typeEvaluator/collectionInference.ts': fixture('pyright-collectionInference.ts'),
    },
    use: `enum Kind { None, Item }
interface None { kind: Kind.None }
interface Item { kind: Kind.Item; size: number }
interface Named extends Item { name?: string }
declare const isNamed: (value: None | Item) => value is Named;
declare const make: () => Item;
export const run = (value: None | Item) => { if (isNamed(value)) return value.name; value = make(); return value.size; };
export const bad = (value: None | Item) => (isNamed(value) ? value.title : '');`,
    useError: { code: 'TS2339', start: { line: 8 } },
    absent: [
      ['constructors.ts', "Argument of type 'UnboundType | ClassType"],
      ['types.ts', "Property 'paramSpecAccess'"],
      [
        'typeEvaluator/collectionInference.ts',
        "Argument of type 'undefined' cannot be passed to a parameter of type 'Inf",
      ],
    ],
  },
  {
    name: 'properties that only some object literals of an array have',
    files: { 'CreateLocale.tsx': fixture('strapi-CreateLocale.tsx') },
    use: `const items = [{ name: 'a' }, { name: 'b', hint: 'c' }].map((item) => ({ ...item, hint: item.hint ?? '' }));
export const run = items.length;
export const bad = [{ name: 'a' }, { name: 'b', hint: 'c' }].map((item) => item.title);`,
    useError: { code: 'TS2339', start: { line: 3 } },
    absent: [['CreateLocale.tsx', "on type 'object | object'"]],
  },
  {
    name: 'a field with a const assertion and an assignment after &&',
    files: {
      'chart/CustomView.ts': fixture('echarts-CustomView.ts'),
      'scale/Interval.ts': fixture('echarts-Interval.ts'),
      'scale/Scale.ts': fixture('echarts-Scale.ts'),
      'util/types.ts': "export type AxisScaleType = 'interval' | 'ordinal' | 'time' | 'log';",
    },
    use: `class Scale { type: 'log' | 'time' = 'log'; }
class Log extends Scale { type = 'log' as const; }
export const scale: Scale = new Log();
export const run = (options: { size?: number }): number => { options.size == null && (options.size = 1); return options.size; };
export const bad = (options: { size?: number }): number => options.size;`,
    useError: { code: 'TS2322', start: { line: 5 } },
    absent: [
      ['chart/CustomView.ts', "Argument of type 'number | undefined'"],
      ['scale/Interval.ts', "to a parameter of type 'Scale'"],
    ],
  },
  {
    name: 'a member of an intersection after ??=',
    files: {
      'index.ts': fixture('elysia-index.ts'),
      'types.ts': `export type AnyLocalHook = {
  [Key in 'body' | 'cookie' | 'headers' | 'params' | 'query' | 'response' | 'standaloneValidator' | 'tags' | 'type' | 'webSocket' | 'websocket']?: any;
} & {
  config?: { cookie?: object };
  detail?: { tags?: string[] };
};`,
    },
    use: `type Options = { size?: number } & { name: string };
export const run = (options?: Options) => { options ??= { name: 'a' }; return options.size; };
export const bad = (options?: Options) => { options ??= { name: 'a' }; return options.missing; };`,
    useError: { code: 'TS2339', start: { line: 3 } },
    absent: [['index.ts', "on type 'intersection | object'"]],
  },
  {
    name: 'a conditional type that depends on a type parameter of a function',
    files: {
      'nodes/LexicalElementNode.ts': fixture('lexical-LexicalElementNode.ts'),
      'LexicalDOMSlot.ts': fixture('lexical-LexicalDOMSlot.ts'),
      'LexicalNode.ts': 'export class LexicalNode { key = ""; }',
      'LexicalUtils.ts': `import type { DOMSlot, ElementDOMSlot } from './LexicalDOMSlot';
import type { LexicalNode } from './LexicalNode';
import type { ElementNode } from './nodes/LexicalElementNode';
type DOMSlotForNode<N extends LexicalNode> = N extends ElementNode ? ElementDOMSlot<HTMLElement> : DOMSlot<HTMLElement>;
export declare function $getDOMSlot<N extends LexicalNode>(node: N, dom: HTMLElement, editor?: unknown): DOMSlotForNode<N>;`,
    },
    use: `class Leaf { size = 1; }
class Group extends Leaf { children = [1]; }
type For<T extends Leaf> = T extends Group ? { all: number[] } : { one: number };
declare const get: <T extends Leaf>(node: T) => For<T>;
export const run = (group: Group) => get(group).all;
export const bad = (value: For<Leaf>) => value.all;`,
    useError: { code: 'TS2339', start: { line: 6 } },
    absent: [['nodes/LexicalElementNode.ts', "on type 'DOMSlot'"]],
  },
  {
    name: 'computed keys made of constants, and `in` with members of unknown types',
    files: {
      'internal/core.ts': fixture('effect-core.ts'),
      'ui/internal/story.ts': fixture('effect-story.ts'),
      'ui/testing/Steps.ts': fixture('effect-Steps.ts'),
    },
    use: `const prefix = 'a';
const key = \`\${prefix}/key\` as const;
declare const make: (options: { [key]: () => number; size: number }) => void;
make({ [key]: () => 1, size: 1 });
type Value<T> = T extends string ? 1 : 2;
type Load<T> = { value: Value<T> } | { error: Value<T> };
export const run = <T,>(load: Load<T>) => ('value' in load ? load.value : load.error);
make({ size: 1 });`,
    useError: { code: 'TS2345', start: { line: 8 } },
    absent: [
      ['internal/core.ts', "Argument of type 'object'"],
      ['ui/internal/story.ts', "Property 'error' does not exist"],
    ],
  },
  {
    name: '`==` with a member of an enum and with a string',
    files: {
      'browser/src/dsl/animation_timeline_builder.ts': fixture('angular-animation_timeline_builder.ts'),
      'browser/src/dsl/animation_ast.ts': fixture('angular-animation_ast.ts'),
      'src/animations.ts': `export enum AnimationMetadataType { State = 0, Transition = 1, Sequence = 2, Group = 3, Animate = 4, Keyframes = 5, Style = 6, Trigger = 7, Reference = 8, AnimateChild = 9, AnimateRef = 10, Query = 11, Stagger = 12 }
export type AnimateTimings = { duration: number; delay: number; easing: string | null };
export interface AnimationOptions { delay?: number | string; params?: { [name: string]: any } }`,
      'virtual-scroll-viewport.ts': fixture('angular-components-virtual-scroll-viewport.ts'),
    },
    use: `enum Kind { A, B }
type Item = { kind: Kind.A; a: number } | { kind: Kind.B; b: number };
export const run = (item: Item) => (item.kind == Kind.A ? item.a : item.b);
export const only = (key: 'a' | 'b'): 'a' => (key == 'a' ? key : 'a');
export const bad = (key: 'a' | 'b'): 'a' => (key != 'a' ? key : 'a');`,
    useError: { code: 'TS2322', start: { line: 5 } },
    absent: [
      ['browser/src/dsl/animation_timeline_builder.ts', 'StyleAst | KeyframesAst'],
      ['virtual-scroll-viewport.ts', 'Cannot assign'],
    ],
  },
  {
    name: 'an alias of the type of a class',
    files: {
      'controller.ts': fixture('videojs-controller.ts'),
      'create-i18n.ts': fixture('videojs-create-i18n.ts'),
    },
    use: `class Store { static size = 1; value = ''; }
type Constructor = typeof Store;
export const run = (store: Constructor = Store) => new store().value.length + store.size;
export const bad: Constructor = new Store();`,
    useError: { code: 'TS2322', start: { line: 4 } },
    absent: [['create-i18n.ts', 'Cannot assign']],
  },
  {
    name: 'members that a project adds to the interfaces of all values',
    files: {
      '@types/utils.ts': fixture('drizzle-kit-utils.ts'),
      'introspect-gel.ts': fixture('drizzle-kit-introspect-gel.ts'),
    },
    use: `declare global {
  interface Number { twice(): number }
  interface Function { calls: number }
  interface Object { should: { equal(value: unknown): void } }
}
class Item { size = 1; }
new Item().should.equal(Item.calls + (2).twice());
new Item().calls;`,
    useError: { code: 'TS2339', start: { line: 8 } },
    absent: [['introspect-gel.ts', 'does not exist on type']],
  },
  {
    name: 'an augmentation of a module that exports a member of a namespace',
    files: {
      'babylon.glTF2Interface.d.ts': fixture('babylon-gltf2-interface.d.ts'),
      'EXT_lights_image_based.types.ts': fixture('babylon-lights-image-based.types.ts'),
      'EXT_lights_image_based.pure.ts': fixture('babylon-lights-image-based.pure.ts'),
      'alias.d.ts': `declare module 'alias' { import Inner = Outer.Inner; export = Inner; }
declare namespace Outer.Inner { interface Light { intensity: number } }`,
      'augment.ts': "export {};\ndeclare module 'alias' { interface Light { loaded?: number } }",
    },
    use: `import type { Light } from 'alias';
export const run = (light: Light) => light.loaded ?? light.intensity;
export const bad = (light: Light) => light.color;`,
    useError: { code: 'TS2339', start: { line: 3 } },
    absent: [['EXT_lights_image_based.pure.ts', 'does not exist on type']],
  },
  {
    name: 'a member of an intersection with a part of an unknown type',
    files: {
      'src/commands/autoRebase.ts': fixture('gitlens-autoRebase.ts'),
      'src/commands/commandContext.ts': fixture('gitlens-commandContext.ts'),
      'src/commands/commandContext.utils.ts': fixture('gitlens-commandContext.utils.ts'),
      'src/views/nodes/abstract/viewNode.ts': fixture('gitlens-viewNode.ts'),
    },
    use: `interface Open { [key: string]: any }
type Event = { params: { realm: string } } & Open;
export const run = (event: Event) => event.other.size;
export const bad = (event: Event) => event.params.size;`,
    useError: { code: 'TS2339', start: { line: 4 } },
    absent: [['src/commands/autoRebase.ts', 'does not exist on type']],
  },
  {
    name: 'a value that an assertion function tests',
    files: {
      'cdp/DeviceRequestPrompt.ts': fixture('puppeteer-DeviceRequestPrompt.ts'),
      'util/assert.ts': fixture('puppeteer-assert.ts'),
      'api/CDPSession.ts': `export interface CDPSession {
  off(name: string, listener: unknown): void;
  on(name: string, listener: unknown): void;
  send(name: string, options?: object): Promise<void>;
}`,
    },
    use: `import { assert } from './util/assert';
declare function isText(value: unknown): asserts value is string;
class Shape { mustBeRound(): asserts this is Round {} }
class Round extends Shape { radius = 1; }
export const run = (a?: string) => { assert(a !== undefined && a !== 'b'); return a.length; };
export const text = (a: string | number) => { isText(a); return a.length; };
export const round = (shape: Shape) => { shape.mustBeRound(); return shape.radius; };
export const bad = (a?: string, b?: string) => { assert(a); return a.length + b.length; };`,
    useError: { code: 'TS18048', start: { line: 8 } },
    absent: [
      ['cdp/DeviceRequestPrompt.ts', "is possibly 'null'"],
      ['cdp/DeviceRequestPrompt.ts', "'CDPSession | null'"],
    ],
  },
  {
    name: 'a value that other statements than an assignment give',
    files: { 'index.ts': fixture('babylon-dev-host.ts') },
    use: `declare function get(): string;
export const nested = (count: number) => {
  let a: string | undefined;
  ${Array.from({ length: 20 }, (_, i) => `if (count === ${i}) { a = get(); } else `).join('')}{ a = 'b'; }
  return a.length;
};
export const block = () => { let a: string | undefined; { a = get(); } return a.length; };
export const list = () => { let a: string | undefined; const b = [(a = get())]; return a.length + b.length; };
export const long = (count: number, a?: string) => { a = get(); ${'if (count) a = get(); '.repeat(40)} return a.length; };
export const bad = (a?: string) => { get(); return a.length; };`,
    useError: { code: 'TS18048', start: { line: 10 } },
    absent: [['index.ts', "'ImportPromise' is possibly"]],
  },
  {
    name: 'a type predicate for a part of the alternatives',
    files: {
      'src/schema/engine/type.ts': fixture('typebox-engine-type.ts'),
      'src/guard/guard.ts': fixture('typebox-guard.ts'),
      'src/guard/index.ts': "export * as Guard from './guard.ts';",
      'src/schema/types/index.ts': `export interface XSchemaObject { [key: string]: unknown }
export interface XType { type: string[] | string }`,
    },
    use: `interface Pipe { transform(value: unknown): unknown }
interface Options { schema?: string; pipes?: Pipe[] }
interface Base { name: string }
interface Named extends Base { id: number }
declare function isOptions(value: unknown): value is Options;
declare function isBase(value: unknown): value is Base;
export const options = (value: Pipe | Options) => (isOptions(value) ? value.schema : value.transform(1));
export const pipe = (value: Pipe) => (isOptions(value) ? value.schema : value.transform(1));
export const base = (value: Named | string) => (isBase(value) ? value.id : value.length);
export const bad = (value: Pipe | Options) => (isOptions(value) ? value.transform(1) : 0);`,
    useError: { code: 'TS2339', start: { line: 10 } },
    absent: [['src/schema/engine/type.ts', 'TS2345']],
  },
  {
    name: 'an assignment in the initializer of a variable',
    files: {
      'targets/node/extensionHostAttacher.ts': fixture('vscode-js-debug-extensionHostAttacher.ts'),
      'targets/node/program.ts': 'export declare class WatchDogProgram { stopped: Promise<object>; stop(): void }',
      'targets/node/nodeAttacherBase.ts': `import type { WatchDogProgram } from './program';
export declare class NodeAttacherBase<T> { protected program?: WatchDogProgram; protected data: T }`,
    },
    use: `class Box { size = 1; }
export const run = (a?: Box) => { const b = (a = new Box()); return a.size + b.size; };
export const bad = (a?: Box) => { const b = new Box(); return a.size + b.size; };`,
    useError: { code: 'TS18048', start: { line: 3 } },
    absent: [['targets/node/extensionHostAttacher.ts', "'this.program' is possibly"]],
  },
  {
    name: 'a branch that leaves in all of its parts',
    files: {
      'adapter/debugAdapter.ts': fixture('vscode-js-debug-debugAdapter.ts'),
      'adapter/source.ts': 'export declare class Source { url: string }',
      'adapter/sourceContainer.ts': `import type { Source } from './source';
export interface IUiLocation { lineNumber: number; columnNumber: number; source: Source }
export declare class SourceContainer {
  getSourceByOriginalUrl(url: string): Source | undefined;
  preferredUiLocation(location: IUiLocation): Promise<IUiLocation>;
  source(reference: unknown): Source | undefined;
}`,
    },
    use: `declare function fail(): never;
export const either = (b: number, a?: string) => { if (!a) { if (b) { return 0; } else { throw new Error('a'); } } return a.length; };
export const cases = (b: number, a?: string) => { if (!a) { switch (b) { case 1: return 0; default: return 1; } } return a.length; };
export const caught = (b: number, a?: string) => { if (!a) { try { return b; } catch { fail(); } } return a.length; };
export const otherwise = (b: number, a?: string) => { if (a) { b++; } else { return 0; } return a.length + b; };
export const bad = (b: number, a?: string) => { if (!a) { switch (b) { case 1: break; default: return 1; } } return a.length; };`,
    useError: { code: 'TS18048', start: { line: 6 } },
    absent: [['adapter/debugAdapter.ts', "of type 'IUiLocation'"]],
  },
  {
    name: 'an overload and a callback with parameters of an open type',
    files: {
      'customBreakpointsUI.ts': fixture('vscode-js-debug-customBreakpointsUI.ts'),
      'debugLinkUI.ts': fixture('vscode-js-debug-debugLinkUI.ts'),
      'vscode.d.ts': `interface Thenable<T> extends PromiseLike<T> {}
declare module 'vscode' {
  interface QuickPickItem { label: string }
  interface QuickPickOptions { canPickMany: true; placeHolder?: string }
  namespace commands { function registerCommand(command: string, callback: (...args: any[]) => any): void; }
  namespace window {
    function showQuickPick(items: readonly string[], options: QuickPickOptions): Thenable<string[] | undefined>;
    function showQuickPick<T extends QuickPickItem>(items: readonly T[], options: QuickPickOptions): Thenable<T[] | undefined>;
  }
}`,
    },
    use: `declare function on(callback: (first: number, ...rest: string[]) => void): void;
declare function pair(callback: (...rest: [string, number]) => void): void;
declare function both(callback: (first: number, second: string) => void): void;
on((a, b, c) => { a.toFixed(); b.length; c.length; });
on((a, ...b) => { b.map((item) => item.length); });
pair((a, b) => { a.length; b.toFixed(); });
both((...a) => { a[0].toFixed(); a[1].length; });
on((a, b) => { b.toFixed(); });`,
    useError: { code: 'TS2339', start: { line: 8 } },
    absent: [
      ['customBreakpointsUI.ts', "'id' does not exist"],
      ['debugLinkUI.ts', 'TS2345'],
    ],
  },
  {
    name: 'a method that tells what its receiver is',
    files: {
      'src/commands/openComparisonOnRemote.ts': fixture('gitlens-openComparisonOnRemote.ts'),
      'src/commands/commandContext.ts': fixture('gitlens-commandContext.ts'),
      'src/commands/commandContext.utils.ts': fixture('gitlens-commandContext.utils.ts'),
      'src/views/nodes/abstract/viewNode.ts': fixture('gitlens-viewNode.ts'),
    },
    use: `class Shape { isRound(): this is Round { return false; } }
class Round extends Shape { radius = 1; }
export const run = (shape?: Shape) => (shape?.isRound() ? shape.radius : 0);
export const bad = (shape: Shape) => (shape.isRound() ? 0 : shape.radius);`,
    useError: { code: 'TS2339', start: { line: 4 } },
    absent: [['src/commands/openComparisonOnRemote.ts', "does not exist on type 'ViewNode'"]],
  },
  {
    name: 'an array for a variable that starts as an empty one',
    files: { 'grid.tsx': fixture('babylon-gridPropertyGridComponent.tsx') },
    use: `export const run = (a: string[]) => { let b = []; b = a; return b.length; };
export const bad = () => { let b = []; b = 1; return b; };`,
    useError: { code: 'TS2322', start: { line: 2 } },
    absent: [['grid.tsx', 'Cannot assign']],
  },
  {
    name: 'a type predicate for an intersection with Omit',
    files: {
      'eslint.ts': fixture('vscode-eslint-eslint.ts'),
      'shared/settings.ts':
        'export type ConfigurationSettings = { validate: string; workingDirectory: string | undefined };',
    },
    use: `interface Options { size: number; name?: string }
type Settings = Omit<Options, 'name'> & { library: string | undefined };
declare function hasLibrary(value: Settings): value is Settings & { library: string };
declare function load(library: string): void;
export const run = (settings: Settings) => { if (hasLibrary(settings)) load(settings.library); };
export const bad = (options: Options) => { load(options.size); };`,
    useError: { code: 'TS2345', start: { line: 6 } },
    absent: [['eslint.ts', 'TS2345']],
  },
  {
    name: 'a value that a condition or a pattern assigns',
    files: {
      'async/channel.ts': fixture('deno-std-channel.ts'),
      'injected/util.ts': fixture('puppeteer-injected-util.ts'),
    },
    use: `declare function next(): string | undefined;
declare function get(): { a: string };
export const loop = (a?: string) => { while ((a = next()) !== undefined) a.length; };
export const left = (a?: string) => { if (!a && !(a = next())) return 0; return a.length; };
export const pattern = (a?: string) => { ({ a } = get()); return a.length; };
export const member = (o: { p?: string }) => { ({ a: o.p } = get()); return o.p.length; };
export const each = (list: string[], a?: string) => { a = 'x'; for (a of list) a.length; return a.length; };
export const parents = (node: Node) => { for (let n: Node | null = node; n; n = n.parentNode) n.nodeName; };
export const bad = (a?: string, b?: string) => { if ((b = next())) return a.length; return b; };`,
    useError: { code: 'TS18048', start: { line: 9 } },
    absent: [
      ['async/channel.ts', 'is possibly'],
      ['injected/util.ts', 'is possibly'],
    ],
  },
  {
    name: 'an assertion of a type that depends on the argument',
    files: {
      'lib/stores/repositories-store.ts': fixture('kactus-repositories-store.ts'),
      'lib/databases/repositories-database.ts': fixture('kactus-repositories-database.ts'),
      'lib/fatal-error.ts': fixture('kactus-fatal-error.ts'),
      'models/repository.ts': fixture('kactus-repository.ts'),
    },
    use: `declare function defined<T>(value: T): asserts value is NonNullable<T>;
declare function some<T>(value: T | null | undefined): asserts value is T;
export const run = (a?: string, b?: string) => { defined(a); some(b); return a.length + b.length; };
export const bad = (a?: string, b?: string) => { defined(a); return a.length + b.length; };`,
    useError: { code: 'TS18048', start: { line: 4 } },
    absent: [['lib/stores/repositories-store.ts', 'TS2345']],
  },
  {
    name: 'the own members of a class with an unknown base after a type predicate',
    files: { 'glyphs/glyph.ts': fixture('bokeh-glyph.ts'), 'glyphs/webgl/base.ts': fixture('bokeh-webgl-base.ts') },
    use: `type Constructor = new (...args: any[]) => { base: number };
interface Options { pipes?: number[] } interface Factory extends Function { new (): object }
declare function isOptions(value: unknown): value is Options; declare function isSized(value: unknown): value is { length: number };
export const pipes = (a?: string | Factory | Options) => (isOptions(a) ? a.pipes : 0);
export const sized = (a: string | number) => (isSized(a) ? a.length + a.charAt(0) : a);
declare function mix<T extends Constructor>(base: T): T & (new (...args: any[]) => { mixed(): void });
class Root { base = 1; }
class View extends mix(Root) { gl?: { draw(): void }; own = 1; hasGl(): this is { gl: { draw(): void } } { return true; } }
class Plain { own = 1; }
export const run = (view: View) => { if (view.hasGl()) { view.gl.draw(); return view.own + view.base; } return 0; };
export const bad = (view: Plain) => view.gl;`,
    useError: { code: 'TS2339', start: { line: 11 } },
    absent: [['glyphs/glyph.ts', "does not exist on type 'object'"]],
  },
  {
    name: 'a type predicate that the methods of a union declare',
    files: {
      'ErrorResult.ts': fixture('dossierhq-ErrorResult.ts'),
      'client/AdvisoryLockUtils.ts': fixture('dossierhq-AdvisoryLockUtils.ts'),
    },
    use: `class Ok { value = 1; isOk(): this is Ok { return true; } }
class Bad { error = 'e'; isOk(): this is Ok { return false; } }
export const run = (a: Ok | Bad) => (a.isOk() ? a.value : a.error);
export const bad = (a: Ok | Bad, b: Ok | Bad) => (a.isOk() ? b.value : 0);`,
    useError: { code: 'TS2339', start: { line: 4 } },
    absent: [
      ['ErrorResult.ts', 'TS2339'],
      ['client/AdvisoryLockUtils.ts', 'TS2339'],
    ],
  },
  {
    name: 'a value that ArrayBuffer.isView tests',
    files: {
      'loaders/glTFValidation.ts': fixture('babylon-glTFValidation.ts'),
      'core/browser.d.ts': fixture('babylon-browser.d.ts'),
      'babylon.glTF2Interface.d.ts': fixture('babylon-gltf2-interface.d.ts'),
    },
    use: `declare function read(data: Uint8Array): string;
declare const ownBuffer: { isView(data: unknown): boolean };
export const run = (data: string | Uint8Array) => (ArrayBuffer.isView(data) ? read(data) : data.length);
export const bad = (data: string | Uint8Array) => (ownBuffer.isView(data) ? read(data) : data);`,
    useError: { code: 'TS2345', start: { line: 4 } },
    absent: [['loaders/glTFValidation.ts', 'TS2345']],
  },
  {
    name: 'a value that the header of a loop or a switch assigns',
    files: {
      'cmap/connection.ts': fixture('mongodb-connection.ts'),
      'cmap/wire_protocol/responses.ts': fixture('mongodb-responses.ts'),
      'sessions.ts': fixture('mongodb-sessions.ts'),
    },
    use: `declare function next(): string | undefined;
export const pattern = (a?: string) => { for ([a] of [['x']]) a.length; };
export const member = (o: { a?: string }) => { for (o.a of ['x']) o.a.length; };
export const choice = (a?: string) => { switch ((a = next())) { case undefined: return 0; default: return a.length; } };
export const bad = (a?: string, b?: string) => { for (b of ['x']) a.length; };`,
    useError: { code: 'TS18048', start: { line: 5 } },
    absent: [['cmap/connection.ts', "'document' is possibly"]],
  },
  {
    name: 'a type predicate that tells a primitive value from a type with an unknown base',
    files: {
      'domain-model-naming.ts': fixture('langium-domain-model-naming.ts'),
      'generated/ast.ts': fixture('langium-ast.ts'),
    },
    use: `type Constructor = new (...args: any[]) => { base: number };
declare function mix<T extends Constructor>(base: T): T & (new (...args: any[]) => { mixed(): void });
class View extends mix(class { base = 1; }) { own = 1; }
declare function isView(value: unknown): value is View;
export const run = (view: View | string) => (isView(view) ? view.own : view.length);
export const bad = (view: View | string) => (isView(view) ? 0 : view.own);`,
    useError: { code: 'TS2339', start: { line: 6 } },
    absent: [['domain-model-naming.ts', 'TS2339']],
  },
  {
    name: 'a standard type to which the project adds a member',
    files: {
      'graphics/context/framebuffer.ts': fixture('Excalibur-framebuffer.ts'),
      'particles/gpu-particle-renderer.ts': fixture('Excalibur-gpu-particle-renderer.ts'),
    },
    use: `declare global { interface Map<K, V> { own: V } interface OwnStore { size: number } }
export const run = (map: Map<string, number>) => map.get('a');
export const bad = (store: OwnStore) => store.get('a');`,
    useError: { code: 'TS2339', start: { line: 3 } },
    absent: [['particles/gpu-particle-renderer.ts', "on type 'WebGL2RenderingContext'"]],
  },
  {
    name: 'a type predicate for one of several types with unknown bases',
    files: { 'core/util/ndarray.ts': fixture('bokeh-ndarray.ts') },
    use: `type Constructor = new (...args: any[]) => { base: number };
declare function mix<T extends Constructor>(base: T): T & (new (...args: any[]) => { mixed(): void });
class A extends mix(class { base = 1; }) { own = 1; }
class B extends mix(class { base = 2; }) { own = 2; }
declare function isView(value: unknown): value is A | B; declare function isText(value: unknown): value is A | B | string;
declare function check(value: unknown): asserts value is A | B;
export const run = (view: A | B | string) => (isView(view) ? view.own : view.length);
export const rest = (view: A | string | number) => (isText(view) ? 0 : view.toFixed());
export const checked = (view: A | B | number) => { check(view); return view.own; };
export const bad = (view: A | B | string) => (isView(view) ? 0 : view.own);`,
    useError: { code: 'TS2339', start: { line: 10 } },
    absent: [['core/util/ndarray.ts', 'TS2339']],
  },
  {
    name: 'an object with the members of an iterator',
    files: { 'plugins/mapset.ts': fixture('immer-mapset.ts') },
    use: `declare function take(iterator: Iterator<number>): void;
export const done: IteratorResult<number> = { value: undefined, done: true };
take({ next: () => ({ value: 1, done: false }) });
take({ value: 1 });`,
    useError: { code: 'TS2345', start: { line: 4 } },
    absent: [['plugins/mapset.ts', 'TS2345']],
  },
  {
    name: 'a value that a getter asserts for the callee of a later call',
    files: {
      'src/vs/editor/contrib/rename/browser/renameWidget.ts': fixture('vscode-renameWidget.ts'),
      'src/vs/base/common/types.ts': fixture('vscode-types.ts'),
    },
    use: `declare function assert(value: unknown): asserts value;
class Box { value?: string; get text() { assert(this.value); return this.value; } }
export const run = (box: Box) => { box.text.trim(); return box.text.length; };
export const bad = (box: Box) => { box.text.trim(); return box.value.length; };`,
    useError: { code: 'TS18048', start: { line: 4 } },
    absent: [['src/vs/editor/contrib/rename/browser/renameWidget.ts', 'TS2532']],
  },
  {
    name: 'a value that a function of a missing module can test or assert',
    files: {
      'components/_util/getScroll.ts': fixture('ant-design-getScroll.ts'),
      'measure/box-model/canvas.ts': fixture('storybook-canvas.ts'),
    },
    use: `import { invariant, isText } from 'missing';
export const tested = (value?: string | string[]) => (isText(value) ? value.trim() : 0);
export const literal = (value: 'a' | { b: 1 }): 'a' | undefined => {
  if (isText(value) && typeof value === 'string') return value;
};
export const listed = (value: string | string[]) => { if (!isText(value)) value = value ? [value] : []; return value[0].length; };
export const rest = (value: { options?: { a?: 1; b?: 2 } }) => {
  invariant(value.options);
  const { a, ...others } = value.options ?? {};
  return [a, others.b];
};
export const bad = (value?: string, other?: string) => { invariant(other); return value.length; };`,
    useError: { code: 'TS18048', start: { line: 12 } },
    absent: [
      ['components/_util/getScroll.ts', 'TS18047'],
      ['components/_util/getScroll.ts', 'TS2339'],
      ['measure/box-model/canvas.ts', 'TS2345'],
      ['measure/box-model/canvas.ts', 'TS2322'],
    ],
  },
  {
    name: 'an array that a generic call around it can take as a tuple',
    files: {
      'internal/trie.ts': fixture('effect-trie.ts'),
      'Option.ts': `export interface Option<A> { readonly valueOrUndefined: A | undefined }
export declare function some<A>(value: A): Option<A>;
export declare function none<A = never>(): Option<A>;`,
    },
    use: `declare function load<T>(key: string, fallback: T): T;
declare function take(range: [number, number]): void;
let range: [number, number];
range = load('range', [0, 100]);
take(load('range', [0, 1]));
const either = load('range', [0, 1]) || [1, 2];
export const bad = (list: number[]) => { take(list); return [range, either]; };`,
    useError: { code: 'TS2345', start: { line: 7 } },
    absent: [['internal/trie.ts', 'TS2322']],
  },
  {
    name: 'a variable in a nested pattern with the name of a property around it',
    files: { 'sample.ts': fixture('umbrella-sample.ts'), 'float.ts': fixture('umbrella-float.ts') },
    use: `interface Grid { data: number[]; stride: [number, number]; limit?: number }
export const run = ({ data, stride: [stride, row] }: Grid) => data.slice(1 * stride, 2 + stride + row);
export const named = ({ data: { length: data }, limit: end = 1, stride: [stride] }: Grid) => data * stride + end.toFixed();
export const bad = ({ data, limit: end }: Grid) => end.toFixed() + data;`,
    useError: { code: 'TS18048', start: { line: 4 } },
    absent: [['sample.ts', 'TS2363']],
  },
  {
    name: 'a literal type that a declaration and not a literal gives',
    files: { 'color-palettes.ts': fixture('kepler-color-palettes.ts') },
    use: `const TYPES: { A: 'a'; B: 'b' } = { A: 'a', B: 'b' };
const fixed = 'a' as const; const inferred = 'a'; const states = { inferred };
declare function take(options: { type: 'a' | 'b' }): void; declare function takeText(text: 'a'): void;
class Named { static readonly first = 'a'; }
[{ type: TYPES.A }].map((options) => take(options)); [fixed, fixed].forEach((text) => takeText(text));
let state = states.inferred; state = 'z'; let first = Named.first; first = 'z';
export const pick = (type: 'a' | 'b') => { const options = { type }; take(options); return [state, first]; };
let kept = fixed; kept = 'z';
export const bad = kept;`,
    useError: { code: 'TS2322', start: { line: 8 } },
    absent: [['color-palettes.ts', 'TS2345']],
  },
  {
    name: 'a property that is tested before a pattern takes it out',
    files: { 'channeldef.ts': fixture('vega-lite-channeldef.ts'), 'sort.ts': fixture('vega-lite-sort.ts') },
    use: `interface Options { sort?: string | number[] | null; other?: string }
declare function take(text: string): void;
export const run = (options: Options) => { if (typeof options.sort === 'string') { const { sort } = options; take(sort); } };
export const early = (options: Options) => { if (!options.other) return; const { other } = options; take(other); };
export const bad = (options: Options) => { if (!options.other) return; const { sort } = options; take(sort); };`,
    useError: { code: 'TS2345', start: { line: 5 } },
    absent: [['channeldef.ts', "passed to a parameter of type 'string'"]],
  },
  {
    name: 'a value of a partly known type after a predicate',
    files: {
      'channeldef.ts': fixture('vega-lite-channeldef.ts'),
      'bin.ts': fixture('vega-lite-bin.ts'),
      'compile/mark/encode/valueref.ts': fixture('vega-lite-valueref.ts'),
    },
    use: `interface Text { text: string }
declare function isText(value: unknown): value is Text;
export const bad = (value: Text | number): number => (isText(value) ? value : 0);`,
    useError: { code: 'TS2322', start: { line: 3 } },
    absent: [['compile/mark/encode/valueref.ts', "cannot be passed to a parameter of type 'object'"]],
  },
  {
    name: 'values that a function of a missing module gets without asserting anything',
    files: { 'log.ts': fixture('cypress-log.ts') },
    use: `import { log, setFlag } from 'missing';
export function toggle(open: boolean) { setFlag(!open); const state = { open }; state.open = true; }
export function f(x: { a: number }) {
${'  log(x.a);\n'.repeat(34)}  const text: string = x.a;
}`,
    useError: { code: 'TS2322', start: { line: 38 } },
    absent: [
      ['log.ts', "Property 'serializationKey'"],
      ['log.ts', "Property '$el'"],
    ],
  },
  {
    name: 'code after process.exit without the declarations of Node.js',
    files: { 'parse-args.ts': fixture('typeorm-parse-args.ts') },
    use: `import process from 'node:process';
export function f(x?: string): string { if (!x) process.exit(1); return x; }
export function bad(x?: string): string { if (!x) process.cwd(); return x; }`,
    useError: { code: 'TS2322', start: { line: 3 } },
    absent: [['parse-args.ts', "Cannot assign 'string | undefined' to 'string'"]],
  },
  {
    name: 'the cases of a switch over the kind of an unknown value',
    files: { 'hash.ts': fixture('vscode-hash.ts') },
    use: `export function f(value: unknown): string | number { switch (typeof value) { case 'string': case 'number': return value; default: return 1; } }
export function bad(value: unknown): string { switch (typeof value) { case 'string': case 'number': return value; default: return ''; } }`,
    useError: { code: 'TS2322', start: { line: 2 } },
    absent: [['hash.ts', "Argument of type 'unknown'"]],
  },
  {
    name: 'an object whose optional member passed a test of its type',
    files: { 'chatDailyUsage.ts': fixture('vscode-chatDailyUsage.ts') },
    use: `interface Box { items?: string[] }
declare function isMaybe(value: unknown): value is string[] | undefined;
export const some = (box?: Box) => (Array.isArray(box?.items) ? box.items : []);
export const bad = (box?: Box) => (isMaybe(box?.items) ? box.items : []);`,
    useError: { code: 'TS18048', start: { line: 4 } },
    absent: [['chatDailyUsage.ts', "'parsed' is possibly 'null'"]],
  },
  {
    name: 'what an optional chain evaluates only for a present value',
    files: { 'ollamaProvider.ts': fixture('vscode-ollamaProvider.ts') },
    use: `interface Call { args: string[] }
export const next = (call?: Call) => call?.args[call.args.indexOf('--out') + 1];
export const rest = (call?: Call) => call?.args.slice(call.args.length - 1).map((text) => call.args.indexOf(text));
export const bad = (other: Call, call?: Call) => other?.args.slice(call.args.length);`,
    useError: { code: 'TS18048', start: { line: 4 } },
    absent: [['ollamaProvider.ts', "'modelInfo.model_info' is possibly 'undefined'"]],
  },
  {
    name: 'an empty default for a value of a type parameter',
    files: { 'VisualMapModel.ts': fixture('echarts-VisualMapModel.ts') },
    use: `export const key = <T extends { key?: number }>(options?: T) => (options || {}).key;
export const bad = <T>(options?: T) => (options || {}).key;`,
    useError: { code: 'TS2339', start: { line: 2 } },
    absent: [['VisualMapModel.ts', "does not exist on type 'T | object'"]],
  },
  {
    name: 'other values where a constant of a module is the first one',
    files: { 'note-utils.ts': fixture('clerk-note-utils.ts'), 'constants.ts': fixture('clerk-constants.ts') },
    use: `import * as constants from './constants';
declare function same<T>(value: T): T;
export let text = constants.NO_NOTES_BODY; text = 'other';
export let part = same('a'); part = 'b';
export function f(name: string) { let mode = name || false; if (!mode) return ''; return mode.length; }
export let wide = Math.random() > 1 ? 'a' : 'b'; wide = 'c'; wide = 1;`,
    useError: { code: 'TS2322', start: { line: 6 } },
    absent: [['note-utils.ts', "Cannot assign 'string'"]],
  },
  {
    name: 'other values where a constant that a pattern takes out is the first one',
    files: { 'chess/engine.ts': fixture('mu-engine.ts'), 'chess/constants.ts': fixture('mu-constants.ts') },
    use: `import * as constants from './chess/constants';
const { white } = constants;
export class State { side = white; set() { this.side = 8; } }
const source = { get size() { return 0; } };
export let size = source.size; size = 1;
const { size: first } = source;
export let next = first; next = 1;
const fixed = { kind: 'a' } as const;
export let kind = fixed.kind; kind = 'b';`,
    useError: { code: 'TS2322', start: { line: 9 } },
    absent: [['chess/engine.ts', "to '0'"]],
  },
  {
    name: 'a default of a parameter whose type the context gives',
    files: { 'useOffset.ts': fixture('rc-slider-useOffset.ts') },
    use: `type Mode = 'unit' | 'dist';
declare function take(mode: Mode): void;
declare function on(callback: (mode?: Mode) => void): void;
on((mode = 'unit') => take(mode));
export const f: (mode?: Mode) => void = (mode = 'unit') => take(mode);
export function bad(mode = 'unit') { take(mode); }`,
    useError: { code: 'TS2345', start: { line: 6 } },
    absent: [['useOffset.ts', "Argument of type 'string' cannot be passed"]],
  },
  {
    name: 'a value after an assertion of a missing module under another name',
    files: { 'xtermTerminal.ts': fixture('vscode-xtermTerminal.test.ts') },
    use: `import { ok } from 'node:assert';
import check from 'tiny-invariant';
import { assert as test, log } from '../shared';
type Item = { name: string } | undefined;
export function f(a: Item, b: Item, c: Item) { ok(a); check(b); test(c); return a.name + b.name + c.name; }
export function bad(item: Item) { log(item); return item.name; }`,
    useError: { code: 'TS18048', start: { line: 6 } },
    absent: [['xtermTerminal.ts', 'possibly']],
  },
  {
    name: 'an instance of a subclass after a test for its base',
    files: {
      'source/core/errors.ts': fixture('got-errors.ts'),
      'source/core/response.ts': fixture('got-response.ts'),
      'source/index.ts': fixture('got-index.ts'),
      'test/error.ts': fixture('got-error-test.ts'),
      'test/helpers/rejects.ts': fixture('got-rejects.ts'),
    },
    use: `class Base { id = 1; }
class A extends Base { a = 1; }
class B extends Base { constructor(public b: number) { super(); } }
interface Named { name: string }
class Person implements Named { constructor(public name: string, public age: number) {} }
export const one = (x: A | null) => (x instanceof Base ? x.a : 0);
export const rest = (x: A | { z: number }) => { if (x instanceof Base) return x.a; return x.z; };
export const two = (x: A | B | string) => { if (!(x instanceof Base)) return 0; return 'a' in x ? x.a : x.b; };
export const other = (x: Named) => (x instanceof Person ? x.age : 0);
export const bad = (x: Base | null) => (x instanceof Base ? x.a : 0);`,
    useError: { code: 'TS2339', start: { line: 10 } },
    absent: [['test/error.ts', "'error.response' is possibly"]],
  },
  {
    name: 'static members that a namespace in a module augmentation adds to a class',
    files: {
      'animationGroup.pure.ts': fixture('babylon-animationGroup.pure.ts'),
      'animationGroup.types.ts': fixture('babylon-animationGroup.types.ts'),
      'shape.ts': 'export class Shape { static own = 1; }',
      'shape.types.ts': `import { Shape } from './shape';
declare module './shape' { namespace Shape { export let parse: (text: string) => Shape; } }`,
    },
    use: `import { Shape } from './shape';
Shape.parse = () => new Shape();
export const own: number = Shape.own + Shape.parse.length;
export const bad = new Shape().parse;`,
    useError: { code: 'TS2339', start: { line: 4 } },
    absent: [['animationGroup.pure.ts', "does not exist on type 'AnimationGroup'"]],
  },
  {
    name: 'alternatives that a discriminant with several values leaves',
    files: {
      'lean.ts': fixture('mermaid-parser-kit-lean.ts'),
      'result.ts': fixture('mermaid-parser-kit-result.ts'),
      'ast.ts': fixture('mermaid-parser-kit-ast.ts'),
    },
    use: `type S = { kind: 'a'; x: number } | { kind: 'b'; y: number };
export const direct = (s: S) => { const k = s.kind; if (k === 'a') return s.x; return s.y; };
export const taken = (s: S) => { const { kind } = s; switch (kind) { case 'a': return s.x; default: return s.y; } };
export const nested = (o: { s: S }) => { const k = o.s.kind; return k === 'a' ? o.s.x : o.s.y; };
export const flag = (r: { ok: true; x: 1 } | { ok?: false; y: 1 }) => (r.ok ? r.x : r.y);
export const written = (s: S) => { let k = s.kind; k = 'a'; return k === 'a' ? s.x : 0; };`,
    useError: { code: 'TS2339', start: { line: 6 } },
    absent: [['lean.ts', 'Cannot assign']],
  },
  {
    name: 'values of which a part is not known',
    files: {},
    use: `type Known = 'a' | 'b';
type Copy<T> = { [K in keyof T]: T[K] };
declare function take(value: Known): void;
declare function parse(text: string): any;
export const text = (v: Known | Copy<{ x: 1 }>) => { if (typeof v === 'string') take(v); };
export const event = (e: Event) => (e instanceof CustomEvent ? e.detail : 0);
export const found = (is: boolean) => (is ? { value: parse('') } : { error: 1 }).value.name;
export const missing = (is: boolean) => (is ? { value: 'a' } : { error: 1 }).value.length;`,
    useError: { code: 'TS2532', start: { line: 8 } },
    absent: [],
  },
  {
    name: 'spread tuples and the awaited results of async functions',
    files: {},
    use: `type Pair = [number, string];
declare function load(): Promise<string>;
async function nested() { return load(); }
const short = async () => await load();
export const copy = (p: Pair): Pair => [...p];
export const longer = (p: Pair): [number, string, boolean] => [...p, true];
export async function run() { const text: string = await nested(); return short().then((t) => t.length + text.length); }
export const wrong = (p: Pair): [number, string, boolean] => [...p, 1];`,
    useError: { code: 'TS2322', start: { line: 8 } },
    absent: [],
  },
  {
    name: 'an overload that surely fits before one that may fit',
    files: {},
    use: `type Unknown = Omit<{ a: 1 }, 'a'>;
declare function find(kind: 'x', options: { q: number }): string | null;
declare function find(kind: string, options: Unknown): number | null;
export const size = () => find('x', { q: 1 }).length;`,
    useError: { code: 'TS2531', start: { line: 4 } },
    absent: [],
  },
  {
    name: 'an instance of a subclass whose hierarchy has an unknown base',
    files: {
      'source/core/errors.ts': fixture('got-errors.ts'),
      'source/core/response.ts': fixture('got-response.ts'),
      'source/as-promise/index.ts': fixture('got-as-promise.ts'),
    },
    use: `import { Gone } from 'gone';
class A extends Gone { el: string | null = null; }
class B extends A { el: string = 'a'; own = 1; }
export const el = (g: A) => (g instanceof B ? g.el.length + g.own : 0);
export const bad = (g: A) => (g instanceof A ? g.el.length : 0);`,
    useError: { code: 'TS18047', start: { line: 5 } },
    absent: [['source/as-promise/index.ts', 'is possibly']],
  },
  {
    name: 'overloads with an argument of type any, a type parameter or a conditional type',
    files: {
      'src/data/selector/format_selector_value.ts': fixture('ha-format-selector-value.ts'),
      'src/common/array/ensure-array.ts': fixture('ha-ensure-array.ts'),
      'src/vanilla.ts': fixture('jotai-vanilla.ts'),
      'src/vanilla/atom.ts': fixture('jotai-atom.ts'),
      'src/vanilla/utils/atomWithLazy.ts': fixture('jotai-atom-with-lazy.ts'),
    },
    use: `declare function pick(value: string): number;
declare function pick(value: any): { a: 1 };
export const any = (value: any) => pick(value).a;
export const member = (x: Record<string, any>) => pick(x.value).a;
export const constrained = <T extends object>(value: T) => pick(value).a;
export const conditional = <T>(value: T extends string ? { x: T } : { y: T }) => pick(value).a;
export const bad = (value: string) => pick(value).a;`,
    useError: { code: 'TS2339', start: { line: 7 } },
    absent: [
      ['src/data/selector/format_selector_value.ts', "does not exist on type 'undefined'"],
      ['src/vanilla/utils/atomWithLazy.ts', 'TS2322'],
    ],
  },
])('accepts $name', async ({ files, use, useError, absent }) => {
  const { body } = await checkProject({ ...files, 'use.ts': use }, { moduleResolution: 'bundler', strict: true });
  const { result } = body as { result: Record<string, { code: string; message: string }[]> };
  expect(result['use.ts']!.filter(({ code }) => !['TS2307', 'TS2591'].includes(code))).toMatchObject([useError].flat());
  for (const [file, text] of absent) {
    const messages = result[file]!.map(({ code, message }) => `${code} ${message}`);
    expect(messages.filter((message) => message.includes(text))).toEqual([]);
  }
});

test.each([
  ['its body', 'for (let part = item; part; part = part.next) { part = null; }'],
  ['its increment', 'for (let part = item; part; part = null, part = part.next) {}'],
])('a loop condition does not narrow a variable that %s writes', async (_, loop) => {
  const source = `interface Item { next: Item | null }\nexport const run = (item: Item | null) => {\n  ${loop}\n};`;
  const { body } = await checkProject({ 'use.ts': source }, { strict: true });
  expect(body).toMatchObject({ result: { 'use.ts': [{ code: 'TS18047', start: { line: 3 } }] } });
});

test('a value keeps its type after many method calls', async () => {
  const source = `${'console.log(1);\n'.repeat(40)}const x = { a: 1 };\nexport const n: string = x.a;`;
  const { body } = await checkProject({ 'use.ts': source }, { strict: true });
  expect(body).toMatchObject({ result: { 'use.ts': [{ code: 'TS2322', start: { line: 42 } }] } });
});

/** 17 layers of interfaces, each of which extends all interfaces of the one before. */
function interfaceLayers(): string {
  const layers = Array.from({ length: 16 }, (_, i) =>
    layerNames(i + 1).map((name) => `interface ${name} extends ${layerNames(i).join(', ')} {}`)
  );
  return [layerNames(0).map((name) => `interface ${name} { ${name}: number }`), ...layers].flat().join('\n');
}

function layerNames(layer: number): string[] {
  return Array.from({ length: 4 }, (_, i) => `L${layer}_${i}`);
}

function callsWithUnion(): string {
  const bases = Array.from({ length: 30 }, (_, i) => `interface B${i + 1} extends B${i} { b${i}: string }`);
  const nodes = Array.from({ length: 40 }, (_, i) => `interface N${i} extends B30 { kind: ${i} }`);
  return `interface B0 { a: string }
${[...bases, ...nodes].join('\n')}
type Any = ${nodes.map((_, i) => `N${i}`).join(' | ')};
declare function visit(node: Any): void;
export function f(node: Any) { ${'visit(node); '.repeat(3000)} visit(1); }`;
}

test('reads Function members through call and construct signatures in augmented React types', async () => {
  const files = {
    'src/theming.tsx': fixture('emotion-theming.tsx'),
    'types/css-prop.d.ts': fixture('emotion-css-prop.d.ts'),
    'node_modules/@types/react/index.d.ts': fixture('definitely-typed-react-index.d.ts'),
  };
  const { body } = await checkProject(files, { strict: true });
  expect(body).toMatchObject({
    result: {
      'src/theming.tsx': expect.not.arrayContaining([
        expect.objectContaining({ code: 'TS2339', start: expect.objectContaining({ line: 94 }) }),
      ]),
    },
  });
});

test.each([true, false])(
  'narrows optional discriminants in case undefined and default with strict=%s',
  async (strict) => {
    const files = {
      'src/lib/responses/ResponseInputItems.ts': fixture('openai-ResponseInputItems.ts'),
      'src/resources/responses/responses.ts': fixture('openai-responses.ts'),
    };
    const { body } = await checkProject(files, { strict });
    for (const line of [135, 362]) {
      expect(body).toMatchObject({
        result: {
          'src/lib/responses/ResponseInputItems.ts': expect.not.arrayContaining([
            expect.objectContaining({ start: expect.objectContaining({ line }) }),
          ]),
        },
      });
    }
  }
);

test('checks assignments inside a defensive null check on a class member', async () => {
  const files = {
    'src/data/helper/createDimensions.ts': fixture('echarts-createDimensions.ts'),
    'src/data/SeriesDimensionDefine.ts': fixture('echarts-SeriesDimensionDefine.ts'),
  };
  const { body } = await checkProject(files, { strict: true });
  expect(body).toMatchObject({
    result: {
      'src/data/helper/createDimensions.ts': expect.arrayContaining([
        expect.objectContaining({ code: 'TS2322', start: expect.objectContaining({ line: 281 }) }),
      ]),
    },
  });
});

test.each([
  {
    file: 'group-message-exchanges.ts',
    files: () => ({ 'group-message-exchanges.ts': fixture('ai-group-message-exchanges.ts') }),
    line: 359,
    code: 'TS2722',
  },
  {
    file: 'format/codeframes.ts',
    files: () => ({ 'format/codeframes.ts': fixture('redocly-codeframes.ts'), 'walk.ts': fixture('redocly-walk.ts') }),
    line: 141,
    code: 'TS2322',
  },
  {
    file: 'bridge.ts',
    files: () => ({ 'bridge.ts': fixture('netlify-bridge.ts') }),
    line: 111,
    code: 'TS2345',
  },
])('narrows alternatives by their optional member in $file', async ({ file, files, line, code }) => {
  const { body } = await checkProject(files(), { strict: true });
  expect(body).toMatchObject({
    result: {
      [file]: expect.not.arrayContaining([expect.objectContaining({ code, start: expect.objectContaining({ line }) })]),
    },
  });
});

test('bounds narrowing work for nested aliases shared by intersection members', async () => {
  const aliases = Array.from({ length: 12 }, (_, i) => `type X${i + 1} = X${i} & X${i} & X${i} & X${i};`);
  const source = `type X0 = { k: 'a'; v: number };
${aliases.join('\n')}
export function f(x: X12) { if (x.k === 'a') return x.v; }
export function g(x: X12) { if (x.k) return x.v; }
export const wrong: string = 0;`;
  const { body } = await checkProject({ 'a.ts': source }, { strict: true });
  expect(body).toMatchObject({
    result: {
      'a.ts': expect.arrayContaining([
        expect.objectContaining({ code: 'TS2322', start: expect.objectContaining({ line: 16 }) }),
      ]),
    },
  });
});

test('allows string indexing on an object created with a dynamic string key', async () => {
  const { body } = await checkProject({ 'buildSearchParams.ts': fixture('payload-buildSearchParams.ts') });
  for (const member of lines('TS7053', 406, 422, 429)) {
    expect(body).toMatchObject({
      result: { 'buildSearchParams.ts': expect.not.arrayContaining([member]) },
    });
  }
});

test.each([
  ['vercel-detect-render.ts', 'TS2345', 65],
  ['vercel-detect-render.ts', 'TS18047', 72],
  ['vercel-lifecycle.ts', 'TS2339', 543],
] as const)('narrows the surviving branch in %s at %s on line %i', async (file, code, line) => {
  const { body } = await checkProject({ [file]: fixture(file) });
  expect(body).toMatchObject({
    result: { [file]: expect.not.arrayContaining(lines(code, line)) },
  });
});

test('checks each possible tag of an object returned from grouped switch cases', async () => {
  const file = 'internal/schema/representation.ts';
  const { body } = await checkProject({
    [file]: fixture('effect-smol-representation.ts'),
    'SchemaAST.ts': fixture('effect-smol-SchemaAST.ts'),
    'SchemaRepresentation.ts': fixture('effect-smol-SchemaRepresentation.ts'),
  });
  for (const member of lines('TS2322', 131, 146)) {
    expect(body).toMatchObject({ result: { [file]: expect.not.arrayContaining([member]) } });
  }
});

test('narrows all elements after every succeeds with a type predicate', async () => {
  const file = 'plugins/js/project-graph/affected/lock-file-changes.ts';
  const { body } = await checkProject({
    [file]: fixture('nx-lock-file-changes.ts'),
    'project-graph/file-utils.ts': fixture('nx-file-utils.ts'),
  });
  expect(body).toMatchObject({ result: { [file]: expect.not.arrayContaining(lines('TS2345', 130)) } });
});

test('narrows the optional receiver of a for-in source in its loop body', async () => {
  const { body } = await checkProject({ 'utils/package-json.ts': fixture('nx-package-json.ts') });
  expect(body).toMatchObject({
    result: { 'utils/package-json.ts': expect.not.arrayContaining(lines('TS18048', 296)) },
  });
});

test.each([true, false])(
  'follows a predicate on an optional receiver with declarations supplied = %s',
  async (supplied) => {
    const file = 'source/core/errors.ts';
    const files: Record<string, string> = { [file]: fixture('got-errors.ts') };
    if (supplied) {
      files['node_modules/@sindresorhus/is/index.d.ts'] = `
declare function detect(value: unknown): string;
declare function isString(value: unknown): value is string;
declare const is: typeof detect & { string: typeof isString };
export default is;`;
    }
    const { body } = await checkProject(files, { strict: true });
    for (const member of lines('TS18048', 120, 121, 122, 123)) {
      expect(body).toMatchObject({ result: { [file]: expect.not.arrayContaining([member]) } });
    }
  }
);

test('combines the nested exits of all continuing branches even before a logging call', async () => {
  const file = 'agentHostChangesetService.ts';
  const { body } = await checkProject({ [file]: fixture('vscode-agentHostChangesetService.ts') });
  for (const member of lines('TS2339', 1215, 1216)) {
    expect(body).toMatchObject({ result: { [file]: expect.not.arrayContaining([member]) } });
  }
});

test.each([
  ['tanstack-router-generator.ts', 1224],
  ['storybook-initiate.ts', 323],
] as const)('accepts either boolean discriminant in %s', async (file, line) => {
  const { body } = await checkProject({ [file]: fixture(file) });
  expect(body).toMatchObject({ result: { [file]: expect.not.arrayContaining(lines('TS2322', line)) } });
});

test('uses a guard on an optional indexed read for the same enum key', async () => {
  const file = 'agentMerge.ts';
  const { body } = await checkProject({ [file]: fixture('vscode-agentMerge.ts') });
  for (const member of lines('TS2339', 583, 590, 591, 592, 593, 594, 867, 875, 876, 877, 878, 879)) {
    expect(body).toMatchObject({ result: { [file]: expect.not.arrayContaining([member]) } });
  }
});

test('preserves a nullable reference across branches that both continue', async () => {
  const { body } = await checkProject({
    'NetworkManager.ts': fixture('puppeteer-NetworkManager.ts'),
    'HTTPRequest.ts': fixture('puppeteer-HTTPRequest.ts'),
  });
  expect(body).toMatchObject({
    result: { 'NetworkManager.ts': expect.not.arrayContaining(lines('TS18048', 839)) },
  });
});

test.each([
  {
    file: 'commands/analyze.ts',
    source: 'fluentui-analyze.ts',
    dependencies: { 'commands/shared.ts': 'fluentui-shared.ts', 'types.ts': 'fluentui-types.ts' },
    code: 'TS2339',
    at: [100],
  },
  {
    file: 'abstractSynchronizer.ts',
    source: 'vscode-abstractSynchronizer.ts',
    dependencies: { 'userDataSync.ts': 'vscode-userDataSync.ts' },
    code: 'TS2322',
    at: [316],
  },
  {
    file: 'browser/callStackView.ts',
    source: 'vscode-callStackView.ts',
    dependencies: { 'common/debug.ts': 'vscode-debug.ts', 'common/debugModel.ts': 'vscode-debugModel.ts' },
    code: 'TS2345',
    at: [91, 93],
  },
])('keeps the known members of narrowed alternatives in $file', async ({ file, source, dependencies, code, at }) => {
  const files: Record<string, string> = { [file]: fixture(source) };
  for (const [name, dependency] of Object.entries(dependencies)) files[name] = fixture(dependency);
  const { body } = await checkProject(files);
  for (const member of lines(code, ...at)) {
    expect(body).toMatchObject({ result: { [file]: expect.not.arrayContaining([member]) } });
  }
});

test.each([
  ['effect-Iterable-tests.ts', 'TS2349', [106, 400]],
  ['effect-inspector.ts', 'TS18048', [649]],
] as const)('retains valid reads after flattening duplicate alternatives in %s', async (file, code, at) => {
  const { body } = await checkProject({ [file]: fixture(file) });
  for (const member of lines(code, ...at)) {
    expect(body).toMatchObject({ result: { [file]: expect.not.arrayContaining([member]) } });
  }
});

test('keeps undefined alongside an unresolved type across compound guards', async () => {
  const file = 'reduceFieldsToOptions.tsx';
  const { body } = await checkProject({ [file]: fixture('payload-reduceFieldsToOptions.tsx') });
  expect(body).toMatchObject({ result: { [file]: expect.arrayContaining(lines('TS2322', 258)) } });
});

test('reports implicit any for unparenthesized arrow parameters and matches diagnostics after format', async () => {
  const source = fixture('immer-mapset.ts');
  const before = await checkProject({ 'mapset.ts': source });
  expect(before.body).toMatchObject({
    result: {
      'mapset.ts': expect.arrayContaining([
        expect.objectContaining({
          code: 'TS7006',
          message: "Parameter 'key' implicitly has type 'any'.",
          start: { line: 110, column: 23 },
        }),
      ]),
    },
  });
  const formattedCode = z.string().parse(await format('typescript', source));
  const after = await checkProject({ 'mapset.ts': formattedCode });
  const resultSchema = z.object({
    result: z.object({
      'mapset.ts': z.array(z.object({ code: z.string(), message: z.string() })),
    }),
  });
  const summary = (response: typeof before): string[] =>
    resultSchema.parse(response.body).result['mapset.ts'].map(({ code, message }) => `${code}: ${message}`);
  expect(summary(before)).toEqual(summary(after));
});

test('excludes all boolean cases and undefined from the default options branch', async () => {
  const file = 'no-misused-promises.ts';
  const { body } = await checkProject({ [file]: fixture('typescript-eslint-no-misused-promises.ts') });
  for (const line of [76, 77, 78, 79, 80, 81]) {
    expect(body).toMatchObject({
      result: {
        [file]: expect.not.arrayContaining([expect.objectContaining({ start: expect.objectContaining({ line }) })]),
      },
    });
  }
});
