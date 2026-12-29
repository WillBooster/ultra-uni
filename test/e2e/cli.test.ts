import { spawnSync } from 'node:child_process';
import {
  existsSync,
  linkSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  renameSync,
  rmSync,
  statSync,
  symlinkSync,
  writeFileSync,
} from 'node:fs';
import path from 'node:path';

import { afterEach, beforeEach, expect, test } from 'vitest';

import { rulesByCategory } from '../../scripts/lintRules.mjs';

const root = path.resolve(import.meta.dirname, '../..');
const cli = path.join(root, 'scripts/cli.mjs');
let cwd: string;

beforeEach(() => {
  cwd = mkdtempSync(path.join(root, '.tmp/cli-'));
  mkdirSync(path.join(cwd, '.git'));
});

afterEach(() => {
  rmSync(cwd, { recursive: true, force: true });
});

function run(
  args: string[],
  input = '',
  runtime = 'node',
  directory = '.'
): { status: number | null; stdout: string; stderr: string } {
  const options = { cwd: path.join(cwd, directory), input, encoding: 'utf8', timeout: 60_000 } as const;
  const { status, stdout, stderr } = spawnSync(runtime, [cli, ...args], options);
  return { status, stdout, stderr };
}

/** Writes a file of the project with its directories, a value other than text as JSON. */
function write(name: string, value: unknown): void {
  mkdirSync(path.dirname(path.join(cwd, name)), { recursive: true });
  writeFileSync(path.join(cwd, name), typeof value === 'string' ? value : JSON.stringify(value));
}

test('requires an explicit selection and refuses symlink arguments', () => {
  const file = path.join(cwd, 'app.ts');
  writeFileSync(file, 'let x=1');
  symlinkSync(file, path.join(cwd, 'link.ts'));
  symlinkSync(cwd, path.join(cwd, 'link'));
  expect(run(['format', '--write', '--no-error-on-unmatched-pattern', '--'])).toEqual({
    status: 0,
    stdout: '',
    stderr: '',
  });
  for (const args of [[], ['link.ts'], ['link/'], ['app.ts/'], ['app.ts//']]) {
    expect(run(['format', '--write', ...args]).status).toBe(2);
  }
  expect(run(['format', file, 'app.ts'])).toEqual({ status: 1, stdout: 'app.ts\n', stderr: '' });
  expect(readFileSync(file, 'utf8')).toBe('let x=1');
  expect(run(['format', '--write', file]).status).toBe(0);
  expect(run(['format', '--check', file]).status).toBe(0);
});

test('skips named paths that a hook lists but cannot check and reports unreadable files without stopping', () => {
  writeFileSync(path.join(cwd, 'app.ts'), 'let x=1');
  writeFileSync(path.join(cwd, 'settings.toml'), 'x = 1');
  writeFileSync(path.join(cwd, 'nul.ts'), 'let x=1\0');
  symlinkSync('app.ts', path.join(cwd, 'link.ts'));
  symlinkSync('cycle', path.join(cwd, 'cycle'));
  const paths = ['gone.ts', 'app.ts/gone.ts', 'settings.toml', 'link.ts', 'cycle/gone.ts'];
  const stderr =
    'Skipped: gone.ts (not found), app.ts/gone.ts (not found), settings.toml (unsupported file type), link.ts (symbolic link), cycle/gone.ts (symbolic link)\n';
  expect(run(['format', ...paths, 'app.ts'])).toEqual({ status: 1, stdout: 'app.ts\n', stderr });
  expect(run(['format', ...paths]).status).toBe(2);
  expect(run(['format', '--no-error-on-unmatched-pattern', ...paths])).toEqual({ status: 0, stdout: '', stderr });
  expect(run(['format', '--write', 'app.ts', 'nul.ts'])).toEqual({
    status: 2,
    stdout: 'app.ts\n',
    stderr: 'nul.ts: Unexpected NUL byte\n',
  });
  expect(readFileSync(path.join(cwd, 'app.ts'), 'utf8')).toBe('let x = 1;\n');
});

test('leaves a file alone that a deleted path reaches through a new directory link', () => {
  mkdirSync(path.join(cwd, 'target/src'), { recursive: true });
  for (const name of ['target/app.ts', 'target/src/app.ts']) writeFileSync(path.join(cwd, name), 'let x=1');
  symlinkSync('target', path.join(cwd, 'old'));
  const paths = ['old/app.ts', 'old/src/app.ts', path.join(cwd, 'old/app.ts')];
  expect(run(['format', '--write', '--no-error-on-unmatched-pattern', '--', ...paths])).toEqual({
    status: 0,
    stdout: '',
    stderr: `Skipped: ${paths.map((name) => `${name} (symbolic link)`).join(', ')}\n`,
  });
  expect(readFileSync(path.join(cwd, 'target/app.ts'), 'utf8')).toBe('let x=1');
});

test('leaves a submodule alone whose recorded commit changed but checks another nested repository', () => {
  rmSync(path.join(cwd, '.git'), { recursive: true });
  const git = (...args: string[]): void => {
    expect(spawnSync('git', args, { cwd }).status).toBe(0);
  };
  git('init', '-q', '--object-format=sha1');
  for (const name of ['third', 'clone']) {
    git('init', '-q', name);
    writeFileSync(path.join(cwd, name, 'app.ts'), 'let x=1');
  }
  git('update-index', '--add', '--cacheinfo', `160000,${'1'.repeat(40)},third`);
  expect(run(['format', 'third', 'clone'])).toEqual({
    status: 1,
    stdout: 'clone/app.ts\n',
    stderr: 'Skipped: third (submodule)\n',
  });
});

test('checks the named files beside links, pipes and lock files that it leaves alone', () => {
  for (const name of ['a.ts', 'external/first/app.ts', 'external/second/sub/b.ts', 'external/second/app.ts']) {
    write(name, 'let x=1');
  }
  write('rules', 'a.ts\n');
  const locks = ['pnpm-lock.yaml', 'package-lock.json', 'composer.lock', 'Pipfile.lock', 'bun.lock'];
  for (const name of locks) write(name, '{ "a": 1 }');
  mkdirSync(path.join(cwd, 'project/.git'), { recursive: true });
  symlinkSync('../rules', path.join(cwd, 'project/.prettierignore'));
  symlinkSync('../external/first', path.join(cwd, 'project/outside'));
  symlinkSync('../second', path.join(cwd, 'external/first/hop'));
  // The target of this link leads through another link.
  symlinkSync('../external/first/hop/sub', path.join(cwd, 'project/inner'));
  write('project/a.ts', 'let x=1');
  const links = ['outside/hop/sub/../app.ts', 'inner/../app.ts'];
  const paths = [...locks.map((name) => `../${name}`), ...links, 'a.ts'];
  expect(run(['format', ...paths], '', 'node', 'project')).toEqual({
    status: 1,
    stdout: 'a.ts\n',
    stderr: `Skipped: ${[
      ...locks.map((name) => `../${name} (lock file)`),
      ...links.map((name) => `${name} (symbolic link)`),
      '.prettierignore (symbolic link, so its patterns do not apply)',
    ].join(', ')}\n`,
  });
  expect(run(['format', '.'], '', 'node', 'project').status).toBe(2);
});

test.skipIf(process.platform === 'win32')('skips a pipe that has replaced a changed file', () => {
  expect(spawnSync('mkfifo', [path.join(cwd, 'pipe.ts')]).status).toBe(0);
  write('app.ts', 'let x=1');
  expect(run(['format', 'pipe.ts', 'app.ts'])).toEqual({
    status: 1,
    stdout: 'app.ts\n',
    stderr: 'Skipped: pipe.ts (unsupported file type)\n',
  });
});

test('named files respect the ignore files of tools but not those of Git', () => {
  mkdirSync(path.join(cwd, 'gen'));
  for (const name of ['gen/a.ts', 'b.ts', 'c.ts']) writeFileSync(path.join(cwd, name), 'let x=1');
  writeFileSync(path.join(cwd, '.prettierignore'), 'gen/\n');
  writeFileSync(path.join(cwd, '.ultra-uniignore'), 'b.ts\n');
  writeFileSync(path.join(cwd, '.gitignore'), 'c.ts\n');
  expect(run(['format', '--write', 'gen/a.ts', 'b.ts', 'c.ts'])).toEqual({ status: 0, stdout: 'c.ts\n', stderr: '' });
});

test('skips a path that stays in a linked directory after a parent step', () => {
  write('target/sub/file.ts', '');
  write('target/app.ts', 'let x=1');
  write('app.ts', 'let x=1');
  symlinkSync('target', path.join(cwd, 'old'));
  expect(run(['format', 'old/sub/../app.ts', 'old/../app.ts'])).toEqual({
    status: 1,
    stdout: 'app.ts\n',
    stderr: 'Skipped: old/sub/../app.ts (symbolic link)\n',
  });
});

test('resolves a parent link before traversing up to its sibling', () => {
  mkdirSync(path.join(cwd, 'packages/app'), { recursive: true });
  mkdirSync(path.join(cwd, 'packages/shared'));
  writeFileSync(path.join(cwd, 'packages/shared/example.ts'), 'let x=1');
  symlinkSync('packages/app', path.join(cwd, 'app'));
  expect(run(['format', '--check', 'app/../shared/'])).toEqual({
    status: 1,
    stdout: 'packages/shared/example.ts\n',
    stderr: '',
  });
});

