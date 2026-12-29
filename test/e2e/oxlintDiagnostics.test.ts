import { expect, test } from 'vitest';
import { z } from 'zod';

import { call, verifyFiles } from '../helpers/worker';

test('converts mixed findings in caller order to oxlint JSON inside a Worker', async () => {
  const filename = 'app.ts';
  const source =
    "// é\r\n/*漢👋*/ debugger;\r\nexport const test: number = false;\r\nimport { load } from './lib.js';\r\nload();\r\n";
  const { body } = await verifyFiles(
    { [filename]: source, 'lib.ts': 'export const load = async () => 42;' },
    { project: {} }
  );
  const byFile = z.object({ [filename]: z.array(z.unknown()) });
  const { lint, types } = z.object({ result: z.object({ lint: byFile, types: byFile }) }).parse(body).result;
  const findings = [...types[filename], ...lint[filename]];
  expect(await call('oxlintDiagnostics', filename, source, findings)).toMatchObject({
    status: 200,
    body: {
      result: [
        { filename, code: 'typescript(TS2322)', severity: 'error', labels: [{ span: { line: 3, column: 14 } }] },
        {
          filename,
          code: 'eslint(no-debugger)',
          message: 'Remove the `debugger` statement',
          severity: 'warning',
          labels: [{ span: { line: 2, column: 13, offset: 19, length: 9 } }],
        },
        { filename, code: 'typescript(no-floating-promises)', labels: [{ span: { line: 5, column: 1, length: 6 } }] },
      ],
    },
  });
});

test('counts UTF-8 bytes across line breaks and accepts empty ranges at EOF', async () => {
  const start = { line: 1, column: 1 };
  const end = { line: 2, column: 3 };
  const finding = { rule: 'syntax-error', severity: 'error', message: 'Unexpected token', end };
  const { body } = await call('oxlintDiagnostics', 'input.js', 'あ\r\n👋', [
    { ...finding, start },
    { ...finding, start: end },
  ]);
  expect(body).toMatchObject({
    result: [
      { code: 'ultra-uni(syntax-error)', labels: [{ span: { offset: 0, length: 9, line: 1, column: 1 } }] },
      { code: 'ultra-uni(syntax-error)', labels: [{ span: { offset: 9, length: 0, line: 2, column: 5 } }] },
    ],
  });
});
