import { expect, test } from 'vitest';

import { call, checkProject } from '../helpers/worker';

const overBudget = { status: 400, body: { error: 'Worker memory budget exceeded' } };

// These large inputs need a fresh Worker. An earlier test that filled its
// Wasm pages could leave too little room for even the sparse controls.
test('the Worker reserves UTF-16 inputs alongside the pages it retains', { timeout: 60_000 }, async () => {
  const ascii = ('\uFEFF' + 'x'.repeat(44_000_000)).slice(1);
  expect(await call('measure', 'text', ascii)).toEqual(overBudget);
  const css = `.a{background:url(data:image/png;base64,${'A'.repeat(17_000_000)})}`;
  expect(await call('measure', 'css', css)).toMatchObject({ status: 200, body: { result: { lines: { code: 1 } } } });
  const rows = '1 \n'.repeat(4_200_000);
  expect(await call('lint', 'text', rows, { rules: { 'trailing-whitespace': 'off' } })).toEqual({
    status: 200,
    body: { result: [] },
  });
  const fields = `{${'field\n'.repeat(2_000_000)}}`;
  expect(await call('measure', 'graphql', `{field} #${'x'.repeat(fields.length)}`)).toMatchObject({
    status: 200,
    body: { result: { lines: { code: 1 } } },
  });
  expect(await call('format', 'css', css)).toEqual(overBudget);
  expect(await call('lint', 'text', rows)).toEqual(overBudget);
  expect(await call('measure', 'graphql', fields)).toEqual(overBudget);
  expect(await call('format', 'text', '\uFEFF' + 'x'.repeat(33_000_000))).toEqual(overBudget);
  expect(await call('format', 'text', 'next')).toEqual({ status: 200, body: { result: 'next\n' } });
});

test('the Worker budgets project paths and contents and can check the next project', { timeout: 30_000 }, async () => {
  const name = 'x'.repeat(8_000_000) + '.ts';
  const source = ' '.repeat(36_500_000);
  expect(await checkProject({ [name]: source })).toEqual(overBudget);
  expect(await checkProject({ 'app.ts': 'const s: string = 1' })).toMatchObject({
    status: 200,
    body: { result: { 'app.ts': [{ code: 'TS2322' }] } },
  });
});