test('formats only supported source files and leaves ignored, generated and linked files untouched', () => {
  const skipped = [
    'node_modules/pkg/index.ts',
    'dist/index.ts',
    '.git/hooks/check.ts',
    'submodule/index.ts',
    'nested/index.ts',
    'test/fixtures/index.ts',
    'package-lock.json',
    'app.generated.ts',
    'library/vendor.ts',
    'library/ignored.ts',
    'library/manual.ts',
    'notes.bin',
  ];
  for (const name of [...skipped, 'library/main.ts', 'library/keep.generated.ts', 'app.ts']) {
    const file = path.join(cwd, name);
    mkdirSync(path.dirname(file), { recursive: true });
    writeFileSync(file, 'let x=1');
  }
  writeFileSync(path.join(cwd, '.gitignore'), '*.generated.ts\n/library/vendor.ts\n');
  writeFileSync(path.join(cwd, 'submodule/.git'), 'gitdir: ../.git/modules/submodule\n');
  mkdirSync(path.join(cwd, 'nested/.git'));
  writeFileSync(path.join(cwd, 'library/.gitignore'), '!keep.generated.ts\n/ignored.ts\n');
  writeFileSync(path.join(cwd, 'library/.prettierignore'), 'manual.ts\n');
  symlinkSync('dist', path.join(cwd, 'output'));
  symlinkSync('library/vendor.ts', path.join(cwd, 'alias.ts'));
  expect(run(['format', '--check', 'library'])).toEqual({
    status: 1,
    stdout: 'library/keep.generated.ts\nlibrary/main.ts\n',
    stderr: '',
  });
  expect(run(['format', '--write', 'library', '.', './app.ts'])).toEqual({
    status: 0,
    stdout: 'app.ts\nlibrary/keep.generated.ts\nlibrary/main.ts\n',
    stderr: '',
  });
  for (const name of skipped) expect(readFileSync(path.join(cwd, name), 'utf8')).toBe('let x=1');
  expect(run(['format', '--check', '.']).status).toBe(0);
});

test('selects source directories sharing common build output names', () => {
  for (const dir of ['build', 'target', 'Vendor', 'coverage', 'dist', 'lib/vendor']) {
    mkdirSync(path.join(cwd, 'src', dir), { recursive: true });
    writeFileSync(path.join(cwd, 'src', dir, 'file.ts'), 'let x=1');
  }
  writeFileSync(path.join(cwd, '.gitignore'), '*\n!*/\n!*.ts\n');
  expect(run(['format', '.']).stdout).toBe('src/Vendor/file.ts\n');
  expect(run(['format', '.', 'src/build', 'src/target']).stdout).toBe(
    'src/Vendor/file.ts\nsrc/build/file.ts\nsrc/target/file.ts\n'
  );
  expect(run(['format', 'src/coverage']).stdout).toBe('src/coverage/file.ts\n');
  writeFileSync(path.join(cwd, '.gitignore'), 'coverage/\n');
  expect(run(['format', 'src/coverage']).status).toBe(2);
});

test('a nested exception opens one directory while outer rules still apply to its contents and siblings', () => {
  const files = ['web/lib/a.ts', 'web/lib/deep/b.ts', 'web/lib/deep/c.gen.ts', 'web/lib/lib/d.ts', 'zoo/lib/e.ts'];
  for (const name of files) {
    const file = path.join(cwd, name);
    mkdirSync(path.dirname(file), { recursive: true });
    writeFileSync(file, 'let x=1');
  }
  writeFileSync(path.join(cwd, '.gitignore'), 'lib/\n*.gen.ts\n');
  writeFileSync(path.join(cwd, 'web/.gitignore'), '!/lib/\n');
  expect(run(['format', '.'])).toEqual({ status: 1, stdout: 'web/lib/a.ts\nweb/lib/deep/b.ts\n', stderr: '' });
  expect(run(['format', 'web/lib/deep'])).toEqual({ status: 1, stdout: 'web/lib/deep/b.ts\n', stderr: '' });
});

test('explicit nested projects use their own ignore settings and retain the command-line pattern base', () => {
  const inner = path.join(cwd, 'inner');
  mkdirSync(path.join(inner, 'src'), { recursive: true });
  for (const directory of [cwd, inner]) {
    expect(spawnSync('git', ['init', '--quiet'], { cwd: directory }).status).toBe(0);
    const setting = directory === cwd ? 'true' : 'false';
    expect(spawnSync('git', ['config', 'core.ignoreCase', setting], { cwd: directory }).status).toBe(0);
  }
  writeFileSync(path.join(cwd, 'outer.ts'), 'let x=1');
  writeFileSync(path.join(cwd, '.gitignore'), 'inner/src/ok.py\n');
  writeFileSync(path.join(inner, '.gitignore'), '*.ts\n!app.ts\n');
  for (const file of ['App.ts', 'Index.js', 'manual.py', 'ok.py']) {
    writeFileSync(path.join(inner, 'src', file), 'x=1');
  }
  const patterns = [
    '--ignore-pattern',
    '*.js',
    '--ignore-pattern',
    '!index.js',
    '--ignore-pattern',
    '/inner/src/manual.py',
  ];
  const result = run(['format', '--write', 'outer.ts', 'inner/src', 'inner/src/Index.js', ...patterns]);
  expect(result).toEqual({ status: 0, stdout: 'inner/src/ok.py\nouter.ts\n', stderr: '' });
  expect(readFileSync(path.join(inner, 'src/App.ts'), 'utf8')).toBe('x=1');
  expect(run(['format', 'inner', ...patterns])).toEqual({ status: 0, stdout: '', stderr: '' });
});

test('a narrow ignore exception respects project case sensitivity on writes', () => {
  const input = path.join(cwd, 'App.ts');
  writeFileSync(input, 'let x=1');
  writeFileSync(path.join(cwd, '.gitignore'), '*.ts\n!app.ts\n');
  const args = ['format', '--write', '--no-error-on-unmatched-pattern'];
  expect(spawnSync('git', ['init', '--quiet'], { cwd }).status).toBe(0);
  for (const setting of ['false', 'true']) {
    expect(spawnSync('git', ['config', 'core.ignoreCase', setting], { cwd }).status).toBe(0);
    expect(run([...args, '.']).status).toBe(0);
    expect(readFileSync(input, 'utf8')).toBe(setting === 'false' ? 'let x=1' : 'let x = 1;\n');
  }
});

test('filters by language, additional ignores and command-specific ignore files in Bun', () => {
  for (const name of ['a.js', 'b.ts', 'c.tsx', 'd.js', 'e.ts', 'f.ts', 'g.js', 'h.ts']) {
    writeFileSync(path.join(cwd, name), 'debugger;\n');
  }
  writeFileSync(path.join(cwd, '.eslintignore'), 'd.js\n');
  writeFileSync(path.join(cwd, '.ultra-uniignore'), 'e.ts\n');
  writeFileSync(path.join(cwd, 'skip'), 'f.ts\n');
  const filters = ['--language', 'typescript', '--language', 'javascript', '--ignore-path', 'skip'];
  const patterns = ['--ignore-pattern', '/g.js', '--ignore-pattern', 'h.*'];
  const result = run(['lint', '--json', '.', ...filters, ...patterns], '', 'bun');
  expect(result.status).toBe(0);
  expect(JSON.parse(result.stdout)).toMatchObject([{ file: 'a.js' }, { file: 'b.ts' }]);
  expect(run(['measure', '.', '--language', 'python']).status).toBe(2);
  expect(run(['lint', '.', '--language', 'unknown', '--no-error-on-unmatched-pattern']).status).toBe(2);
  expect(run(['lint', '--json', '--no-error-on-unmatched-pattern', ...patterns, 'g.js'])).toEqual({
    status: 0,
    stdout: '[]\n',
    stderr: '',
  });
});

test('uses repository ignores from a workspace and anchors command-line patterns at the workspace', () => {
  const workspace = path.join(cwd, 'pkg');
  mkdirSync(workspace);
  writeFileSync(path.join(cwd, '.gitignore'), '/pkg/generated.js\n');
  for (const name of ['generated.js', 'excluded.js', 'app.js']) writeFileSync(path.join(workspace, name), 'let a=0');
  expect(
    spawnSync('node', [cli, 'format', '.', '--ignore-pattern', '/excluded.js'], { cwd: workspace, encoding: 'utf8' })
  ).toMatchObject({ status: 1, stdout: 'app.js\n', stderr: '' });
});

test('counts warnings across files even when quiet and keeps errors visible', () => {
  writeFileSync(path.join(cwd, 'a.js'), 'debugger;\n');
  writeFileSync(path.join(cwd, 'b.js'), 'debugger;\n');
  const args = ['lint', '--quiet', '--json', '.', '--max-warnings'];
  expect(run([...args, '2'])).toEqual({ status: 0, stdout: '[]\n', stderr: '' });
  expect(run([...args, '1'])).toEqual({ status: 1, stdout: '[]\n', stderr: 'Warning limit exceeded (2 > 1)\n' });
  expect(run([...args, '1.5']).status).toBe(2);
  writeFileSync(path.join(cwd, 'err.json'), '{');
  const result = run([...args, '2']);
  expect(result.status).toBe(1);
  expect(JSON.parse(result.stdout)).toMatchObject([{ file: 'err.json', severity: 'error' }]);
});

test('combines single-file and project lint in source order and optionally reports type errors', () => {
  writeFileSync(path.join(cwd, 'clock.ts'), 'export class Clock { now() { return Date.now() } }\n');
  writeFileSync(
    path.join(cwd, 'app.ts'),
    `import { Clock } from './clock.js';
export const read = new Clock().now;
export const n: number = 'hello';
debugger;
`
  );
  const method = { file: 'app.ts', rule: 'typescript/unbound-method', severity: 'warning' };
  const single = { file: 'app.ts', rule: 'no-debugger' };
  const typeError = { file: 'app.ts', code: 'TS2322', severity: 'error', start: { line: 3 } };
  const args = ['lint', '.', '--json'];
  const aware = run([...args, '--type-aware']);
  expect(aware.status).toBe(0);
  expect(JSON.parse(aware.stdout)).toMatchObject([method, single]);
  expect(run([...args, '--type-aware', '--max-warnings', '1']).status).toBe(1);
  const checked = run([...args, '--type-check'], '', 'bun');
  expect(checked.status).toBe(1);
  expect(JSON.parse(checked.stdout)).toMatchObject([method, typeError, single]);
  const quiet = run(['lint', '.', '--type-aware', '--type-check', '--quiet']);
  expect(quiet.stdout).toMatch(/^app\.ts:3:14 error TS2322 [^\n]+\n$/u);
});

test('honors the configured equality mode and severity', () => {
  writeFileSync(path.join(cwd, 'app.ts'), 'export const ok = x != null && x == y;\n');
  writeFileSync(path.join(cwd, 'rules.json'), JSON.stringify({ rules: { eqeqeq: ['error', 'smart'] } }));
  const result = run(['lint', '--config', 'rules.json', '--json', 'app.ts']);
  expect(result.status).toBe(1);
  expect(JSON.parse(result.stdout)).toMatchObject([
    { rule: 'eqeqeq', severity: 'error', start: { line: 1, column: 34 } },
  ]);
});

