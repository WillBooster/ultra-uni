import { spawnSync } from 'node:child_process';
import { linkSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, symlinkSync, writeFileSync } from 'node:fs';
import path from 'node:path';

import { afterEach, beforeEach, expect, test } from 'vitest';

const root = path.resolve(import.meta.dirname, '../..');
const cli = path.join(root, 'scripts/cli.mjs');
let cwd: string;

beforeEach(() => {
  cwd = mkdtempSync(path.join(root, '.tmp/cli-'));
});

afterEach(() => {
  rmSync(cwd, { recursive: true, force: true });
});

function run(args: string[], input = '', runtime = 'node'): { status: number | null; stdout: string; stderr: string } {
  const { status, stdout, stderr } = spawnSync(runtime, [cli, ...args], { cwd, input, encoding: 'utf8' });
  return { status, stdout, stderr };
}

test('checks and writes files once, honoring nested ignore patterns and skipping links', () => {
  mkdirSync(path.join(cwd, 'src'));
  mkdirSync(path.join(cwd, 'node_modules'));
  writeFileSync(path.join(cwd, '.gitignore'), '*.ts\n');
  writeFileSync(path.join(cwd, 'src/.gitignore'), '!keep.ts\n');
  const source = 'const x=1';
  for (const file of ['src/keep.ts', 'src/skip.ts', 'node_modules/dep.js', 'unknown.xyz']) {
    writeFileSync(path.join(cwd, file), source);
  }
  symlinkSync('unknown.xyz', path.join(cwd, 'link.js'));
  expect(run(['format', '.', 'src'])).toEqual({ status: 1, stdout: 'src/keep.ts\n', stderr: '' });
  expect(readFileSync(path.join(cwd, 'src/keep.ts'), 'utf8')).toBe(source);
  expect(run(['format', '--write'])).toEqual({ status: 0, stdout: 'src/keep.ts\n', stderr: '' });
  expect(run(['format', '--check'])).toEqual({ status: 0, stdout: '', stderr: '' });
  expect(readFileSync(path.join(cwd, 'src/keep.ts'), 'utf8')).toBe('const x = 1;\n');
  for (const file of ['src/skip.ts', 'node_modules/dep.js', 'unknown.xyz']) {
    expect(readFileSync(path.join(cwd, file), 'utf8')).toBe(source);
  }
});

test('a nested negation cannot reopen an ignored directory for a scoped write', () => {
  const project = path.join(cwd, 'project');
  mkdirSync(path.join(project, 'build/sub'), { recursive: true });
  writeFileSync(path.join(project, '.gitignore'), 'build/\n');
  writeFileSync(path.join(project, 'build/sub/.gitignore'), '!keep.ts\n');
  const file = path.join(project, 'build/sub/keep.ts');
  writeFileSync(file, 'let x=1');
  symlinkSync(project, path.join(cwd, 'alias'));
  const args = [cli, 'format', '--write', 'build', 'build/sub', path.join(cwd, 'alias/build/sub')];
  expect(spawnSync('node', args, { cwd: project }).status).toBe(2);
  expect(readFileSync(file, 'utf8')).toBe('let x=1');
  expect(run(['format', '--write', file]).status).toBe(0);
  expect(readFileSync(file, 'utf8')).toBe('let x = 1;\n');
});

test('a re-included directory still applies ancestor file exclusions below it', () => {
  mkdirSync(path.join(cwd, 'src/lib/deep'), { recursive: true });
  writeFileSync(path.join(cwd, '.gitignore'), 'lib/\n*.js\n');
  writeFileSync(path.join(cwd, 'src/.gitignore'), '!lib/\n');
  for (const name of ['app.ts', 'deep/app.ts', 'deep/ignored.js']) {
    writeFileSync(path.join(cwd, 'src/lib', name), 'let a=1');
  }
  for (const dir of ['.', 'src/lib']) {
    expect(run(['format', dir])).toEqual({ status: 1, stdout: 'src/lib/app.ts\nsrc/lib/deep/app.ts\n', stderr: '' });
  }
});

test('keeps parent directories for language detection when reporting relative paths', () => {
  const directory = path.join(cwd, '.vscode');
  mkdirSync(directory);
  writeFileSync(path.join(directory, 'settings.json'), '{\n// editor\n}\n');
  const result = spawnSync('node', [cli, 'lint', 'settings.json'], { cwd: directory, encoding: 'utf8' });
  expect(result).toMatchObject({ status: 0, stdout: '', stderr: '' });
});

