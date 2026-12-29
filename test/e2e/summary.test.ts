import path from 'node:path';

import { expect, test } from 'vitest';
import { z } from 'zod';

import { summarizeFiles as summarizeInWorker } from '../helpers/worker';

const { summarizeFiles } = z
  .object({ summarizeFiles: z.function({ input: [z.unknown()] }) })
  .parse(await import(path.resolve(import.meta.dirname, '..', '..', 'dist', 'node.js')));

test('counts each entry of a single-pass iterable, including repeated paths', () => {
  const files = [
    ['module.py', 'def f(x):\n    if x: return 1\n'],
    ['notes.unknown', 'if x: return 1'],
    ['module.py', 'def g(x):\n    if x: return 2\n'],
    ['README.md', '# Heading'],
  ];
  expect(summarizeFiles(files.values())).toEqual({
    functionCount: 2,
    cyclomaticComplexity: 6,
    cognitiveComplexity: 2,
    ncss: 6,
    maxNestingDepth: 1,
    directivesIgnored: [],
  });
});

test('keeps the input order of paths whose directives were ignored in a Worker', async () => {
  const conditional = '#if 1 / 0\nint f(int x) { if (x) return 1; return 0; }\n#endif\n';
  const sources = { 'z.c': conditional, 'x.ts': 'export const x = 1;', 'a.c': conditional };
  expect(await summarizeInWorker(sources)).toMatchObject({
    status: 200,
    body: { result: { functionCount: 2, cognitiveComplexity: 2, directivesIgnored: ['z.c', 'a.c'] } },
  });
});

test('rejects malformed entries instead of returning partial totals', () => {
  for (const entry of ['bad', ['bad.ts'], ['bad.ts', 1]]) {
    expect(() => summarizeFiles([['ok.py', 'pass'], entry])).toThrow(TypeError);
  }
});
