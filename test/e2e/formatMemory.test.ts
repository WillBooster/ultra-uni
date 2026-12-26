import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import path from 'node:path';

import { expect, test } from 'vitest';

test.each([
  ['typescript', 'vinext-shims.ts'],
  ['go', 'kubernetes-generated.pb.go'],
])('formats a large %s file within the Worker memory budget', { timeout: 30_000 }, (language, file) => {
  const input = readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss', file));
  const script = `
    import { readFileSync } from "node:fs";
    import { format, initSync } from "./dist/ultra_uni.js";
    const { memory } = initSync({ module: readFileSync("./dist/ultra_uni_bg.wasm") });
    format(process.argv[1], readFileSync(0, "utf8"));
    process.stdout.write(String(memory.buffer.byteLength));
  `;
  const bytes = execFileSync('node', ['--input-type=module', '--eval', script, language], { input, encoding: 'utf8' });
  expect(Number(bytes)).toBeLessThan(128 * 1024 * 1024);
});
