import crypto from 'node:crypto';
import { appendFileSync, closeSync, constants, fstatSync, lstatSync, mkdirSync, openSync, readFileSync } from 'node:fs';
import path from 'node:path';

import { binaryPath } from '../dist/engine.js';

export function cleanFiles(command, options) {
  const directory = path.resolve('.cache/ultra-uni');
  for (const dir of [path.dirname(directory), directory]) {
    mkdirSync(dir, { recursive: true });
    if (!lstatSync(dir).isDirectory()) throw new Error(`${dir}: Expected a cache directory`);
  }
  const file = path.join(directory, `${command}.jsonl`);
  const entries = readEntries(file);
  const changes = [];
  const settings = digest(JSON.stringify([command, options]));
  const key = (name) => digest(settings + name);
  const build = crypto
    .createHash('sha256')
    .update(readFileSync(binaryPath))
    .update(readFileSync(new URL('cli.mjs', import.meta.url)))
    .update(readFileSync(new URL(import.meta.url)))
    .digest('hex');
  const fingerprint = (id, language, source) => digest(build + id + language + '\0' + source);
  return {
    hit(name, language, source) {
      const id = key(name);
      return entries.has(id) && entries.get(id) === fingerprint(id, language, source);
    },
    record(name, language, source) {
      const id = key(name);
      changes.push(JSON.stringify([id, fingerprint(id, language, source)]));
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

function digest(value) {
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
