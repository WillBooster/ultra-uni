import { readFileSync } from 'node:fs';
import path from 'node:path';

import { expect, test } from 'vitest';
import { z } from 'zod';

import { call } from '../helpers/worker';

const profile = { profile: 'oxfmt' };

test.each([
  {
    language: 'tsx',
    source: `"use strict"
import z from "./z"
import a from "./a"
const options={"name":"package","http-header":"won't change","quote":'Say "hello"'}
const msg = {
label: "open"
}
type Flag = {
key: string
}
const rows = [{key:"a",text:"one"},{key:"b",text:"two"}]
const view = <Row label='open' value={"test"} />
const id = <T,>(x:T)=>x
const result = await enabled() ? local ?? fallback : "disabled"`,
    code: `'use strict';
import z from './z';
import a from './a';
const options = { name: 'package', 'http-header': "won't change", quote: 'Say "hello"' };
const msg = {
  label: 'open',
};
type Flag = {
  key: string;
};
const rows = [
  { key: 'a', text: 'one' },
  { key: 'b', text: 'two' },
];
const view = <Row label="open" value={'test'} />;
const id = <T,>(x: T) => x;
const result = (await enabled()) ? (local ?? fallback) : 'disabled';
`,
  },
  {
    language: 'typescript',
    source: `function work(firstParameterLongEnoughToForceTheParametersToBreak:string,secondParameterLongEnoughToForceTheParametersToBreak:string){
use(firstParameterLongEnoughToForceTheParametersToBreak,secondParameterLongEnoughToForceTheParametersToBreak,"third")
}`,
    code: `function work(
  firstParameterLongEnoughToForceTheParametersToBreak: string,
  secondParameterLongEnoughToForceTheParametersToBreak: string
) {
  use(
    firstParameterLongEnoughToForceTheParametersToBreak,
    secondParameterLongEnoughToForceTheParametersToBreak,
    'third'
  );
}
`,
  },
  {
    language: 'javascript',
    source: `show("${'x'.repeat(110)}")`,
    code: `show('${'x'.repeat(110)}');\n`,
  },
  {
    language: 'javascript',
    source: `const role = isOwner ? "repository owner" : isAdmin ? "organization administrator" : isMember ? "member" : "anonymous user"`,
    code: `const role = isOwner
  ? 'repository owner'
  : isAdmin
    ? 'organization administrator'
    : isMember
      ? 'member'
      : 'anonymous user';
`,
  },
  {
    language: 'javascript',
    source: `const names = {
"a²": 1, "名前": 2, "Ⓐ": 3, "名前・": 4}`,
    code: `const names = {
  'a²': 1,
  名前: 2,
  'Ⓐ': 3,
  '名前・': 4,
};
`,
  },
  { language: 'json', source: '{"key":"value"}', code: '{\n  "key": "value"\n}\n' },
])('applies the oxfmt profile consistently to $language', async ({ language, source, code }) => {
  expect(await call('format', language, source, profile)).toEqual({ status: 200, body: { result: code } });
  expect(await call('formatWithDiagnostics', language, code, profile)).toEqual({
    status: 200,
    body: { result: { code, diagnostics: [] } },
  });
});

test('uses the default profile unless selected and rejects unknown options even for malformed input', async () => {
  const source = 'const x="value"';
  expect(await call('format', 'javascript', source, { profile: 'default' })).toEqual(
    await call('format', 'javascript', source)
  );
  for (const options of [{ profile: 'unknown' }, { singleQuote: true }]) {
    expect(await call('formatWithDiagnostics', 'typescript', 'const x =', options)).toMatchObject({ status: 400 });
  }
});

test('formats deeply nested logical operands without exhausting the Wasm stack', async () => {
  const source = `let x=${'a&&('.repeat(5000)}b${')'.repeat(5000)};`;
  expect(await call('format', 'javascript', source, profile)).toMatchObject({ status: 200 });
});

test('formats a long return union without exhausting the Wasm stack', async () => {
  const source = `declare function f(x: number): ${'A|'.repeat(10_000)}B;`;
  expect(await call('format', 'typescript', source, profile)).toMatchObject({ status: 200 });
});

test('keeps parameters stable after wrapping an object return type', async () => {
  const source = readFileSync(path.join(import.meta.dirname, '../fixtures/oss/vscode-markdownRenderer.ts'), 'utf8');
  const first = await call('format', 'typescript', source, profile);
  const { result } = z.object({ result: z.string() }).parse(first.body);
  expect(await call('format', 'typescript', result, profile)).toEqual(first);
});
