import { readFileSync } from 'node:fs';

import { expect, test } from 'vitest';
import { z } from 'zod';

import { checkProject, projectDiagnostics } from '../helpers/worker';

const method = 'typescript/unbound-method';
const redundant = 'typescript/no-redundant-type-constituents';
const floating = 'typescript/no-floating-promises';
const awaiting = 'typescript/await-thenable';

test('checks promises across modules and respects per-rule levels and directives', async () => {
  const files = {
    'service.ts': 'export const load = async () => 42; export const read = () => 42;',
    'main.ts': `import { load, read } from './service.js'
export async function run() {
  load()
  await read()
  await load()
  // oxlint-disable-next-line typescript/no-floating-promises
  load()
  void load()
}`,
  };
  const { body } = await projectDiagnostics(files, { rules: { [floating]: 'error' } });
  expect(body).toMatchObject({
    result: {
      lint: {
        'service.ts': [],
        'main.ts': [
          { rule: floating, severity: 'error', start: { line: 3, column: 3 }, end: { line: 3, column: 9 } },
          { rule: awaiting, severity: 'warning', start: { line: 4, column: 9 }, end: { line: 4, column: 15 } },
        ],
      },
    },
  });
  const disabled = await projectDiagnostics(files, { rules: { [floating]: 'off', [awaiting]: 'off' } });
  expect(disabled.body).toMatchObject({ result: { lint: { 'main.ts': [] } } });
});

test('Cordis uses the method itself as a branded key', async () => {
  const source = readFileSync(new URL('../fixtures/oss/cordis-context.ts', import.meta.url), 'utf8');
  const { body } = await projectDiagnostics({ 'context.ts': source });
  for (const line of [62, 67]) {
    expect(body).toMatchObject({
      result: {
        lint: {
          'context.ts': expect.not.arrayContaining([
            expect.objectContaining({ rule: method, start: expect.objectContaining({ line }) }),
          ]),
        },
      },
    });
  }
});

test('checks method receivers across files without repeating ordinary lint rules', async () => {
  const files = {
    'service.ts': `export class Connection {
  send(text: string) { return this.prefix + text }
  prefix = '>'
  ready(this: void) { return true }
  disconnect = () => this.prefix
}`,
    'app.ts': `import { Connection } from './service.js'
const c = new Connection()
debugger
c.send('data')
const result: string = false
const callbacks = [c.send, c.ready, c.disconnect, c.send.bind(c)]
const { send: detached } = c
// eslint-disable-next-line @typescript-eslint/unbound-method
const ignored = c.send
`,
  };
  const { body } = await projectDiagnostics(files, { rules: { [method]: 'error' } });
  expect(body).toMatchObject({
    result: {
      types: { 'app.ts': [{ code: 'TS2322' }], 'service.ts': [] },
      lint: {
        'app.ts': [
          {
            rule: method,
            severity: 'error',
            start: { line: 6, column: 22 },
            end: { line: 6, column: 26 },
          },
          { rule: method, start: { line: 7, column: 9 } },
        ],
        'service.ts': [],
      },
    },
  });
  const disabled = await projectDiagnostics(files, { rules: { [method]: 'off' } });
  expect(disabled.body).toMatchObject({ result: { lint: { 'app.ts': [] } } });
});

test('JavaScript supplies methods to TSX while project warnings stay in TypeScript', async () => {
  const { body } = await projectDiagnostics({
    'tools.jsx': 'export class Tool { run() { return this } } const own = new Tool().run;',
    'ui.tsx': "import { Tool } from './tools.jsx';\nconst 𝑎 = new Tool().run;",
  });
  expect(body).toMatchObject({
    result: {
      lint: {
        'tools.jsx': [],
        'ui.tsx': [{ rule: method, start: { line: 2, column: 23 }, end: { line: 2, column: 26 } }],
      },
    },
  });
});

