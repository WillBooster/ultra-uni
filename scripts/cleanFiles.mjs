import crypto from 'node:crypto';
import { appendFileSync, closeSync, constants, fstatSync, lstatSync, mkdirSync, openSync, readFileSync } from 'node:fs';
import path from 'node:path';

export function cleanFiles(command) {
  const directory = path.resolve('.cache/ultra-uni');
  for (const dir of [path.dirname(directory), directory]) {
    mkdirSync(dir, { recursive: true });
    if (!lstatSync(dir).isDirectory()) throw new Error(`${dir}: Expected a cache directory`);
  }
  const file = path.join(directory, `${command}.jsonl`);
  const entries = readEntries(file);
  const changes = [];
  const build = crypto.createHash('sha256').update(readFileSync(new URL('../dist/ultra_uni_bg.wasm', import.meta.url)));
  for (const name of ['cleanFiles.mjs', 'fileTasks.mjs']) build.update(readFileSync(new URL(name, import.meta.url)));
  const tool = build.digest('hex');
  return {
    /** A file is clean if the digest of `prefix` and its contents equals `fingerprint`. */
    lookup(name, language, options) {
      const id = digest(JSON.stringify([command, options]) + name);
      return { id, prefix: `${tool}${id}${language}\0`, fingerprint: entries.get(id) };
    },
    record(id, fingerprint) {
      changes.push(JSON.stringify([id, fingerprint]));
    },
    save() {
      if (changes.length > 0) appendEntries(file, changes);
    },
  };
}

function readEntries(file) {
  const entries = new Map();
  const entry = lstatSync(file, { throwIfNoEntry: false });
  if (!entry) return entries;
  checkFile(entry, file);
  for (const line of readFileSync(file, 'utf8').split('\n')) {
    if (!line) continue;
    try {
      const pair = JSON.parse(line);
      if (Array.isArray(pair) && pair.length === 2) entries.set(pair[0], pair[1]);
    } catch {
      // An interrupted append can leave an incomplete record between batches.
    }
  }
  return entries;
}

function checkFile(entry, file) {
  if (!entry.isFile() || entry.nlink !== 1) throw new Error(`${file}: Expected a regular cache file with one link`);
}

export function digest(value) {
  return crypto.hash?.('sha256', value) ?? crypto.createHash('sha256').update(value).digest('hex');
}

function appendEntries(file, changes) {
  const flags = constants.O_WRONLY | constants.O_CREAT | constants.O_APPEND | constants.O_NOFOLLOW;
  const fd = openSync(file, flags, 0o600);
  try {
    checkFile(fstatSync(fd), file);
    // Separate this batch from any partial record left by an interrupted writer.
    appendFileSync(fd, '\n' + changes.join('\n') + '\n');
  } finally {
    closeSync(fd);
  }
}
