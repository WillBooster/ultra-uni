import { spawnSync } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

import { tasks } from '../tasks/index.ts';
import type { LoadedModule, Task } from './task.ts';
import { createOriginal } from './workspace.ts';

/** Runs the hidden check of a task in a process of its own, because the code it imports may hang or exit. */
export function checkWorkspace(root: string, task: Task, workspace: string): { passed: boolean; message: string } {
  const original = createOriginal(root, task);
  const token = randomBytes(8).toString('hex');
  const { stdout, stderr, error } = spawnSync(
    process.execPath,
    [import.meta.filename, task.id, workspace, original, token],
    { encoding: 'utf8', timeout: 60_000, env: { ...process.env, TZ: 'UTC' } }
  );
  const passed = stdout.includes(token);
  return { passed, message: passed ? '' : (error?.message ?? stderr).slice(0, 2000) };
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
    read: (file) => fs.readFileSync(path.join(workspace, file), 'utf8'),
  });
  console.log(token);
}
