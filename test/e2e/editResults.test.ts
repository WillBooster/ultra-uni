import { expect, test } from 'vitest';
import { z } from 'zod';

import { call } from '../helpers/worker';

test.each([
  ['javascript', 'if (!!(!!ready)) debugger;  \n// oxlint-disable-next-line no-extra-boolean-cast\nif (!!x) f()'],
  ['typescript', 'const unused = 1;\nif (!!ready) run();\nif (x == y) debugger;'],
  ['tsx', 'export const view = <p id="a" id="b" />;'],
  ['javascript', 'if (!!ready) {'],
  ['python', 'def f():\n    pass   \n'],
  ['json', '{"broken":'],
])('reports the diagnostics of the returned %s code', async (language, source) => {
  for (const unsafe of [false, true]) {
    const options = { sourceType: 'module', rules: { eqeqeq: 'error', 'no-debugger': 'error' }, unsafe };
    const fixed = await call('fix', language, source, options);
    const code = z.object({ result: z.string() }).parse(fixed.body).result;
    const lint = await call('lint', language, code, options);
    const diagnostics = z.object({ result: z.array(z.unknown()) }).parse(lint.body).result;
    expect(await call('lintAndFix', language, source, options)).toEqual({
      status: 200,
      body: { result: { code, diagnostics } },
    });
  }
});

test.each([
  ['javascript', 'debugger;  \nif ('],
  ['cpp', '#if FLAG\nvoid run() {}\n'],
  ['json', '{"x":  '],
])('preserves rejected %s input and returns only syntax errors', async (language, code) => {
  const { status, body } = await call('formatWithDiagnostics', language, code);
  expect(status).toBe(200);
  const result = z
    .object({
      result: z.object({
        code: z.string(),
        diagnostics: z.array(z.object({ rule: z.literal('syntax-error') })).min(1),
      }),
    })
    .parse(body);
  expect(result.result.code).toBe(code);
});

test.each([
  ['LF', (code: string) => code],
  ['CRLF', (code: string) => code.replaceAll('\n', '\r\n')],
  ['a byte order mark', (code: string) => `\uFEFF${code}`],
])('locates a missing semicolon that only the formatter rejects with %s', async (_, convert) => {
  const code = convert('// あ\nvoid run(void) {\n  prepare(1);\n  start("あ")\n  return;\n}\n');
  expect(await call('lint', 'c', code)).toEqual({ status: 200, body: { result: [] } });
  const at = { line: 4, column: 13 };
  const diagnostics = [{ rule: 'syntax-error', severity: 'error', message: 'Missing ;', start: at, end: at }];
  expect(await call('formatWithDiagnostics', 'c', code)).toEqual({
    status: 200,
    body: { result: { code, diagnostics } },
  });
});

test('uses formatter acceptance and propagates operational errors', async () => {
  expect(await call('formatWithDiagnostics', 'json', '{x:1}')).toEqual({
    status: 200,
    body: { result: { code: '{\n  x: 1\n}\n', diagnostics: [] } },
  });
  expect(await call('formatWithDiagnostics', 'unknown', 'x')).toMatchObject({ status: 400 });
  expect(await call('lintAndFix', 'javascript', '', { rules: { invalid: 'off' } })).toMatchObject({ status: 400 });
});