test('uses the project configuration and reports locations after single-file fixes', () => {
  writeFileSync(path.join(cwd, 'clock.js'), 'export class Clock { now() { return Date.now() } }\n');
  const file = path.join(cwd, 'app.ts');
  const source = `import { Clock } from './clock.js';
const clock = new Clock();
if (!!clock) setTimeout(clock.now, 1);
`;
  writeFileSync(file, source);
  const config = path.join(cwd, 'options.json');
  const args = ['lint', '.', '--json', '--fix', '--project-config', 'options.json'];
  writeFileSync(config, JSON.stringify({ rules: { 'no-debugger': 'off' } }));
  expect(run([...args, '--type-aware']).status).toBe(2);
  expect(readFileSync(file, 'utf8')).toBe(source);
  writeFileSync(config, JSON.stringify({ rules: { 'typescript/unbound-method': 'error' } }));
  expect(run(args).status).toBe(2);
  const result = run([...args, '--type-check']);
  expect(result.status).toBe(1);
  expect(JSON.parse(result.stdout)).toMatchObject([
    { file: 'app.ts', rule: 'typescript/unbound-method', severity: 'error', start: { line: 3, column: 29 } },
  ]);
  expect(readFileSync(file, 'utf8')).toContain('if (clock) setTimeout(clock.now, 1);');
});

test('uses only selected project inputs and skips project diagnostics when input fails', () => {
  writeFileSync(path.join(cwd, 'score.ts'), 'export const score = 1;\n');
  writeFileSync(path.join(cwd, 'app.ts'), "import { score } from './score'; export const value = score;\n");
  writeFileSync(path.join(cwd, 'package.json'), '{"type":"module"}\n');
  const args = ['lint', '--type-check', '--json'];
  expect(run([...args, 'score.ts', 'app.ts'])).toEqual({ status: 0, stdout: '[]\n', stderr: '' });
  expect(JSON.parse(run([...args, '.']).stdout)).toMatchObject([{ file: 'app.ts', code: 'TS2835' }]);
  writeFileSync(path.join(cwd, 'broken.ts'), Buffer.from([0xff]));
  expect(run([...args, '.'])).toMatchObject({ status: 2, stdout: '[]\n' });
  expect(run([...args, '--stdin-filepath', 'app.ts']).status).toBe(2);
  expect(run([...args, cli]).status).toBe(2);
});

test('reports oxlint JSON with UTF-8 spans across overlapping diagnostics and CRLF', () => {
  const first = "const unused = '👋'; if (!!ready) go();\r\n";
  writeFileSync(path.join(cwd, 'example.ts'), first + 'export const test: number = false;\r\n');
  const args = ['lint', '--type-check', '--format=json', 'example.ts'];
  const result = run(args);
  expect(result.status).toBe(1);
  expect(JSON.parse(result.stdout)).toMatchObject({
    number_of_files: 1,
    diagnostics: [
      { filename: 'example.ts', code: 'eslint(no-unused-vars)', labels: [{ span: { line: 1, column: 7 } }] },
      { code: 'eslint(no-extra-boolean-cast)', labels: [{ span: { offset: 27, length: 7, line: 1, column: 28 } }] },
      { code: 'typescript(TS2304)', labels: [{ span: { offset: 29, length: 5, line: 1, column: 30 } }] },
      { code: 'typescript(TS2304)', labels: [{ span: { offset: 36, length: 2, line: 1, column: 37 } }] },
      { code: 'typescript(TS2322)', labels: [{ span: { offset: 56, length: 4, line: 2, column: 14 } }] },
    ],
  });
  expect(run([...args, '--json']).status).toBe(2);
  expect(run(['lint', '--format=invalid', 'example.ts']).status).toBe(2);
});

test('reports the edited source and requires explicit permission for unsafe fixes', () => {
  const file = path.join(cwd, 'app.ts');
  const before = 'const unused = 1;\nexport const n: number = false;\n';
  writeFileSync(file, before);
  const args = ['lint', '--type-check', '-f', 'json', 'app.ts'];
  expect(run([...args, '--fix']).status).toBe(1);
  expect(readFileSync(file, 'utf8')).toBe(before);
  const result = run([...args, '--fix-dangerously'], '', 'bun');
  expect(readFileSync(file, 'utf8')).toBe('export const n: number = false;\n');
  expect(JSON.parse(result.stdout)).toMatchObject({
    diagnostics: [{ code: 'typescript(TS2322)', labels: [{ span: { offset: 13, column: 14, line: 1 } }] }],
  });
});

test('selects formatting profiles for standard input and disk and keeps caches separate', () => {
  const source = 'export const s = "text";\n';
  const formatted = "export const s = 'text';\n";
  const file = path.join(cwd, 'app.ts');
  writeFileSync(file, source);
  const check = ['format', '--cache', 'app.ts'];
  const profile = ['--profile', 'oxfmt'];
  expect(run(check).status).toBe(0);
  expect(run([...check, ...profile]).status).toBe(1);
  expect(run([...check, '--write', '--profile', 'unknown']).status).toBe(2);
  expect(readFileSync(file, 'utf8')).toBe(source);
  expect(run([...check, ...profile, '--write']).status).toBe(0);
  expect(readFileSync(file, 'utf8')).toBe(formatted);
  expect(run(['format', ...profile, '--stdin-filepath', 'app.ts'], source, 'bun').stdout).toBe(formatted);
});

test('caches only clean checks for the same contents and options', () => {
  const file = path.join(cwd, 'app.js');
  const source = 'if (x == y) log();\n';
  writeFileSync(file, source);
  writeFileSync(path.join(cwd, 'other.js'), 'debugger;\n');
  const format = ['format', '--cache', '.'];
  expect(run(format, '', 'bun').status).toBe(0);
  const cache = path.join(cwd, '.cache/ultra-uni/format.jsonl');
  const saved = readFileSync(cache, 'utf8');
  expect(saved).not.toContain(source);
  expect(runWithCachedInputs(format)).toMatchObject({ status: 0, stderr: '' });
  expect(readFileSync(cache, 'utf8')).toBe(saved);
  writeFileSync(file, 'if (x == y) warn();\n');
  expect(run(['format', '--cache', 'app.js']).status).toBe(0);
  expect(runWithCachedInputs(format)).toMatchObject({ status: 0, stderr: '' });
  writeFileSync(file, 'if (x==y)   log();\n');
  expect(run(format).status).toBe(1);
  expect(run(format).status).toBe(1);
  writeFileSync(file, source);
  const lint = ['lint', '--cache', '--deny-warnings', 'app.js'];
  expect(run(lint).status).toBe(0);
  writeFileSync(path.join(cwd, 'rules.json'), JSON.stringify({ rules: { eqeqeq: 'error' } }));
  expect(run([...lint, '--config', 'rules.json']).status).toBe(1);
});

test('checks uppercase TypeScript extensions while preserving project keys', () => {
  const source = readFileSync(path.join(root, 'test/fixtures/oss/blog-project-FutureSelfCard.tsx'));
  writeFileSync(path.join(cwd, 'App.TSX'), source);
  const result = run(['lint', '--type-check', '--quiet', '--json', 'App.TSX']);
  expect(result.status).toBe(1);
  expect(JSON.parse(result.stdout)).toContainEqual(
    expect.objectContaining({ file: 'App.TSX', code: 'TS2307', start: { line: 1, column: 19 } })
  );
});

test('checks project dependencies even for cached single-file inputs', () => {
  const service = path.join(cwd, 'service.ts');
  writeFileSync(service, 'export const fetchData = () => 42;');
  writeFileSync(path.join(cwd, 'main.ts'), "import { fetchData } from './service.js'; fetchData();");
  const args = ['lint', '--type-aware', '--cache', '--deny-warnings', '.'];
  expect(run(args).status).toBe(0);
  expect(runWithCachedInputs(args)).toMatchObject({ status: 0, stderr: '' });
  writeFileSync(service, 'export const fetchData = async () => 42;');
  expect(run(args)).toMatchObject({ status: 1, stdout: expect.stringContaining('typescript/no-floating-promises') });
  expect(run(['format', '--cache', '--stdin-filepath', 'app.ts'], 'let x=0').status).toBe(2);
});

function runWithCachedInputs(args: string[]): { status: number | null; stderr: string } {
  const probe = `
    import { registerHooks } from 'node:module';
    import { pathToFileURL } from 'node:url';
    registerHooks({
      load(url, context, next) {
        if (!url.endsWith('/scripts/engine.mjs')) return next(url, context);
        return {
          shortCircuit: true,
          format: 'module',
          source: "export * from './engine.mjs?real'; export function format() { throw Error('cache miss') } export { format as lint }",
        };
      },
    });
    await import(pathToFileURL(process.argv[1]));
  `;
  return spawnSync('node', ['--input-type=module', '--eval', probe, cli, ...args], { cwd, encoding: 'utf8' });
}

