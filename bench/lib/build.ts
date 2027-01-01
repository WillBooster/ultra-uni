import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

import { z } from 'zod';

import { repositoryDirectory } from './workspace.ts';

const markerSchema = z.object({ commit: z.string(), integrity: z.string() });
const packSchema = z.tuple([z.object({ filename: z.string(), integrity: z.string() })]);

interface Archive {
  file: string;
  integrity: string;
}

/** Builds ultra-uni from the files of a commit alone, and records the commit next to the result. */
export function buildCommit(revision: string, out: string): string {
  const commit = runGit('rev-parse', '--verify', `${revision}^{commit}`);
  const directory = path.resolve(out);
  if (fs.existsSync(directory)) throw new Error(`${directory} exists. Delete it or choose another --out directory.`);
  fs.mkdirSync(directory, { recursive: true });
  const archive = path.join(directory, 'source.tar');
  runGit('archive', `--output=${archive}`, commit);
  execFileSync('tar', ['-xf', archive, '-C', directory]);
  fs.rmSync(archive);
  // mise does not read the tool versions of a directory that nobody has trusted.
  const env = { ...process.env, MISE_TRUSTED_CONFIG_PATHS: directory };
  execFileSync('bun', ['install', '--frozen-lockfile', '--ignore-scripts'], { cwd: directory, env, stdio: 'inherit' });
  execFileSync('bun', ['run', 'build'], { cwd: directory, env, stdio: 'inherit' });
  const { file, integrity } = pack(directory, directory);
  fs.rmSync(file);
  fs.writeFileSync(markerFile(directory), `${JSON.stringify({ commit, integrity })}\n`);
  return commit;
}

function runGit(...args: string[]): string {
  return execFileSync('git', args, { cwd: repositoryDirectory, encoding: 'utf8' }).trim();
}

/** Returns the commit of a build that `buildCommit` made, or `undefined` if its package has changed since. */
export function readBuildCommit(directory: string, archive: Archive): string | undefined {
  const file = markerFile(directory);
  if (!fs.existsSync(file)) return undefined;
  const { commit, integrity } = markerSchema.parse(JSON.parse(fs.readFileSync(file, 'utf8')));
  return integrity === archive.integrity ? commit : undefined;
}

/** Writes the archive that npm would publish from `directory`. */
export function pack(directory: string, destination: string): Archive {
  fs.mkdirSync(destination, { recursive: true });
  const output = execFileSync(
    'npm',
    ['pack', '--json', '--ignore-scripts', '--pack-destination', destination, directory],
    { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }
  );
  const [{ filename, integrity }] = packSchema.parse(JSON.parse(output));
  return { file: path.join(destination, filename), integrity };
}

function markerFile(directory: string): string {
  return path.join(directory, 'bench-build.json');
}
