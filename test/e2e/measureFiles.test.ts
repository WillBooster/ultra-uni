import { expect, test } from 'vitest';
import { z } from 'zod';

import { call, measureExtendedFiles, measureFiles } from '../helpers/worker';

test('reports detailed results and matching lines together for recognized paths', async () => {
  const fn = 'export function load(x: number) {\n  if (x) return x + 1;\n  return 0;\n}\n';
  const files = { 'a.ts': fn, 'dir/b.ts': fn, 'empty.json': '{}', 'unknown.xyz': fn };
  const { body } = await measureFiles(files, { minTokens: 10 });
  expect(body).toMatchObject({
    result: {
      metrics: {
        'a.ts': { codeLineNumbers: [1, 2, 3, 4], functions: [{ name: 'load', parameterCount: 1 }] },
        'empty.json': { bytes: 2, lines: { code: 1 } },
      },
      clones: [{ redundantLines: 4, copies: [{ path: 'a.ts' }, { path: 'dir/b.ts' }] }],
    },
  });
  expect(body).not.toHaveProperty(['result', 'metrics', 'unknown.xyz']);
  const { body: single } = await call('measureDetailed', 'typescript', fn);
  const { result } = z.object({ result: z.unknown() }).parse(single);
  expect(body).toHaveProperty(['result', 'metrics', 'a.ts'], result);
});

test('rejects invalid clone settings even for an empty project', async () => {
  expect(await measureFiles({}, { minTokens: 0 })).toMatchObject({ status: 400 });
});

test('exposes the optional token and complexity breakdown in a Worker', async () => {
  const { body } = await call('measureExtended', 'javascript', 'function f(x){ if(x) return x; }');
  expect(body).toMatchObject({
    result: {
      functions: [{ cognitiveBlocks: [{ start: { column: 16 }, cognitiveComplexity: 1 }] }],
      functionExtras: [{ depDegree: 2, tokenStart: 0, halstead: { distinctOperands: 2 } }],
    },
  });
});

test('combines extended metrics with project clones in a Worker', async () => {
  const source = '/* 😀 */ function f(x){ if(x) return x; return 0; }';
  const files = { 'a.js': source, 'b.js': source, 'skip.unknown': source };
  const options = { minTokens: 10 };
  const single = await call('measureExtended', 'javascript', source);
  const detailed = await measureFiles(files, options);
  const { result } = z.object({ result: z.unknown() }).parse(single.body);
  const {
    result: { clones },
  } = z.object({ result: z.object({ clones: z.array(z.unknown()).nonempty() }) }).parse(detailed.body);
  expect(await measureExtendedFiles(files, options)).toEqual({
    status: 200,
    body: { result: { metrics: { 'a.js': result, 'b.js': result }, clones } },
  });
});
