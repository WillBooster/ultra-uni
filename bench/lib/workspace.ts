import { execFileSync } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';

import { type Condition, runTool } from './condition.ts';
import { applyEdits, breakBracket, type Edit, type Task } from './task.ts';

export const benchDirectory = path.resolve(import.meta.dirname, '..');
export const repositoryDirectory = path.dirname(benchDirectory);
const sourceDirectory = path.join(benchDirectory, '3rd-party');

/** Git must not read the settings or the identity of the person who runs the benchmark. */
export const gitEnvironment = {
  GIT_CONFIG_GLOBAL: '/dev/null',
  GIT_CONFIG_SYSTEM: '/dev/null',
  GIT_AUTHOR_NAME: 'dev',
  GIT_AUTHOR_EMAIL: 'dev@example.com',
  GIT_COMMITTER_NAME: 'dev',
  GIT_COMMITTER_EMAIL: 'dev@example.com',
};

/**
 * Creates the project in which a session starts, as one that has used the tools of the condition from the beginning:
 * they are installed, and its files have their format. With a solution, creates the state in which a session should end.
 */
export function createWorkspace(root: string, task: Task, condition: Condition, solution?: Edit[]): string {
  const directory = createDirectory(root);
  fs.cpSync(path.join(condition.toolchain, 'node_modules'), path.join(directory, 'node_modules'), {
    recursive: true,
    verbatimSymlinks: true,
    mode: fs.constants.COPYFILE_FICLONE,
  });
  const installed = fs.readFileSync(path.join(condition.toolchain, 'package.json'), 'utf8');
  const { dependencies } = JSON.parse(installed) as { dependencies: Record<string, string> };
  const devDependencies = Object.fromEntries(Object.keys(dependencies).map((name) => [name, '*']));
  const manifest = { name: 'project', private: true, type: task.moduleType, devDependencies };
  fs.writeFileSync(path.join(directory, 'package.json'), `${JSON.stringify(manifest, undefined, 2)}\n`);
  fs.writeFileSync(path.join(directory, '.gitignore'), 'node_modules/\n');
  for (const [file, text] of Object.entries(condition.configuration)) {
    fs.writeFileSync(path.join(directory, file), text);
  }
  writeSources(directory, task, [...(task.cleanup ?? []), ...(task.seed ?? []), ...(solution ?? [])]);
  const { status, output } = runTool(condition.format, directory);
  if (status !== 0) throw new Error(`${condition.name} cannot format the files of ${task.id}:\n${output}`);
  if (!solution && task.breakage) {
    const file = path.join(directory, task.breakage.file);
    fs.writeFileSync(file, breakBracket(fs.readFileSync(file, 'utf8'), task.breakage));
  }
  const git = (...args: string[]) =>
    execFileSync('git', args, { cwd: directory, env: { ...process.env, ...gitEnvironment }, stdio: 'ignore' });
  git('init', '--initial-branch=main');
  git('add', '--all');
  git('commit', '--message=Initial commit');
  return directory;
}

/** Writes the files of a task as their repositories published them. */
export function createOriginal(root: string, task: Task): string {
  const directory = createDirectory(root);
  fs.writeFileSync(path.join(directory, 'package.json'), `{ "type": "${task.moduleType}" }\n`);
  writeSources(directory, task);
  return directory;
}

// The path is part of the agent's prompt, so it must not name the task or the condition.
function createDirectory(root: string): string {
  const name = randomBytes(3).toString('hex');
  if (fs.existsSync(path.join(root, name))) return createDirectory(root);
  const directory = path.join(root, name, 'project');
  fs.mkdirSync(path.dirname(directory));
  fs.mkdirSync(directory);
  fs.mkdirSync(path.join(directory, '..', 't'));
  return directory;
}

function writeSources(directory: string, task: Task, edits: Edit[] = []): void {
  const contents = Object.fromEntries(
    Object.entries(task.files).map(([file, source]) => [
      file,
      fs.readFileSync(path.join(sourceDirectory, source), 'utf8'),
    ])
  );
  applyEdits(contents, edits);
  for (const [file, text] of Object.entries(contents)) {
    const target = path.join(directory, file);
    fs.mkdirSync(path.dirname(target), { recursive: true });
    fs.writeFileSync(target, text);
  }
}
