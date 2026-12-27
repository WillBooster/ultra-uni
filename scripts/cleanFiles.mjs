import { createHash } from 'node:crypto';
import { lstatSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import path from 'node:path';

export function cleanFiles(command, options) {
  const directory = path.resolve('.cache/ultra-uni');
  for (const dir of [path.dirname(directory), directory]) {
    mkdirSync(dir, { recursive: true });
    if (!lstatSync(dir).isDirectory()) throw new Error(`${dir}: Expected a cache directory`);
  }
  const file = path.join(directory, `${command}.cache`);
  const previous = readCleanFiles(file);
  const current = new Set();
  const build = createHash('sha256')
    .update(readFileSync(new URL('../dist/ultra_uni_bg.wasm', import.meta.url)))
    .update(readFileSync(new URL('cli.mjs', import.meta.url)))
    .update(readFileSync(new URL(import.meta.url)))
    .update(JSON.stringify([command, options]))
    .digest('hex');
  const key = (language, source) =>
    createHash('sha256').update(build).update(language).update('\0').update(source).digest('hex');
  return {
    hit(language, source) {
      const id = key(language, source);
      if (!previous.has(id) && !current.has(id)) return false;
      current.add(id);
      return true;
    },
    record(language, source) {
      current.add(key(language, source));
    },
    save() {
      if ([...current].every((id) => previous.has(id))) return;
      for (const id of current) previous.delete(id);
      const retained = [...previous].slice(-8192);
      saveCleanFiles(directory, file, [...retained, ...current]);
    },
  };
}

function saveCleanFiles(directory, file, current) {
  const staging = mkdtempSync(path.join(directory, '.staging-'));
  const next = path.join(staging, 'clean');
  try {
    writeFileSync(next, JSON.stringify(current));
    renameSync(next, file);
  } finally {
    rmSync(staging, { recursive: true, force: true });
  }
}

function readCleanFiles(file) {
  const entry = lstatSync(file, { throwIfNoEntry: false });
  if (!entry) return new Set();
  if (!entry.isFile()) throw new Error(`${file}: Expected a regular cache file`);
  const keys = JSON.parse(readFileSync(file, 'utf8'));
  if (!Array.isArray(keys)) throw new Error(`${file}: Invalid cache`);
  return new Set(keys);
}