test('resolves type aliases and keeps distinct literal alternatives', async () => {
  const files = {
    'types.ts': 'export type Text = string',
    'app.ts': `import type { Text } from './types.js'
type Alternate = Text | 'abc'
type Restricted = number & 1
type Direction = -1 | 1
type Separators = '\\t' | ',' | ';'
type Unavailable = Missing | Text
`,
    'env.d.ts': 'declare type Input = string | any',
  };
  const options = { strict: false, moduleResolution: 'bundler' };
  const previous = await checkProject(files, options);
  const actual = await projectDiagnostics(files, options);
  expect(actual.body).toMatchObject({
    result: {
      lint: {
        'types.ts': [],
        'app.ts': [
          { rule: redundant, start: { line: 2 } },
          { rule: redundant, start: { line: 3 } },
        ],
        'env.d.ts': [{ rule: redundant, start: { line: 1 } }],
      },
    },
  });
  const types = z.record(z.string(), z.array(z.unknown()));
  const combined = z.object({ result: z.object({ types }) }).parse(actual.body);
  expect(previous.body).toEqual({ result: combined.result.types });
});

test('rejects unknown rule and project options', async () => {
  const files = { 'a.ts': 'export const a=1' };
  for (const options of [{ rules: { 'no-debugger': 'off' } }, { strictt: true }]) {
    const response = await projectDiagnostics(files, options);
    expect(response.status).toBe(400);
  }
});

test('shared intersections do not multiply the work of checking receivers', async () => {
  let source = 'type T0 = string\n';
  for (let depth = 1; depth <= 8; depth++) {
    const part = Array.from({ length: 4 }, () => `T${depth - 1}`).join(' & ');
    source += `type T${depth} = ${Array.from({ length: 4 }, () => `(${part})`).join(' & ')}\n`;
  }
  const { body } = await projectDiagnostics({
    'app.ts': `${source}declare const service: { value: T8; run(): void }
const copied = [service.value, service.run]`,
  });
  expect(body).toMatchObject({
    result: { lint: { 'app.ts': [{ rule: method, start: { line: 11 } }] } },
  });
});

test.each([false, true])(
  'allows detached Math functions with supplied standard declarations = %s',
  async (withLibrary) => {
    const source = readFileSync(new URL('../fixtures/oss/formatjs-bigdecimal-index.ts', import.meta.url), 'utf8');
    const { body } = await projectDiagnostics({
      ...(withLibrary
        ? {
            'lib.es5.d.ts': readFileSync(new URL('../fixtures/oss/typescript-es5.d.ts', import.meta.url), 'utf8'),
            'lib.es2015.core.d.ts': readFileSync(
              new URL('../fixtures/oss/typescript-es2015.core.d.ts', import.meta.url),
              'utf8'
            ),
          }
        : {}),
      'index.ts': source,
      'app.ts': `export const maximum = Math.max
export function local(Math: { min(): number }) { return Math.min }`,
    });
    expect(body).toMatchObject({
      result: {
        lint: {
          'index.ts': expect.not.arrayContaining([
            expect.objectContaining({ rule: method, start: expect.objectContaining({ line: 3 }) }),
          ]),
          'app.ts': [{ rule: method, start: { line: 2 } }],
        },
      },
    });
  }
);

test('resolves constrained receivers and respects shadowing of built-ins', async () => {
  const { body } = await projectDiagnostics({
    'domain.ts': "export type Mode = 'dev' | 'prod'; export interface Client { run(): void }",
    'main.ts': `import { type Client, type Mode } from './domain.js'
function create<T extends Client>(input: T) { return input.run }
type Loose = Mode | string
const print = console.log
const toString = Object.prototype.toString
function example(Object: { prototype: { toString: () => string } }) {
  return Object.prototype.toString
}
interface Console { log(): void }
function local(console: Console) { return console.log }
`,
  });
  expect(body).toMatchObject({
    result: {
      lint: {
        'main.ts': [
          { rule: method, start: { line: 2 } },
          { rule: redundant, start: { line: 3 } },
          { rule: method, start: { line: 5 } },
          { rule: method, start: { line: 10 } },
        ],
      },
    },
  });
});
