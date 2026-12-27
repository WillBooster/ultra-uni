import crypto from 'node:crypto';
import { lstatSync, mkdirSync, readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';

export function cleanFiles(command, options) {
  const directory = path.resolve('.cache/ultra-uni');
  for (const dir of [path.dirname(directory), directory]) {
    mkdirSync(dir, { recursive: true });
    if (!lstatSync(dir).isDirectory()) throw new Error(`${dir}: Expected a cache directory`);
  }
  const file = path.join(directory, `${command}.sqlite`);
  const entries =
    withCache(
      file,
      (db) =>
        new Map(
          db
            .prepare('SELECT id, fingerprint FROM checks')
            .all()
            .map(({ id, fingerprint }) => [id, fingerprint])
        )
    ) ?? new Map();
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
      return entries.has(id) && entries.get(id) === fingerprint(id, language, source);
    },
    record(name, language, source) {
      const id = key(name);
      changes.set(id, fingerprint(id, language, source));
    },
    save() {
      if (changes.size > 0) saveCleanFiles(file, changes);
    },
  };
}

function digest(value) {
  return crypto.hash?.('sha256', value) ?? crypto.createHash('sha256').update(value).digest('hex');
}

function withCache(file, run) {
  const entry = lstatSync(file, { throwIfNoEntry: false });
  if (entry && !entry.isFile()) throw new Error(`${file}: Expected a regular cache file`);
  const { DatabaseSync } = createRequire(import.meta.url)('node:sqlite');
  const db = new DatabaseSync(file);
  try {
    db.exec(
      'PRAGMA trusted_schema=OFF; PRAGMA busy_timeout=2000; CREATE TABLE IF NOT EXISTS checks (id TEXT PRIMARY KEY, fingerprint TEXT NOT NULL) WITHOUT ROWID'
    );
    return run(db);
  } catch (error) {
    if (error.errcode !== 5 && error.code !== 'SQLITE_BUSY') throw error;
  } finally {
    db.close();
  }
}

function saveCleanFiles(file, changes) {
  withCache(file, (db) => {
    db.exec('BEGIN IMMEDIATE');
    const write = db.prepare('INSERT OR REPLACE INTO checks VALUES (?, ?)');
    for (const [id, value] of changes) write.run(id, value);
    db.exec('COMMIT');
  });
}
