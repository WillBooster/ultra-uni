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

test('checks only explicit regular files and refuses implicit edits', () => {
  const file = path.join(cwd, 'app.ts');
  writeFileSync(file, 'let x=1');
  symlinkSync(file, path.join(cwd, 'link.ts'));
  for (const args of [[], ['.'], ['link.ts']]) {
    expect(run(['format', '--write', ...args]).status).toBe(2);
  }
  expect(run(['format', file, 'app.ts'])).toEqual({ status: 1, stdout: 'app.ts\n', stderr: '' });
  expect(readFileSync(file, 'utf8')).toBe('let x=1');
  expect(run(['format', '--write', file]).status).toBe(0);
  expect(run(['format', '--check', file]).status).toBe(0);
});

test('keeps parent directories for language detection when reporting relative paths', () => {
  const directory = path.join(cwd, '.vscode');
  mkdirSync(directory);
  writeFileSync(path.join(directory, 'settings.json'), '{\n// editor\n}\n');
  const result = spawnSync('node', [cli, 'lint', 'settings.json'], { cwd: directory, encoding: 'utf8' });
  expect(result).toMatchObject({ status: 0, stdout: '', stderr: '' });
  const rush = path.join(cwd, 'common/config');
  mkdirSync(rush, { recursive: true });
  symlinkSync(cwd, path.join(rush, 'rush'));
  writeFileSync(path.join(cwd, 'tool.json'), '{\n// shared\n}\n');
  const direct = run(['lint', 'tool.json']);
  expect(direct.status).toBe(1);
  expect(run(['lint', 'common/config/rush/tool.json'])).toEqual(direct);
  expect(run(['lint', 'common/config/rush/tool.json', 'tool.json'])).toEqual(direct);
  expect(run(['lint', '--stdin-filepath', 'common/config/rush/tool.json'], '{\n// shared\n}\n').status).toBe(0);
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
  const result = run(['measure', 'one.py', 'two.py', './two.py']);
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
  expect(run(['format', '--write', file])).toMatchObject({ status: 2, stderr: expect.stringContaining('invalid.ts') });
  expect(readFileSync(file)).toEqual(bytes);
  expect(run(['measure', file, 'valid.ts'])).toMatchObject({ status: 2, stdout: '' });
  expect(run(['format', '--write', '--stdin-filepath', 'valid.ts']).status).toBe(2);
});
