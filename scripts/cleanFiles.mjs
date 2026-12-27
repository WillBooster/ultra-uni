import crypto from 'node:crypto';
import { lstatSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmdirSync, rmSync, writeFileSync } from 'node:fs';
import path from 'node:path';

export function cleanFiles(command, options) {
  const directory = path.resolve('.cache/ultra-uni');
  for (const dir of [path.dirname(directory), directory]) {
    mkdirSync(dir, { recursive: true });
    if (!lstatSync(dir).isDirectory()) throw new Error(`${dir}: Expected a cache directory`);
  }
  const file = path.join(directory, `${command}.cache`);
  const entries = readCleanFiles(file);
  const changes = new Map();
  const settings = digest(JSON.stringify([command, options]));
  const key = (name) => digest(settings + name);
  const build = crypto
    .createHash('sha256')
    .update(readFileSync(new URL('../dist/ultra_uni_bg.wasm', import.meta.url)))
    .update(readFileSync(new URL('cli.mjs', import.meta.url)))
    .update(readFileSync(new URL(import.meta.url)))
    .digest('hex');
  const fingerprint = (id, language, source) => digest(build + id + language + '\0' + source);
  return {
    hit(name, language, source) {
      const id = key(name);
      return entries[id] !== undefined && entries[id] === fingerprint(id, language, source);
    },
    record(name, language, source) {
      const id = key(name);
      changes.set(id, fingerprint(id, language, source));
    },
    save() {
      if (changes.size > 0) saveCleanFiles(directory, file, changes);
    },
  };
}

function digest(value) {
  return crypto.hash?.('sha256', value) ?? crypto.createHash('sha256').update(value).digest('hex');
}

function saveCleanFiles(directory, file, changes) {
  const staging = mkdtempSync(path.join(directory, '.staging-'));
  const lock = file + '.lock';
  const next = path.join(staging, 'clean');
  try {
    if (!acquire(lock)) return;
    try {
      const current = readCleanFiles(file);
      for (const [key, value] of changes) current[key] = value;
      writeFileSync(next, JSON.stringify(current));
      renameSync(next, file);
    } finally {
      rmdirSync(lock);
    }
  } finally {
    rmSync(staging, { recursive: true, force: true });
  }
}

function acquire(lock) {
  const delay = new Int32Array(new SharedArrayBuffer(4));
  const deadline = performance.now() + 2000;
  while (performance.now() < deadline) {
    try {
      mkdirSync(lock);
      return true;
    } catch (error) {
      if (error.code !== 'EEXIST') throw error;
    }
    if (!clearAbandonedLock(lock)) Atomics.wait(delay, 0, 0, 10);
  }
  return false;
}

function clearAbandonedLock(lock) {
  const entry = lstatSync(lock, { throwIfNoEntry: false });
  if (!entry) return true;
  if (!entry.isDirectory()) throw new Error(`${lock}: Expected a cache lock directory`);
  if (Date.now() - entry.mtimeMs <= 60_000) return false;
  try {
    rmdirSync(lock);
  } catch (error) {
    if (error.code !== 'ENOENT') throw error;
  }
  return true;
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
