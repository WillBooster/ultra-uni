import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

import { z } from 'zod';

import { hashDirectory } from './files.ts';
import { repositoryDirectory } from './workspace.ts';

const markerSchema = z.object({ commit: z.string(), content: z.string() });
const builtDirectories = ['dist', 'scripts'];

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
  fs.writeFileSync(markerFile(directory), `${JSON.stringify({ commit, content: hashBuild(directory) })}\n`);
  return commit;
}

function runGit(...args: string[]): string {
  return execFileSync('git', args, { cwd: repositoryDirectory, encoding: 'utf8' }).trim();
}

/** Returns the commit of a build that `buildCommit` made and nobody has changed since, or `undefined`. */
export function readBuildCommit(directory: string): string | undefined {
  const file = markerFile(directory);
  if (!fs.existsSync(file)) return undefined;
  const { commit, content } = markerSchema.parse(JSON.parse(fs.readFileSync(file, 'utf8')));
  return content === hashBuild(directory) ? commit : undefined;
}

function hashBuild(directory: string): string {
  return builtDirectories.map((name) => hashDirectory(path.join(directory, name))).join('-');
}

function markerFile(directory: string): string {
  return path.join(directory, 'bench-build.json');
}
