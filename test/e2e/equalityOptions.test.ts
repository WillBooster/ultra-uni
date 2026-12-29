import { expect, test } from 'vitest';
import { z } from 'zod';

import { call, verifyFiles } from '../helpers/worker';

const source = `a == b;
a != null;
null === b;
typeof a == b;
1 == 2;
1 == "1";
1n == 2n;
a == undefined;`;

test.each([
  { eqeqeq: 'error', lines: [1, 2, 4, 5, 6, 7, 8] },
  { eqeqeq: ['error', 'always'], lines: [1, 2, 4, 5, 6, 7, 8] },
  { eqeqeq: ['error', 'smart'], lines: [1, 6, 8] },
  { eqeqeq: ['error', 'always', { null: 'ignore' }], lines: [1, 4, 5, 6, 7, 8] },
  { eqeqeq: ['error', 'always', { null: 'never' }], lines: [1, 3, 4, 5, 6, 7, 8] },
  { eqeqeq: ['off', 'smart'], lines: [] },
])('honors eqeqeq $eqeqeq', async ({ eqeqeq, lines }) => {
  const { body } = await call('lint', 'typescript', source, { rules: { eqeqeq } });
  const schema = z.object({ result: z.array(z.object({ rule: z.string(), start: z.object({ line: z.number() }) })) });
  const diagnostics = schema.parse(body).result.filter(({ rule }) => rule === 'eqeqeq');
  expect(diagnostics.map(({ start }) => start.line)).toEqual(lines);
});

test('keeps null comparisons in smart fixes and gates looser null checks behind unsafe', async () => {
  const input = 'export const ok = x !== null && x == y && y != null;';
  const smart = { rules: { eqeqeq: ['warning', 'smart'] } };
  expect(await call('lintAndFix', 'javascript', input, { ...smart, unsafe: true })).toMatchObject({
    body: { result: { code: 'export const ok = x !== null && x === y && y != null;', diagnostics: [] } },
  });
  const lint = { rules: { eqeqeq: ['error', 'always', { null: 'never' }] } };
  expect(await call('fix', 'javascript', input, lint)).toMatchObject({ body: { result: input } });
  expect(await verifyFiles({ 'mod.js': input }, { lint, fix: 'unsafe' })).toMatchObject({
    body: { result: { files: { 'mod.js': 'export const ok = x != null && x === y && y != null;' } } },
  });
});

test('rejects unsupported equality settings and options on other rules', async () => {
  for (const rules of [
    { eqeqeq: ['error', 'unknown'] },
    { eqeqeq: ['warning', 'smart', { null: 'ignore' }] },
    { eqeqeq: ['warning', 'always', { null: 'sometimes' }] },
    { 'no-debugger': ['error', 'smart'] },
  ]) {
    expect(await call('lint', 'javascript', source, { rules })).toMatchObject({ status: 400 });
  }
});
