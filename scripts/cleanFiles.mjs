import { createHash, randomUUID } from 'node:crypto';
import { lstatSync, mkdirSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import path from 'node:path';

export function cleanFiles(command, options) {
  const directory = path.resolve('.cache/ultra-uni');
  for (const dir of [path.dirname(directory), directory]) {
    mkdirSync(dir, { recursive: true });
    if (!lstatSync(dir).isDirectory()) throw new Error(`${dir}: Expected a cache directory`);
  }
  const settings = JSON.stringify([command, options]);
  const key = (name) => createHash('sha256').update(settings).update(name).digest('hex');
  const build = createHash('sha256')
    .update(readFileSync(new URL('../dist/ultra_uni_bg.wasm', import.meta.url)))
    .update(readFileSync(new URL('cli.mjs', import.meta.url)))
    .update(readFileSync(new URL(import.meta.url)))
    .digest('hex');
  const fingerprint = (id, language, source) =>
    createHash('sha256').update(build).update(id).update(language).update('\0').update(source).digest('hex');
  return {
    hit(name, language, source) {
      const id = key(name);
      const file = path.join(directory, id);
      const entry = lstatSync(file, { throwIfNoEntry: false });
      if (!entry) return false;
      if (!entry.isFile()) throw new Error(`${file}: Expected a regular cache file`);
      return readFileSync(file, 'utf8') === fingerprint(id, language, source);
    },
    record(name, language, source) {
      const id = key(name);
      const next = path.join(directory, randomUUID());
      writeFileSync(next, fingerprint(id, language, source), { flag: 'wx' });
      try {
        renameSync(next, path.join(directory, id));
      } finally {
        rmSync(next, { force: true });
      }
    },
  };
}