test('keeps parent directories for language detection when reporting relative paths', () => {
  const directory = path.join(cwd, '.vscode');
  mkdirSync(directory);
  writeFileSync(path.join(directory, 'settings.json'), '{\n// editor\n}\n');
  const args = [cli, 'lint', '--cache', 'settings.json'];
  expect(spawnSync('node', args, { cwd: directory, encoding: 'utf8' })).toMatchObject({
    status: 0,
    stdout: '',
    stderr: '',
  });
  const ordinary = path.join(cwd, 'ordinary');
  renameSync(directory, ordinary);
  expect(spawnSync('node', args, { cwd: ordinary, encoding: 'utf8' })).toMatchObject({
    status: 1,
    stdout: expect.stringContaining('syntax-error'),
  });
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

test('lists copies across files and fails without a result when a file cannot be read', () => {
  const load = [
    'export async function load(id: string) {',
    '  const response = await fetch(`/api/items/${id}`);',
    '  if (!response.ok) throw new Error(`Failed to load ${id}`);',
    '  const item = await response.json();',
    '  cache.set(id, item);',
    '  return item;',
    '}',
    '',
  ].join('\n');
  writeFileSync(path.join(cwd, 'a.ts'), load);
  writeFileSync(path.join(cwd, 'b.ts'), `const cache = new Map();\n${load}`);
  const result = run(['clones', '.']);
  expect(result).toMatchObject({ status: 0, stderr: '' });
  expect(JSON.parse(result.stdout)).toEqual([
    {
      redundantLines: 7,
      copies: [
        expect.objectContaining({ path: 'a.ts', start: { line: 1, column: 8 }, lineNumbers: [1, 2, 3, 4, 5, 6, 7] }),
        expect.objectContaining({ path: 'b.ts', end: { line: 8, column: 2 }, lineNumbers: [2, 3, 4, 5, 6, 7, 8] }),
      ],
    },
  ]);
  expect(run(['clones', '--min-tokens', '500', '.'])).toMatchObject({ status: 0, stdout: '[]\n' });
  for (const value of ['0', '-1', 'x']) {
    expect(run(['clones', `--min-tokens=${value}`, '.'])).toMatchObject({ status: 2, stdout: '' });
  }
  writeFileSync(path.join(cwd, 'c.ts'), Buffer.from([0xff]));
  expect(run(['clones', '.'])).toMatchObject({ status: 2, stdout: '' });
});

test('applies the nearest oxlint configuration with its extends, overrides, prefixes and severities', () => {
  mkdirSync(path.join(cwd, 'nested'));
  const source = 'export const f = (x: any) => x == 1;\ndebugger;\n';
  for (const name of ['app.ts', 'app.test.ts', 'skip.ts', 'nested/app.ts']) writeFileSync(path.join(cwd, name), source);
  writeFileSync(
    path.join(cwd, '.oxlintrc'),
    JSON.stringify({ rules: { 'eslint/eqeqeq': 'deny' }, ignorePatterns: ['app.test.ts'] })
  );
  writeFileSync(
    path.join(cwd, '.oxlintrc.jsonc'),
    `{
      // Comments and trailing commas are valid here.
      "extends": ["./.oxlintrc"],
      "ignorePatterns": ["skip.ts"],
      "rules": { "@typescript-eslint/no-explicit-any": 1, "no-debugger": ["error", {}], "no-alert": "error" },
      "overrides": [{ "files": ["*.{test,spec}.ts"], "rules": { "typescript/no-explicit-any": "allow" } }],
    }`
  );
  writeFileSync(path.join(cwd, 'nested/oxlint.config.ts'), "export default { categories: { correctness: 'off' } };\n");
  const paths = ['app.ts', 'app.test.ts', 'skip.ts', 'nested/app.ts'];
  const result = run(['lint', ...paths]);
  expect(result.status).toBe(1);
  expect(result.stdout.replaceAll(/ [A-Z][^\n]+/gu, '')).toBe(
    `app.test.ts:1:32 error eqeqeq
app.test.ts:2:1 error no-debugger
app.ts:1:22 warning typescript/no-explicit-any
app.ts:1:32 error eqeqeq
app.ts:2:1 error no-debugger
`
  );
  expect(result.stderr).toBe(
    '.oxlintrc.jsonc: ultra-uni does not have 1 of the enabled rules (no-alert), ignores the options of no-debugger\n'
  );
  expect(run(['lint', '--quiet', 'nested/app.ts'])).toEqual({ status: 0, stdout: '', stderr: '' });
  expect(run(['lint', '--config', '.oxlintrc', 'nested/app.ts']).stdout).toContain('error eqeqeq');
});

test('matches oxlint overrides on both sides of the directory of an explicit configuration', () => {
  const files = ['app/a.js', 'app/b.js', 'config/app/a.js', 'config/app/b.js'];
  for (const file of files) write(file, 'debugger;\n');
  write('config/shared.json', {
    ignorePatterns: ['app/b.js'],
    overrides: [
      { files: ['**/*.js'], rules: { 'no-debugger': 'error' } },
      { files: ['app/a.js'], rules: { 'no-debugger': 'off' } },
    ],
  });
  const result = run(['lint', '--config', 'config/shared.json', '--json', ...files]);
  expect(result.status).toBe(1);
  expect(JSON.parse(result.stdout)).toMatchObject([
    { file: 'app/a.js', severity: 'error' },
    { file: 'app/b.js', severity: 'error' },
  ]);
});

test('preserves equality options through prefixed rules and overrides with numeric severities', () => {
  for (const name of ['app.ts', 'off.ts', 'test/app.ts']) {
    write(name, 'export const x = a == b || a == null || typeof a == "number";\n');
  }
  write('.oxlintrc.json', {
    rules: { 'eslint/eqeqeq': ['deny', 'smart'] },
    overrides: [
      { files: ['test/**'], rules: { eqeqeq: [1, 'always', { null: 'ignore' }] } },
      { files: ['off.ts'], rules: { eqeqeq: 0 } },
    ],
  });
  const result = run(['lint', '--json', 'app.ts', 'off.ts', 'test/app.ts']);
  expect(result).toMatchObject({ status: 1, stderr: '' });
  expect(JSON.parse(result.stdout)).toMatchObject([
    { file: 'app.ts', rule: 'eqeqeq', severity: 'error', start: { column: 20 } },
    { file: 'test/app.ts', rule: 'eqeqeq', severity: 'warning', start: { column: 20 } },
    { file: 'test/app.ts', rule: 'eqeqeq', severity: 'warning', start: { column: 50 } },
  ]);
});

test('turns off the rules of plugins that an oxlint configuration does not list', () => {
  writeFileSync(path.join(cwd, 'app.jsx'), 'export const list = [1].map((x) => <b>{x}</b>);\n');
  const config = path.join(cwd, '.oxlintrc.json');
  writeFileSync(config, JSON.stringify({ plugins: ['react'] }));
  expect(run(['lint', 'app.jsx']).stdout).toContain('warning react/jsx-key');
  writeFileSync(config, JSON.stringify({ plugins: ['unicorn'], rules: { 'react/jsx-key': 'error' } }));
  expect(run(['lint', 'app.jsx'])).toEqual({ status: 0, stdout: '', stderr: '' });
});

test('keeps the plugins of an oxlint configuration in files whose override adds one', () => {
  writeFileSync(path.join(cwd, 'app.tsx'), 'export const f = (x: any[]) => x.map((y) => <b>{y}</b>);\n');
  writeFileSync(
    path.join(cwd, '.oxlintrc.json'),
    JSON.stringify({
      plugins: ['typescript'],
      rules: { 'typescript/no-explicit-any': 'error' },
      overrides: [{ files: ['*.tsx'], plugins: ['react'] }],
    })
  );
  const { stdout } = run(['lint', 'app.tsx']);
  expect(stdout).toContain('error typescript/no-explicit-any');
  expect(stdout).toContain('warning react/jsx-key');
});

test('merges plugins, limits and severities of oxlint configurations like oxlint', () => {
  writeFileSync(path.join(cwd, 'app.jsx'), 'export const list = [...[1, 2]].map((x) => <b>{x}</b>);\n');
  write('base.json', { rules: { 'unicorn/no-useless-spread': 'warn' }, options: { denyWarnings: true } });
  write('.oxlintrc.json', { extends: ['./base.json'], plugins: ['import'] });
  // The base has the default plugins, and its limit counts.
  expect(run(['lint', 'app.jsx'])).toMatchObject({
    status: 1,
    stdout: expect.stringContaining('warning unicorn/no-useless-spread'),
  });
  // Without its plugin, the severity of a rule says nothing about the files whose override adds the plugin.
  const overrides = [{ files: ['app.jsx'], plugins: ['react'] }];
  write('.oxlintrc.json', { plugins: ['oxc'], rules: { 'react/jsx-key': 'error' }, overrides });
  expect(run(['lint', 'app.jsx'])).toMatchObject({
    status: 0,
    stdout: expect.stringContaining('warning react/jsx-key'),
  });
});

test('resolves the rules of an override with the plugins of the configuration and its own', () => {
  write('app.jsx', 'export const list = [1].map((x) => <b>{x}</b>);\n');
  const outcome = (...overrides: object[]): string[] => {
    write('.oxlintrc.json', { overrides: overrides.map((override) => ({ files: ['*.jsx'], ...override })) });
    const { status, stdout } = run(['lint', 'app.jsx']);
    expect(status).toBe(0);
    return stdout.match(/\w+ react\/jsx-key/gu) ?? [];
  };
  const unicorn = { plugins: ['unicorn'], rules: { 'react/jsx-key': 'off' } };
  expect(outcome({ plugins: ['react'] }, unicorn)).toEqual(['warning react/jsx-key']);
  expect(outcome({ rules: { 'react/jsx-key': 'error' } })).toEqual([]);
  expect(outcome({ rules: { 'no-console': 'off', 'prefer-const': 'error' } })).toEqual([]);
  expect(outcome({ plugins: ['react'] }, { plugins: ['react'], rules: { 'react/jsx-key': 'off' } })).toEqual([]);
});

test('checks what an ignore pattern takes back from an ignored directory', () => {
  for (const name of ['a.ts', 'src/a.ts', 'src/(x)/a.ts', 'lib/a.ts', 'lib/keep/a.ts']) write(name, 'debugger;\n');
  expectCheckedFiles(['*', '!src/**'], ['src/(x)/a.ts', 'src/a.ts']);
  expectCheckedFiles(['lib', '!lib/keep', 'src/'], ['a.ts', 'lib/keep/a.ts']);
  expectCheckedFiles(['!src/**', '**/*'], []);
  expectCheckedFiles(['#a.ts', 'src', '!(x)', 'lib/{a,b}.ts'], ['a.ts', 'lib/keep/a.ts', 'src/(x)/a.ts']);
});

function expectCheckedFiles(ignorePatterns: string[], files: string[]): void {
  write('.oxlintrc.json', { ignorePatterns, rules: { 'no-debugger': 'error' } });
  const { status, stdout } = run(['lint', '--no-error-on-unmatched-pattern', '.']);
  expect(status).toBe(files.length === 0 ? 0 : 1);
  expect(stdout.match(/^[^:\n]+(?=:)/gmu) ?? []).toEqual(files);
}

test('takes parentheses and negated classes in the patterns of a configuration literally', () => {
  for (const name of ['app/(main)/a.ts', 'app/main/a.ts', 'src/a.ts', 'src/b.ts']) write(name, 'debugger;\n');
  write('.oxlintrc.json', {
    ignorePatterns: ['src/[!a]*'],
    overrides: [
      { files: ['app/(main)/**'], rules: { 'no-debugger': 'off' } },
      { files: ['[!b].ts'], excludeFiles: ['app/**'], rules: { 'no-debugger': 'error' } },
      { files: ['!{app,src}/**'], rules: { 'no-debugger': 'error' } },
      { files: ['!b.ts'], rules: { 'no-debugger': 'off' } },
    ],
  });
  write('tools/b.ts', 'debugger;\n');
  expect(run(['lint', '.']).stdout.match(/^\S+ \w+/gmu)).toEqual([
    'app/main/a.ts:1:1 warning',
    'src/a.ts:1:1 error',
    'tools/b.ts:1:1 error',
  ]);
});

test('names the settings of an oxlint configuration that it does not read and reads the module extension mts', () => {
  writeFileSync(path.join(cwd, 'app.js'), 'debugger;\n');
  const file = path.join(cwd, 'oxlint.config.mts');
  writeFileSync(
    file,
    `export default {
      env: { builtin: true, browser: true },
      overrides: [{ files: ['*.js'], globals: { custom: 'readonly' } }],
      rules: { 'no-debugger': 'error' },
    };\n`
  );
  expect(run(['lint', 'app.js'])).toMatchObject({
    status: 1,
    stderr: 'oxlint.config.mts: ultra-uni does not read env, globals\n',
  });
});

test('matches the ignore patterns of a configuration with case and runs the project rules that it turns on', () => {
  const source = 'export const load = async (): Promise<number> => 1;\nload();\nexport const n: number = "s";\n';
  writeFileSync(path.join(cwd, 'a.ts'), source);
  writeFileSync(path.join(cwd, 'b.ts'), `import { x } from 'external';\nx();\n${source}`);
  const config = { ignorePatterns: ['A.ts'], options: { typeAware: true, typeCheck: true } };
  writeFileSync(path.join(cwd, '.oxlintrc.json'), JSON.stringify(config));
  const result = run(['lint', '.']);
  expect(result.status).toBe(0);
  expect(result.stdout.match(/^.* (?:TS\d+|typescript\S+)/gmu)).toEqual([
    'a.ts:2:1 warning typescript/no-floating-promises',
    'b.ts:4:1 warning typescript/no-floating-promises',
  ]);
  expect(result.stderr).toBe('.oxlintrc.json: ultra-uni does not read options.typeCheck\n');
  expect(run(['lint', '--type-check', 'a.ts']).stdout).toContain('a.ts:3:14 error TS2322');
  expect(run(['lint', '--stdin-filepath', 'a.ts'], 'export {};\n').status).toBe(0);
});

test('takes warning limits from the configuration unless a flag sets one and rejects a broken configuration', () => {
  writeFileSync(path.join(cwd, 'app.ts'), 'debugger;\n');
  const config = path.join(cwd, '.oxlintrc.json');
  writeFileSync(config, JSON.stringify({ options: { denyWarnings: true } }));
  expect(run(['lint', 'app.ts']).status).toBe(1);
  expect(run(['lint', '--max-warnings', '1', 'app.ts']).status).toBe(0);
  for (const broken of [
    '{"rule":{}}',
    '{"categories":{"correctnes":"off"}}',
    '{"rules":{"no-debugger":"fatal"}}',
    '{"rules":',
  ]) {
    writeFileSync(config, broken);
    expect(run(['lint', 'app.ts'])).toMatchObject({ status: 2, stderr: expect.stringContaining('.oxlintrc.json: ') });
  }
});

test('gives rules the categories of oxlint', () => {
  const { stdout } = spawnSync('bunx', ['oxlint', '--rules', '--format', 'json'], { cwd: root, encoding: 'utf8' });
  const rules = JSON.parse(stdout) as { scope: string; value: string; category: string }[];
  const { uncategorized: _, ...categories } = rulesByCategory;
  const nameOf = ({ scope, value }: (typeof rules)[number]): string =>
    scope === 'eslint' ? value : `${scope.replaceAll('_', '-')}/${value}`;
  const expected = new Map(rules.map((rule) => [nameOf(rule), rule.category]));
  for (const [category, names] of Object.entries(categories)) {
    for (const name of names) expect([name, expected.get(name)]).toEqual([name, category]);
  }
});

test('keeps formatter defaults and JSON variants aligned with the pinned oxfmt', () => {
  const generated = spawnSync('bun', ['scripts/generateOxfmt.mjs'], { cwd: root, encoding: 'utf8' });
  expect(generated.status, generated.stderr).toBe(0);
  expect(JSON.parse(generated.stdout)).toEqual(JSON.parse(readFileSync(path.join(root, 'scripts/oxfmt.json'), 'utf8')));
});

test('formats with the layout that an oxfmt configuration describes and refuses one that it cannot produce', () => {
  const source = 'export const s = "text"\n';
  for (const name of ['app.ts', 'other.ts', 'skip.ts', 'data.json']) {
    writeFileSync(path.join(cwd, name), name === 'data.json' ? '{"key":1}\n' : source);
  }
  const config = path.join(cwd, '.oxfmtrc.json');
  const layout = { printWidth: 120, singleQuote: true, trailingComma: 'es5' };
  const other = { printWidth: 100, singleQuote: false, trailingComma: 'all' };
  const shared = { ignorePatterns: ['skip.ts'], overrides: [{ files: ['other.ts'], options: other }] };
  writeFileSync(config, JSON.stringify({ ...layout, ...shared, sortImports: true }));
  expect(run(['format', '--write', '.'])).toMatchObject({
    status: 0,
    stderr: '.oxfmtrc.json: ultra-uni does not support sortImports\n',
  });
  expect(read('data.json')).toBe('{ "key": 1 }\n');
  expect([read('app.ts'), read('other.ts'), read('skip.ts')]).toEqual([
    "export const s = 'text';\n",
    'export const s = "text";\n',
    source,
  ]);
  expect(run(['format', '--stdin-filepath', 'skip.ts'], source).stdout).toBe(source);
  expect(run(['format', '--check', '--stdin-filepath', 'skip.ts'], source).status).toBe(0);
  writeFileSync(config, JSON.stringify({ ...layout, ...shared, semi: false }));
  expect(run(['format', '--write', '.'])).toMatchObject({
    status: 2,
    stdout: '',
    stderr: expect.stringContaining('semi false'),
  });
  expect(run(['format', '--profile', 'oxfmt', 'app.ts']).status).toBe(0);
});

test('selects the wide profile for documents and embedded code with compatible options', () => {
  const text = 'x'.repeat(100);
  write('.oxfmtrc.json', {
    printWidth: 120,
    singleQuote: true,
    trailingComma: 'es5',
    overrides: [{ files: ['*.jsonc', '*.yaml'], options: { trailingComma: 'none' } }],
  });
  const inputs = {
    'a.css': 'a{content:"abc"}',
    'a.html': '<script>const x="abc"</script>',
    'a.md': '```js\nconst x="abc"\n```\n',
    'a.vue': '<script setup>const x="abc"</script>',
    'a.json5': '{"name":"abc"}',
    'a.jsonc': '{"name":"abc"}',
    'a.yaml': `items: [${text},abc]`,
    'a.graphql': `query { user(name:"${text}") { id } }`,
  };
  for (const [name, input] of Object.entries(inputs)) write(name, input);
  expect(run(['format', '--write', ...Object.keys(inputs)])).toMatchObject({ status: 0, stderr: '' });
  for (const name of ['a.css', 'a.html', 'a.md', 'a.vue', 'a.json5']) expect(read(name)).toContain("'abc'");
  expect(read('a.jsonc')).toBe('{ "name": "abc" }\n');
  expect(read('a.yaml')).toBe(`items: [${text}, abc]\n`);
  expect(read('a.graphql')).toContain(`user(name: "${text}")`);
});

function read(name: string): string {
  return readFileSync(path.join(cwd, name), 'utf8');
}

test('formats beside options and sections of oxfmt that do not concern the layout', () => {
  const options = { experimentalSortImports: {}, importOrder: ['^@/'] };
  write('.oxfmtrc.json', { ...options, overrides: [{ files: ['*.ts'], options: { plugins: [] } }] });
  write('app.ts', 'let x=1');
  expect(run(['format', 'app.ts'])).toEqual({
    status: 1,
    stdout: 'app.ts\n',
    stderr: `.oxfmtrc.json: ultra-uni does not support experimentalSortImports
.oxfmtrc.json: ultra-uni does not read importOrder, plugins\n`,
  });
  rmSync(path.join(cwd, '.oxfmtrc.json'));
  // \`bun fmt --init\` writes a section without keys, which still means a width of 80.
  write('bunfig.toml', '[fmt]\n# semi = false\n');
  expect(run(['format', 'app.ts'])).toMatchObject({ status: 2, stderr: expect.stringContaining('printWidth 80') });
});

test('succeeds if every named file keeps its layout', () => {
  write('.oxfmtrc.json', { proseWrap: 'always', trailingComma: 'none' });
  write('a.md', '#   T\n');
  write('a.scss', '$m: (\n  a: 1,\n  b: 2\n);\n');
  expect(run(['format', '--check', 'a.md', 'a.scss'])).toMatchObject({ status: 0, stdout: '' });
  write('.oxfmtrc.json', { trailingComma: 'none' });
  expect(run(['format', '--check', 'a.scss'])).toMatchObject({ status: 0, stderr: expect.stringContaining('none') });
  write('.oxfmtrc.json', { trailingComma: 'es5' });
  expect(run(['format', '--check', 'a.scss'])).toMatchObject({ status: 1, stderr: '' });
});

test('reads the indentation of .editorconfig like oxfmt', () => {
  write('app.ts', 'export function f() {\n  return 1;\n}\n');
  const status = (section: string): number | null => {
    write('.editorconfig', `root = true\n[*]\n${section}`);
    return run(['format', 'app.ts']).status;
  };
  expect(status('indent_size = 4\n')).toBe(2);
  expect(status('indent_size = 2\ntab_width = 4\n')).toBe(2);
  expect(status('indent_size = 4\ntab_width = 2\n')).toBe(0);
  expect(status('indent_style = space\nindent_size = 2\ntab_width = 4\n')).toBe(0);
  write('.oxfmtrc.json', { useTabs: false });
  expect(status('indent_size = 4\ntab_width = 2\n')).toBe(2);
});

test.each<[options: object, kept: string[]]>([
  [{ printWidth: 100 }, []],
  [{ singleQuote: true }, ['a.css', 'a.html', 'a.md', 'a.vue']],
  [{ semi: false }, ['a.html', 'a.md', 'a.vue']],
  [{ useTabs: true }, ['a.css', 'a.html', 'a.json', 'a.md', 'a.vue']],
  [{ objectWrap: 'collapse' }, ['a.html', 'a.json', 'a.md', 'a.vue']],
  [{ htmlWhitespaceSensitivity: 'strict' }, ['a.html', 'a.vue']],
  [{ htmlWhitespaceSensitivity: 'css' }, []],
  [{ overrides: [{ files: ['*.json'], options: { printWidth: 80 } }] }, ['a.json']],
])('leaves files as written if the oxfmt options %j ask for another layout of their language', (options, kept) => {
  write('.editorconfig', 'root = true\n');
  const sources: Record<string, string> = {
    'a.css': "a::before {\n  content: 'x';\n}\n",
    'a.html': "<p><script>const a = 'x'</script></p>\n",
    'a.json': '{ "a":1 }\n',
    'a.md': "```js\nconst a = 'x'\n```\n",
    'a.vue': "<script setup>\nconst a = 'x'\n</script>\n",
  };
  for (const [name, source] of Object.entries(sources)) writeFileSync(path.join(cwd, name), source);
  writeFileSync(path.join(cwd, 'oxfmt.config.mts'), `export default ${JSON.stringify(options)};\n`);
  expect(run(['format', '--write', ...Object.keys(sources)]).status).toBe(0);
  const unchanged = Object.keys(sources).filter((name) => readFileSync(path.join(cwd, name), 'utf8') === sources[name]);
  expect(unchanged).toEqual(kept);
});

test('keeps JSONC and YAML when formatter defaults require trailing commas', () => {
  write('.editorconfig', 'root = true\n[*]\nmax_line_length = 100\n');
  write('a.jsonc', '{\n  "a": 1,\n}\n');
  write('a.yaml', `k: [\n  ${'x'.repeat(60)},\n  ${'y'.repeat(60)},\n]\n`);
  const check = ['format', '--check', 'a.jsonc', 'a.yaml'];
  expect(run(check)).toMatchObject({ status: 1, stderr: '' });
  const kept = { status: 0, stdout: '', stderr: expect.stringContaining('trailingComma "all"') };
  write('.oxfmtrc.json', {});
  expect(run(check)).toMatchObject(kept);
  rmSync(path.join(cwd, '.oxfmtrc.json'));
  write('bunfig.toml', '[fmt]\nflavor = "oxfmt"\n');
  expect(run(check)).toMatchObject(kept);
});

test('distinguishes JSON configurations with comments from files that oxfmt formats with trailing commas', () => {
  write('.oxfmtrc.json', {});
  const input = '{\n    "a": 1\n}\n';
  const plain = ['tsconfig.json', '.vscode/settings.json', '.babelrc'];
  const trailing = ['app.jsonc', 'project.code-workspace'];
  for (const name of [...plain, ...trailing]) write(name, input);
  expect(run(['format', '--write', ...plain, ...trailing])).toMatchObject({
    status: 0,
    stderr: expect.stringContaining('Left 2 files as written'),
  });
  for (const name of plain) expect(read(name)).toBe('{\n  "a": 1\n}\n');
  for (const name of trailing) expect(read(name)).toBe(input);
});

test('checks embedded JSONC against the formatter settings of the Markdown file', () => {
  const fence = '```jsonc\n{\n  "a": 1,\n}\n```\n';
  write('a.md', fence);
  write('b.md', '# Title');
  write('.oxfmtrc.json', {});
  expect(run(['format', '--write', 'a.md', 'b.md'])).toMatchObject({
    status: 0,
    stderr: expect.stringContaining('Left a.md as written'),
  });
  expect(read('a.md')).toBe(fence);
  expect(read('b.md')).toBe('# Title\n');
  write('.oxfmtrc.json', { printWidth: 120, singleQuote: true, trailingComma: 'es5' });
  expect(run(['format', '--stdin-filepath', 'a.md'], fence)).toMatchObject({
    status: 0,
    stdout: fence,
    stderr: expect.stringContaining('JSONC fence'),
  });
});

test('checks the options of only the blocks a document actually formats', () => {
  write('.oxfmtrc.json', { semi: false });
  write('style.vue', '<style>a{color:red}</style>');
  write('page.html', '<script src="app.js"></script><style>a{color:red}</style>');
  expect(run(['format', '--write', 'style.vue', 'page.html'])).toMatchObject({ status: 0, stderr: '' });
  for (const name of ['style.vue', 'page.html']) expect(read(name)).toContain('color: red;');
  write('.oxfmtrc.json', {});
  const quoted = '> ```jsonc\n> {"a":1,}\n> ```\n\n';
  const input = quoted + '```ts\nconst x=1\n```\n';
  expect(run(['format', '--stdin-filepath', 'doc.md'], input)).toEqual({
    status: 0,
    stdout: quoted + '```ts\nconst x = 1;\n```\n',
    stderr: '',
  });
});

test('applies the default objectWrap of a formatter configuration to objects in scripts', () => {
  write('.oxfmtrc.json', {});
  write('a.ts', readFileSync(path.join(root, 'test/fixtures/oss/payload-buildSearchParams.ts'), 'utf8'));
  expect(run(['format', '--write', 'a.ts']).status).toBe(0);
  expect(read('a.ts')).toContain('const subQueryOptions = {\n  lean: true,\n};');
});

test('preserves object breaks in configured documents and embedded scripts at 100 columns', () => {
  write('bunfig.toml', '[fmt]\nprintWidth = 100\n');
  const script = "const obj = {\n  key:'value'\n}";
  write('a.md', `\`\`\`ts\n${script}\n\`\`\`\n`);
  write('a.vue', `<script setup>\n${script}\n</script>\n`);
  write('a.html', `<script>\n${script}\n</script>\n`);
  write('a.json', '[{\n"key":"value"}]');
  expect(run(['format', '--write', 'a.md', 'a.vue', 'a.html', 'a.json'])).toMatchObject({ status: 0, stderr: '' });
  for (const name of ['a.md', 'a.vue', 'a.html']) {
    expect(read(name)).toMatch(/const obj = \{\n +key: "value",/u);
  }
  expect(read('a.json')).toMatch(/\{\n +"key": "value"/u);
});

test('preserves multiline objects at both widths and refuses collapse', () => {
  const kept = 'export const x = {\n  a: 1,\n};\n';
  write('a.tsx', kept);
  const format = (options: object): ReturnType<typeof run> => {
    write('.oxfmtrc.json', { overrides: [{ files: ['*.tsx'], options }] });
    return run(['format', '--stdin-filepath', 'a.tsx'], kept);
  };
  const wide = { printWidth: 120, singleQuote: true, trailingComma: 'es5' };
  expect(format({ objectWrap: 'preserve' }).stdout).toBe(kept);
  expect(format({ ...wide, objectWrap: 'preserve' }).stdout).toBe(kept);
  expect(run(['format', '--profile', 'default', '--stdin-filepath', 'a.tsx'], kept).stdout).toBe(
    'export const x = { a: 1 };\n'
  );
  for (const options of [{ objectWrap: 'collapse' }, { ...wide, objectWrap: 'collapse' }]) {
    expect(format(options)).toMatchObject({
      status: 2,
      stderr: expect.stringMatching(/oxfmtrc.json: ultra-uni cannot format with objectWrap \S+\. Pass/u),
    });
  }
});

test('layers the layout of .editorconfig, oxfmt and bunfig.toml and applies it only to languages of oxfmt', () => {
  const source = 'export const s = "text"\n';
  for (const name of ['app.ts', 'skip.ts', 'main.go']) {
    writeFileSync(path.join(cwd, name), name === 'main.go' ? 'package main\n' : source);
  }
  const app = ['format', '--stdin-filepath', 'app.ts'];
  write(
    '.editorconfig',
    '[*]\nend_of_line = crlf\n[*.ts]\nend_of_line = unset\nindent_style = tab\n[*.go]\nindent_style = tab\n'
  );
  expect(run(['format', '--write', 'app.ts'])).toMatchObject({
    status: 2,
    stderr: '.editorconfig: ultra-uni cannot format with useTabs true. Pass --profile to use one of its layouts\n',
  });
  expect(run(['format', 'main.go']).status).toBe(0);
  write('.oxfmtrc.json', '{"useTabs":false,"singleQuote":true,"printWidth":80}');
  expect(run(app, source)).toMatchObject({ status: 2, stderr: expect.stringContaining('printWidth 80') });
  write(
    'bunfig.toml',
    '[fmt]\nflavor = "oxfmt"\nprintWidth = 120\ntrailingComma = "es5"\nthreads = 2\nignorePatterns = ["skip.ts"]\n'
  );
  const stderr = 'bunfig.toml: ultra-uni does not read fmt.threads\n';
  expect(run(app, source)).toEqual({ status: 0, stdout: "export const s = 'text';\n", stderr });
  expect(run(['format', '--no-error-on-unmatched-pattern', 'skip.ts'])).toEqual({ status: 0, stdout: '', stderr });
  rmSync(path.join(cwd, '.oxfmtrc.json'));
  write('.editorconfig', '');
  write('bunfig.toml', '[fmt]\nsemi = true\n');
  expect(run(app, source)).toMatchObject({ status: 2, stderr: expect.stringContaining('printWidth 80') });
  write('bunfig.toml', '[install]\nexact = true\n');
  expect(run(app, source)).toEqual({ status: 0, stdout: 'export const s = "text";\n', stderr: '' });
});

test('uses the oxfmt width when EditorConfig disables wrapping', () => {
  writeNoWrapInputs();
  const check = ['format', '--check', 'app.ts', 'app.md', 'data.json'];
  expect(run(check)).toMatchObject({ status: 1, stderr: '' });
  write('bunfig.toml', '[fmt]\nflavor = "oxfmt"\n');
  expect(run(check)).toMatchObject({ status: 1, stderr: '' });
});

test('keeps files unchanged when Bun uses the disabled EditorConfig width', () => {
  writeNoWrapInputs();
  const script = ['format', '--write', 'app.ts'];
  write('bunfig.toml', '[fmt]\n');
  expect(run(script).status).toBe(2);
  expect(readFileSync(path.join(cwd, 'app.ts'), 'utf8')).toBe('const x=1\n');
  expect(run(['format', '--write', 'data.json', 'app.md']).stderr).toContain('Left 2 files as written');
  expect(readFileSync(path.join(cwd, 'data.json'), 'utf8')).toBe('{"x":1}');
  expect(readFileSync(path.join(cwd, 'app.md'), 'utf8')).toBe('# Title');
  write('bunfig.toml', '[fmt]\nprintWidth = 100\n');
  expect(run(script).status).toBe(0);
  expect(readFileSync(path.join(cwd, 'app.ts'), 'utf8')).toBe('const x = 1;\n');
});

function writeNoWrapInputs(): void {
  write('.editorconfig', 'root = true\n[*]\nmax_line_length = off\n');
  write('app.ts', 'const x=1\n');
  write('data.json', '{"x":1}');
  write('app.md', '# Title');
}

test('skips discovery of a disabled EditorConfig file', () => {
  mkdirSync(path.join(cwd, '.editorconfig'));
  write('app.js', 'const x=1\n');
  write('bunfig.toml', '[fmt]\nprintWidth = 100\neditorconfig = false\n');
  expect(run(['format', 'app.js'])).toEqual({ status: 1, stdout: 'app.js\n', stderr: '' });
});

test('reads the options of project checks from the nearest tsconfig.json and the files it extends', () => {
  const base = path.join(cwd, 'node_modules/@org/base');
  mkdirSync(base, { recursive: true });
  mkdirSync(path.join(cwd, 'pkg'));
  writeFileSync(
    path.join(base, 'tsconfig.json'),
    '\uFEFF{ "compilerOptions": { "strict": false, "module": "ESNext" } }'
  );
  writeFileSync(path.join(cwd, 'tsconfig.json'), '{ /* shared */ "extends": "@org/base", "compilerOptions": {}, }');
  writeFileSync(path.join(cwd, 'pkg/package.json'), '{"type":"module"}');
  writeFileSync(path.join(cwd, 'pkg/id.ts'), 'export function id(x) { return x; }\n');
  writeFileSync(path.join(cwd, 'pkg/app.ts'), "import { id } from './id';\nid(1);\n");
  const check = (args: string[] = []): string[] => {
    const { stdout } = spawnSync('node', [cli, 'lint', '--type-check', '--json', '.', ...args], {
      cwd: path.join(cwd, 'pkg'),
      encoding: 'utf8',
    });
    return (JSON.parse(stdout) as { code?: string }[]).flatMap(({ code }) => code ?? []);
  };
  expect(check()).toEqual([]);
  writeFileSync(path.join(cwd, 'strict.json'), '{"strict":true}');
  expect(check(['--project-config', '../strict.json'])).toEqual(['TS7006']);
  writeFileSync(path.join(cwd, 'pkg/tsconfig.json'), '{"compilerOptions":{"module":"NodeNext"}}');
  expect(check()).toEqual(['TS2835', 'TS7006']);
});

test('finds the configurations that packages export, name or link to', () => {
  write('id.ts', 'export function id(x) { return x; }\n');
  const loose = { compilerOptions: { strict: false } };
  write('node_modules/named/package.json', { name: 'named', tsconfig: './config/base.json' });
  write('node_modules/named/config/base.json', loose);
  write('node_modules/named/tsconfig.json', {});
  write('node_modules/exporting/package.json', { name: 'exporting', exports: { './app': './config/app.json' } });
  write('node_modules/exporting/config/app.json', loose);
  // An isolated installation keeps the dependencies of a package next to its real directory.
  write('node_modules/.store/linked/node_modules/linked/tsconfig.json', { extends: 'deeper' });
  write('node_modules/.store/linked/node_modules/deeper/tsconfig.json', loose);
  symlinkSync('.store/linked/node_modules/linked', path.join(cwd, 'node_modules/linked'));
  write('node_modules/conditional/package.json', {
    name: 'conditional',
    exports: { '.': { types: './config/base.json', require: './index.cjs' } },
  });
  write('node_modules/conditional/config/base.json', loose);
  write('node_modules/conditional/index.cjs', 'module.exports = {};\n');
  for (const name of ['named', 'exporting/app', 'linked', 'conditional']) {
    write('tsconfig.json', { extends: name });
    expect(run(['lint', '--type-check', 'id.ts'])).toEqual({ status: 0, stdout: '', stderr: '' });
  }
  write('tsconfig.json', { extends: 'missing' });
  expect(run(['lint', '--type-check', 'id.ts'])).toMatchObject({
    status: 2,
    stderr: expect.stringContaining('missing'),
  });
});

test('checks each file with the options of the TypeScript configuration that includes it', () => {
  const source = 'export function id(x) { return x; }\nexport const s: string = null;\n';
  for (const name of ['src/app.ts', 'src/app.test.ts', 'tool.ts', 'pkg/lib/index.ts']) write(name, source);
  write('src/use.ts', "import { id } from '../pkg/lib/index.js';\nid(1, 2);\n");
  write('tsconfig.json', {
    files: [],
    references: [{ path: './tsconfig.app.json' }, { path: './tsconfig.test.json' }],
  });
  const app = { include: ['src'], exclude: ['src/**/*.test.ts'], compilerOptions: { strict: false } };
  write('tsconfig.app.json', app);
  write('tsconfig.test.json', { include: ['src/**/*.test.ts'], compilerOptions: { noImplicitAny: false } });
  write('pkg/tsconfig.json', { compilerOptions: { strictNullChecks: false } });
  const { stdout } = run(['lint', '--type-check', '--json', '.']);
  const errors = (JSON.parse(stdout) as { file: string; code?: string }[]).filter(({ code }) => code);
  expect(errors.map(({ file, code }) => `${file} ${code}`)).toEqual([
    'pkg/lib/index.ts TS7006',
    'src/app.test.ts TS2322',
    'src/use.ts TS2554',
    'tool.ts TS7006',
    'tool.ts TS2322',
  ]);
});

function typeErrors(...args: string[]): string[] {
  const { status, stdout } = run(['lint', '--type-check', ...args]);
  const codes = stdout.match(/TS\d+/gu) ?? [];
  expect(status).toBe(codes.length > 0 ? 1 : 0);
  return codes;
}

test.skipIf(process.platform === 'win32')('refuses a pipe in place of a configuration', () => {
  write('app.ts', 'debugger;\n');
  write('.oxlintrc.json', { extends: ['./base.json'] });
  for (const { name, command } of [
    { name: 'base.json', command: 'lint' },
    { name: 'bunfig.toml', command: 'format' },
  ]) {
    expect(spawnSync('mkfifo', [path.join(cwd, name)]).status).toBe(0);
    expect(run([command, 'app.ts'])).toMatchObject({
      status: 2,
      stderr: expect.stringContaining('Expected a regular configuration file'),
    });
  }
});

test('looks up an exported TypeScript preset like TypeScript', () => {
  write('id.ts', 'export function id(x) { return x; }\n');
  write('tsconfig.json', { extends: ['preset', 'preset/configs/loose', 'preset/directory/loose.json'] });
  write('node_modules/preset/loose.json', { compilerOptions: { noImplicitAny: false } });
  write('node_modules/preset/index.cjs', '');
  const status = (root: unknown): number | null => {
    const exports = {
      '.': root,
      './configs/*': './strict/*.json',
      './configs/*se': { require: './index.cjs', default: ['./missing.json', './*se.json'] },
      './directory/': './missing/',
      './directory*': './*',
    };
    write('node_modules/preset/package.json', { exports, tsconfig: 'loose.json' });
    return run(['lint', '--type-check', 'id.ts']).status;
  };
  expect(status({ require: './index.cjs', types: './loose.json' })).toBe(0);
  expect(status({ 'types@>=5': './loose.json' })).toBe(0);
  expect(status({ node: './missing.json', default: './loose.json' })).toBe(0);
  expect(status('./loose.js')).toBe(0);
  expect(status('./missing.json')).toBe(2);
  write('node_modules/preset/package.json', { tsconfig: './loose.js' });
  write('node_modules/preset/loose.js', '');
  write('tsconfig.json', { extends: ['preset', 'preset/loose.js'] });
  expect(run(['lint', '--type-check', 'id.ts']).status).toBe(0);
  write('node_modules/preset.js/tsconfig.json', { compilerOptions: { noImplicitAny: false } });
  write('tsconfig.json', { extends: 'preset.js' });
  expect(run(['lint', '--type-check', 'id.ts']).status).toBe(0);
});

test('compares referenced TypeScript inputs with the case sensitivity of the host', () => {
  write('src/app.ts', 'export function id(x) { return x; }\n');
  write('tsconfig.json', { files: [], references: [{ path: './ref.json' }] });
  write('ref.json', { extends: './base.json', compilerOptions: { noImplicitAny: false } });
  write('base.json', { files: ['SRC/APP.ts'] });
  const matches = existsSync(path.join(cwd, 'SRC/APP.ts'));
  expect(typeErrors('src/app.ts')).toEqual(matches ? [] : ['TS7006']);
});

test('reads backslashes and excluded directories in a TypeScript configuration like TypeScript', () => {
  for (const name of ['src/test-utils', 'src/lib']) write(`${name}/id.ts`, 'export function id(x) { return x; }\n');
  write('tsconfig.json', { files: [], references: [{ path: String.raw`.\config\app.json` }] });
  write('config/app.json', { extends: String.raw`.\base.json`, include: ['../src'], exclude: ['../src/test-*'] });
  write('config/base.json', { compilerOptions: { strict: false } });
  const { stdout } = run(['lint', '--type-check', 'src']);
  expect(stdout.match(/^[^:]+(?=:.*TS7006)/gmu)).toEqual(['src/test-utils/id.ts']);
});

test('uses recognized libraries when the project targets a newer TypeScript version', () => {
  write('app.ts', "fetch('/');\n");
  write('.oxlintrc.json', { options: { typeAware: true } });
  write('tsconfig.json', { compilerOptions: { target: 'es2026', lib: ['es2026', 'dom'] } });
  const { status, stdout, stderr } = run(['lint', 'app.ts']);
  expect(status).toBe(0);
  expect(stdout).toContain(floatingPromise('app.ts', 1));
  expect(stderr).toBe('tsconfig.json: ultra-uni does not read "es2026" (TS6046)\n');
});

test('takes null in a TypeScript configuration for the default of an option', () => {
  write('id.ts', 'export function id(x) { return x; }\n');
  const inherited = { outDir: 'dist', lib: ['es2022'], noImplicitAny: false, strict: true };
  write('base.json', { compilerOptions: inherited });
  writeOptions('"outDir": null, "lib": null');
  expect(typeErrors('id.ts')).toEqual([]);
  writeOptions('"noImplicitAny": null');
  expect(typeErrors('id.ts')).toEqual(['TS7006']);
});

function writeOptions(text: string): void {
  const config = `{ "extends": "./base.json", "compilerOptions": { ${text} } }`;
  writeFileSync(path.join(cwd, 'tsconfig.json'), config);
}

function floatingPromise(file: string, line: number): string {
  return `${file}:${line}:1 warning typescript/no-floating-promises`;
}

test('reports the same in a project that is large enough for threads', () => {
  const source = 'export async function save(): Promise<void> {}\nsave();\ndebugger;\n';
  write('package.json', { type: 'module' });
  for (const [name, strict] of Object.entries({ loose: false, strict: true })) {
    write(`${name}/tsconfig.json`, { compilerOptions: { strict } });
    write(`${name}/a.ts`, source);
    write(`${name}/b.ts`, "import { save } from './a';\nsave();\nexport const text: string = null;\n");
  }
  const results = [['--type-aware'], ['--type-check']].map(
    (flags) => run(['lint', ...flags, 'loose', 'strict']).stdout
  );
  const expected = ['loose', 'strict'].flatMap((name) => [
    floatingPromise(`${name}/a.ts`, 2),
    `${name}/a.ts:3:1 warning no-debugger`,
    floatingPromise(`${name}/b.ts`, 2),
  ]);
  expect(results[0]!.match(/^\S+ \w+ [\w/-]+/gmu)).toEqual(expected);
  expect(results[1]!.match(/^\S+ \w+ [\w/-]+/gmu)).toEqual([...expected, 'strict/b.ts:3:14 error TS2322']);
  write('large.ts', `// ${'x'.repeat(200_000)}\n`);
  for (const [index, flag] of ['--type-aware', '--type-check'].entries()) {
    expect(run(['lint', flag, 'loose', 'strict', 'large.ts']).stdout).toBe(results[index]);
  }
});

test('takes undefined in a configuration module for a setting that is left out', () => {
  const source = 'debugger\n';
  write('app.js', source);
  const config = `{ extends: [{ options: { maxWarnings: 0 } }], options: { maxWarnings: undefined } }`;
  write('oxlint.config.ts', `export default ${config};\n`);
  expect(run(['lint', 'app.js']).status).toBe(1);
  write(
    'oxfmt.config.ts',
    "export default { semi: false, overrides: [{ files: ['*.js'], options: { semi: undefined } }] };\n"
  );
  expect(run(['format', '--write', 'app.js']).status).toBe(2);
  expect(readFileSync(path.join(cwd, 'app.js'), 'utf8')).toBe(source);
});

test('names plugins that only an override loads', () => {
  write('app.js', 'let used = 1;\nconsole.log(used);\n');
  write('.oxlintrc.json', { overrides: [{ files: ['*.js'], jsPlugins: ['./demo.js'] }] });
  expect(run(['lint', 'app.js']).stderr).toBe('.oxlintrc.json: ultra-uni does not load jsPlugins\n');
});

test('takes all but wildcards literally in the paths of a TypeScript configuration', () => {
  const names = ['(app)', 'app', 'a+(b)', 'a!b', '[id]', 'i', '{x,y}', 'x', '@(b)', 'b', '$c^'];
  for (const name of names) write(`src/${name}/id.ts`, 'export function id(x) { return x; }\n');
  write('tsconfig.json', { files: [], references: [{ path: './app.json' }] });
  const literal = names.filter((name) => /\W/u.test(name));
  const include = literal.map(
    (name, index) => [`src/${name}`, `src/${name}/**/*.ts`, ['src', name, '**', '*.ts'].join('\\')][index % 3]
  );
  write('app.json', { include, compilerOptions: { strict: false } });
  const { stdout } = run(['lint', '--type-check', 'src']);
  expect(stdout.match(/^src\/.*(?=\/id\.ts.*TS7006)/gmu)).toEqual(['src/app', 'src/b', 'src/i', 'src/x']);
});

test('gives options that a TypeScript configuration leaves out the defaults of TypeScript', () => {
  write('package.json', { type: 'module' });
  write('id.ts', 'export const id = (x: number) => x;\n');
  write('app.ts', "import { id } from './id';\nimport { id as same } from './id.ts';\nid(1);\nsame(1);\n");
  expect(typeErrors('.')).toEqual(['TS2835']);
  write('tsconfig.json', { compilerOptions: { target: 'es2022' } });
  expect(typeErrors('.')).toEqual(['TS5097']);
  write('tsconfig.json', { compilerOptions: { rewriteRelativeImportExtensions: true } });
  expect(typeErrors('.')).toEqual([]);
});

test('an explicit strict option replaces the strict options of a TypeScript configuration', () => {
  write('id.ts', 'export function id(x) { return x; }\nexport const s: string = null;\n');
  write('tsconfig.json', { compilerOptions: { noImplicitAny: false, strictNullChecks: true } });
  const codes = (config: object): string[] => {
    write('policy.json', config);
    return typeErrors('--project-config', 'policy.json', 'id.ts');
  };
  expect(codes({})).toEqual(['TS2322']);
  expect(codes({ strict: true })).toEqual(['TS7006', 'TS2322']);
  expect(codes({ strict: false })).toEqual([]);
  expect(codes({ strict: false, noImplicitAny: true })).toEqual(['TS7006']);
});

test('keeps rule severities per file when project rules run', () => {
  const source = 'export const load = async () => 1;\nload();\n';
  for (const name of ['a.ts', 'b.ts', 'c.ts']) writeFileSync(path.join(cwd, name), source);
  const rule = 'typescript/no-floating-promises';
  const overrides = [
    { files: ['b.ts'], rules: { [rule]: 'off' } },
    { files: ['c.ts'], rules: { [rule]: 'error' } },
  ];
  writeFileSync(path.join(cwd, '.oxlintrc.json'), JSON.stringify({ overrides }));
  const result = run(['lint', '--type-aware', '--json', '.']);
  expect(result.status).toBe(1);
  expect(JSON.parse(result.stdout)).toMatchObject([
    { file: 'a.ts', rule, severity: 'warning' },
    { file: 'c.ts', rule, severity: 'error' },
  ]);
});

test.each(['node', 'bun'])('gives the same ordered results when %s threads share the work', (runtime) => {
  const body = 'export function pick(a,b){if(!!a){return [a,b].map((x)=>({x,y:a}))}\nreturn b}\n';
  const names = Array.from({ length: 24 }, (_, index) => `file${String(index).padStart(2, '0')}.ts`);
  // The sizes differ so that later files finish before earlier ones.
  for (const [index, name] of names.entries()) {
    const copies = Array.from({ length: 40 + ((index * 7) % 24) * 10 }, (_, copy) => body.replace('pick', `f${copy}`));
    writeFileSync(path.join(cwd, name), copies.join(''));
  }
  writeFileSync(path.join(cwd, 'file05.ts'), Buffer.from([0xff]));
  const valid = names.filter((name) => name !== 'file05.ts');
  const linted = run(['lint', '.', '--fix'], '', runtime);
  expect(linted).toEqual({ status: 2, stdout: '', stderr: expect.stringMatching(/^file05\.ts: [^\n]+\n$/u) });
  const formatted = run(['format', '--write', '.'], '', runtime);
  expect(formatted).toMatchObject({ status: 2, stdout: valid.map((name) => `${name}\n`).join('') });
  for (const name of valid) {
    expect(readFileSync(path.join(cwd, name), 'utf8')).toMatch(/^export function f0\(a, b\) \{\n {2}if \(a\) \{\n/u);
  }
  expect(run(['format', ...valid], '', runtime)).toEqual({ status: 0, stdout: '', stderr: '' });
});

test.each(['node', 'bun'])('distributes files among threads in %s', (runtime) => {
  const names = Array.from({ length: 12 }, (_, index) => `file${index}.ts`);
  for (const name of names) writeFileSync(path.join(cwd, name), 'let x=1');
  writeFileSync(path.join(cwd, 'file9.ts'), Buffer.from([0xff]));
  // The main thread reads slowly, so it asks for help and cannot finish the queue alone.
  writeFileSync(
    path.join(cwd, 'main.mjs'),
    `import fs from 'node:fs';
import { syncBuiltinESMExports } from 'node:module';
import os from 'node:os';
const { readFileSync } = fs;
os.availableParallelism = () => 4;
let count = 0;
fs.readFileSync = (file, ...rest) => {
  if (/file\\d+\\.ts$/u.test(String(file))) {
    count++;
    Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 200);
  }
  return readFileSync(file, ...rest);
};
syncBuiltinESMExports();
process.argv.splice(1, 1, ${JSON.stringify(cli)});
process.on('exit', () => fs.writeFileSync('count.txt', String(count)));
await import(${JSON.stringify(cli)});
`
  );
  const { status, stdout, stderr } = spawnSync(runtime, ['main.mjs', 'format', ...names], { cwd, encoding: 'utf8' });
  expect(status).toBe(2);
  expect(stdout.trim().split('\n')).toEqual(names.filter((name) => name !== 'file9.ts').toSorted());
  expect(stderr).toMatch(/^file9\.ts: [^\n]+\n$/u);
  expect(Number(readFileSync(path.join(cwd, 'count.txt'), 'utf8'))).toBeLessThan(names.length / 2);
});
