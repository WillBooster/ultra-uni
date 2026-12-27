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
  const entries = readCleanFiles(file);
  let changed = false;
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
      return entries[id] === fingerprint(id, language, source);
    },
    record(name, language, source) {
      const id = key(name);
      entries[id] = fingerprint(id, language, source);
      changed = true;
    },
    save() {
      if (changed) saveCleanFiles(directory, file, entries);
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
  if (!entry) return {};
  if (!entry.isFile()) throw new Error(`${file}: Expected a regular cache file`);
  const entries = JSON.parse(readFileSync(file, 'utf8'));
  if (!entries || typeof entries !== 'object' || Array.isArray(entries)) {
    throw new Error(`${file}: Invalid cache`);
  }
  return entries;
}