test('workspace aliases preserve exclusions and file identity in overlapping selections', () => {
  const project = path.join(cwd, 'project');
  const alias = path.join(cwd, 'alias');
  mkdirSync(path.join(project, 'src'), { recursive: true });
  mkdirSync(path.join(project, 'node_modules'));
  symlinkSync(project, alias);
  symlinkSync(project, path.join(project, 'node_modules/self'));
  writeFileSync(path.join(project, 'src/app.js'), 'function f(){}');
  const skip = [cli, 'format', '--write', path.join(alias, 'node_modules/self/src')];
  expect(spawnSync('node', skip, { cwd: project }).status).toBe(2);
  const args = [cli, 'measure', path.join(alias, 'src'), path.join(alias, 'src/app.js')];
  const result = spawnSync('node', args, { cwd: project, encoding: 'utf8' });
  expect(JSON.parse(result.stdout)).toMatchObject({ functionCount: 1, ncss: 1 });
});

test('reports only remaining findings and never opts into unsafe edits through config', () => {
  const file = path.join(cwd, 'app.ts');
  writeFileSync(file, 'if (!!ready) debug();\nif (x == y) debug();\n');
  writeFileSync(path.join(cwd, 'rules.json'), JSON.stringify({ rules: { eqeqeq: 'error' }, unsafe: true }));
  const args = ['lint', '--config', 'rules.json', '--fix', '--json', 'app.ts'];
  const result = run(args);
  expect(result.status).toBe(1);
  expect(JSON.parse(result.stdout)).toMatchObject([
    { file: 'app.ts', rule: 'eqeqeq', severity: 'error', start: { line: 2 }, fix: 'unsafe' },
  ]);
  expect(readFileSync(file, 'utf8')).toBe('if (ready) debug();\nif (x == y) debug();\n');
  expect(run([...args, '--unsafe'])).toEqual({ status: 0, stdout: '[]\n', stderr: '' });
  expect(readFileSync(file, 'utf8')).toContain('x === y');
});

test.each(['node', 'bun'])('supports editor input and warning policy in %s', (runtime) => {
  const stdin = ['--stdin-filepath', 'app.js'];
  expect(run(['format', ...stdin], 'let x=1', runtime)).toEqual({ status: 0, stdout: 'let x = 1;\n', stderr: '' });
  expect(run(['lint', ...stdin], 'debugger;', runtime).status).toBe(0);
  expect(run(['lint', '--deny-warnings', ...stdin], 'debugger;', runtime)).toMatchObject({
    status: 1,
    stdout: expect.stringContaining('app.js:1:1 warning no-debugger'),
  });
});

test('sums counts and takes the deepest nesting across files', () => {
  writeFileSync(path.join(cwd, 'one.py'), 'def f(x):\n    if x: return 1\n');
  writeFileSync(path.join(cwd, 'two.py'), 'def g(x):\n    if x: return 2\n');
  const result = run(['measure', '.', 'two.py']);
  expect(result.status).toBe(0);
  expect(JSON.parse(result.stdout)).toEqual({
    functionCount: 2,
    cyclomaticComplexity: 6,
    cognitiveComplexity: 2,
    ncss: 6,
    maxNestingDepth: 1,
    directivesIgnored: [],
  });
});

test('writes preserve executable permissions and refuse to split hard links', () => {
  const file = path.join(cwd, 'app.js');
  writeFileSync(file, 'if (!!x) f();', { mode: 0o755 });
  expect(run(['format', '--write', file]).status).toBe(0);
  expect(statSync(file).mode & 0o100).toBe(0o100);
  const formatted = readFileSync(file, 'utf8');
  linkSync(file, path.join(cwd, 'other.js'));
  expect(run(['lint', '--fix', file]).status).toBe(2);
  expect(readFileSync(file, 'utf8')).toBe(formatted);
  expect(statSync(file).nlink).toBe(2);
});

test('keeps invalid input and does not emit partial totals', () => {
  const bytes = Buffer.from([0xff, 0xfe]);
  const file = path.join(cwd, 'invalid.ts');
  writeFileSync(file, bytes);
  writeFileSync(path.join(cwd, 'valid.ts'), 'let a=0');
  expect(run(['format', '--write'])).toMatchObject({ status: 2, stderr: expect.stringContaining('invalid.ts') });
  expect(readFileSync(file)).toEqual(bytes);
  expect(run(['measure'])).toMatchObject({ status: 2, stdout: '' });
  expect(run(['format', '--write', '--stdin-filepath', 'valid.ts']).status).toBe(2);
});
