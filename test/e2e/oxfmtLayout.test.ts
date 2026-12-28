import { readFileSync } from 'node:fs';
import path from 'node:path';

import { expect, test } from 'vitest';
import { z } from 'zod';

import { call } from '../helpers/worker';

const languages = new Map([
  ['.js', 'javascript'],
  ['.ts', 'typescript'],
  ['.tsx', 'tsx'],
]);

test('keeps the blank line before a leading semicolon in the default profile', async () => {
  expect(await format('vitest-transformHead.ts', 'default')).toContain(`"index.md";

  (home`);
});

async function format(file: string, profile: string): Promise<string> {
  const source = readFileSync(path.join(import.meta.dirname, '../fixtures/oss', file), 'utf8');
  const { body } = await call('format', languages.get(path.extname(file)) ?? '', source, { profile });
  return z.object({ result: z.string() }).parse(body).result;
}
