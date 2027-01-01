import { spawnSync, type SpawnSyncReturns } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

import { tasks } from '../tasks/index.ts';
import type { LoadedModule, Task } from './task.ts';
import { checkUsage } from './types.ts';
import { createOriginal, repositoryDirectory } from './workspace.ts';

/** Runs the hidden check of a task in a process of its own, because the code it imports may hang or exit. */
export function checkWorkspace(root: string, task: Task, workspace: string): { passed: boolean; message: string } {
  const original = createOriginal(root, task);
  const token = randomBytes(8).toString('hex');
  const { stdout, stderr, error } = runConfined([import.meta.filename, task.id, workspace, original, token], root, [
    workspace,
    original,
  ]);
  const passed = stdout.includes(token);
  return { passed, message: passed ? '' : (error?.message ?? stderr).slice(0, 2000) };
}

// Package managers can link a package from a cache in the home directory.
const packageDirectories = ['typescript6', 'zod'].map((name) =>
  fs.realpathSync(path.join(repositoryDirectory, 'node_modules', name))
);

/** Runs Bun without the network, writes, the environment, the home directory and the files in `root` but `readable`. */
export function runConfined(args: string[], root: string, readable: string[]): SpawnSyncReturns<string> {
  const profile = `(version 1)
(allow default)
(deny network*)
(deny file-write*)
(deny file-read-data ${subpaths([os.homedir(), root])})
(allow file-read-data ${subpaths([path.dirname(process.execPath), repositoryDirectory, ...packageDirectories, ...readable])})`;
  return spawnSync('/usr/bin/sandbox-exec', ['-p', profile, process.execPath, ...args], {
    encoding: 'utf8',
    timeout: 60_000,
    env: { TZ: 'UTC' },
  });
}

function subpaths(directories: string[]): string {
  return directories.map((directory) => `(subpath ${JSON.stringify(directory)})`).join(' ');
}

if (import.meta.main) {
  const [id, workspace, original, token] = process.argv.slice(2);
  const task = tasks.find((candidate) => candidate.id === id);
  if (!task || !workspace || !original) throw new Error('Usage: check.ts <task> <workspace> <original> <token>');
  const load = async (directory: string, file: string): Promise<LoadedModule> => {
    const loaded = (await import(pathToFileURL(path.join(directory, file)).href)) as LoadedModule;
    return task.moduleType === 'commonjs' ? loaded.default : loaded;
  };
  await task.check({
    load: (file) => load(workspace, file),
    loadOriginal: (file) => load(original, file),
    compile: (usage) => checkUsage(workspace, usage),
    read: (file) => fs.readFileSync(path.join(workspace, file), 'utf8'),
    readOriginal: (file) => fs.readFileSync(path.join(original, file), 'utf8'),
  });
  console.log(token);
}
