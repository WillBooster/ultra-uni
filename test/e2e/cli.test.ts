import { spawnSync } from 'node:child_process';
import {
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

function run(args: string[], input = '', runtime = 'node'): { status: number | null; stdout: string; stderr: string } {
  const { status, stdout, stderr } = spawnSync(runtime, [cli, ...args], { cwd, input, encoding: 'utf8' });
  return { status, stdout, stderr };
}

test('requires an explicit selection and refuses symlink arguments', () => {
  const file = path.join(cwd, 'app.ts');
  writeFileSync(file, 'let x=1');
  symlinkSync(file, path.join(cwd, 'link.ts'));
  symlinkSync(cwd, path.join(cwd, 'link'));
  for (const args of [[], ['link.ts'], ['link/'], ['app.ts/'], ['app.ts//']]) {
    expect(run(['format', '--write', ...args]).status).toBe(2);
  }
  expect(run(['format', file, 'app.ts'])).toEqual({ status: 1, stdout: 'app.ts\n', stderr: '' });
  expect(readFileSync(file, 'utf8')).toBe('let x=1');
  expect(run(['format', '--write', file]).status).toBe(0);
  expect(run(['format', '--check', file]).status).toBe(0);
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
  const types = run([...args, '--type-aware', '--type-check', '-A', 'all']);
  expect(types.status).toBe(1);
  expect(JSON.parse(types.stdout)).toMatchObject([typeError]);
  const quiet = run(['lint', '.', '--type-aware', '--type-check', '--quiet']);
  expect(quiet.stdout).toMatch(/^app\.ts:3:14 error TS2322 [^\n]+\n$/u);
});

test('allowing all rules keeps syntax errors and prevents writes and warning counts', () => {
  const source = 'if (!!ready) run();\n';
  writeFileSync(path.join(cwd, 'app.js'), source);
  const args = ['lint', '--allow', 'all', '--deny-warnings', '--fix', '--json', '.'];
  expect(run(args)).toMatchObject({ status: 0, stdout: '[]\n' });
  expect(readFileSync(path.join(cwd, 'app.js'), 'utf8')).toBe(source);
  writeFileSync(path.join(cwd, 'bad.json'), '{');
  const syntax = run(args);
  expect(syntax.status).toBe(1);
  expect(JSON.parse(syntax.stdout)).toMatchObject([{ file: 'bad.json', rule: 'syntax-error' }]);
});

const clockArgs = ['lint', '--json', 'app.ts', '--load-declarations'];
const clockMethod = { file: 'app.ts', rule: 'typescript/unbound-method' };
const clockMismatch = [clockMethod, { file: 'app.ts', code: 'TS2322' }];

test('loads installed declarations only when requested for project checks', () => {
  clockProject();
  expect(run(clockArgs).status).toBe(2);
  expect(JSON.parse(run(['lint', '--json', 'app.ts', '--type-check']).stdout)).toMatchObject([{ code: 'TS2307' }]);
  expect(JSON.parse(run([...clockArgs, '--type-aware'], '', 'bun').stdout)).toMatchObject([clockMethod]);
});

test('resolves linked packages even when their entry is also selected', () => {
  clockProject();
  for (const paths of [[], ['packages/time/types/index.d.ts']]) {
    const result = run([...clockArgs, '--type-check', ...paths]);
    expect(result.status).toBe(1);
    expect(JSON.parse(result.stdout)).toMatchObject(clockMismatch);
  }
});

test('keeps installed declarations out of lint and fixes', () => {
  const { dependency, declaration } = clockProject();
  const result = run([...clockArgs, '--type-check', '--fix-dangerously']);
  expect(JSON.parse(result.stdout)).toMatchObject(clockMismatch);
  expect(readFileSync(dependency, 'utf8')).toBe(declaration);
  expect(run(['lint', '--fix-dangerously', dependency]).status).toBe(0);
  expect(readFileSync(dependency, 'utf8')).toBe(declaration.replace('String', 'string'));
});

test('reads updated installed declarations even for cached importers', () => {
  const { dependency } = clockProject();
  const args = [...clockArgs, '--type-check', '--cache'];
  expect(JSON.parse(run(args).stdout)).toMatchObject(clockMismatch);
  writeFileSync(dependency, 'export declare class Clock { now(): string }\n');
  const cached = runWithCachedInputs(args);
  expect(cached).toMatchObject({ status: 0, stderr: '' });
  expect(JSON.parse(cached.stdout)).toMatchObject([clockMethod]);
});

function clockProject(): { dependency: string; declaration: string } {
  const modules = path.join(cwd, 'node_modules');
  const pkg = path.join(cwd, 'packages/time');
  mkdirSync(path.join(modules, '@demo'), { recursive: true });
  symlinkSync(pkg, path.join(modules, '@demo/time'));
  mkdirSync(path.join(pkg, 'types'), { recursive: true });
  writeFileSync(
    path.join(pkg, 'package.json'),
    JSON.stringify({ exports: { './clock': { types: './types/index.d.ts' } } })
  );
  writeFileSync(path.join(pkg, 'types/index.d.ts'), "export { Clock } from './clock.js';\n");
  const dependency = path.join(pkg, 'types/clock.d.ts');
  const declaration = 'export declare class Clock { now(): number }\nexport declare const zone: String;\n';
  writeFileSync(dependency, declaration);
  writeFileSync(
    path.join(cwd, 'app.ts'),
    `import { Clock } from '@demo/time/clock';
export const read = new Clock().now;
export const text: string = new Clock().now();
`
  );
  return { dependency, declaration };
}

test('inherits methods from interfaces merged with classes in installed Node declarations', () => {
  const node = path.join(cwd, 'node_modules/@types/node');
  mkdirSync(node, { recursive: true });
  writeFileSync(path.join(node, 'package.json'), JSON.stringify({ types: 'index.d.ts' }));
  writeFileSync(
    path.join(node, 'index.d.ts'),
    `declare module "node:events" {
  class EventEmitter {}
  interface EventEmitter extends Events {}
  interface Events { once(name: string, callback: () => void): this; emit(name: string): boolean }
}`
  );
  writeFileSync(path.join(cwd, 'queue.ts'), fixture('linkinator-queue.ts'));
  const args = ['lint', '--type-check', '--load-declarations', '--json', 'queue.ts'];
  const findings = JSON.parse(run(args).stdout);
  for (const line of [52, 72]) {
    expect(findings).not.toContainEqual(
      expect.objectContaining({ code: 'TS2339', start: expect.objectContaining({ line }) })
    );
  }
});

test('uses installed runtime declarations for JSX without an explicit React import', () => {
  const react = path.join(cwd, 'node_modules/@types/react');
  mkdirSync(react, { recursive: true });
  for (const name of ['index', 'global', 'jsx-runtime']) {
    writeFileSync(path.join(react, `${name}.d.ts`), fixture(`definitely-typed-react-${name}.d.ts`));
  }
  writeFileSync(path.join(cwd, 'App.tsx'), fixture('nono-not-found.tsx'));
  writeFileSync(path.join(cwd, 'options.json'), JSON.stringify({ moduleResolution: 'bundler' }));
  const args = ['lint', '--type-check', '--project-config', 'options.json', '--json', 'App.tsx'];
  const missing = expect.objectContaining({ code: 'TS7026' });
  expect(JSON.parse(run(args).stdout)).toContainEqual(missing);
  args.push('--load-declarations');
  expect(JSON.parse(run(args).stdout)).not.toContainEqual(missing);
  writeFileSync(
    path.join(react, 'index.d.ts'),
    'export namespace JSX { interface IntrinsicElements { div: { className: number } } }\n'
  );
  expect(JSON.parse(run(args).stdout)).toContainEqual(
    expect.objectContaining({ code: 'TS2322', start: { line: 6, column: 10 } })
  );
});

function fixture(name: string): Buffer {
  return readFileSync(path.join(root, 'test/fixtures/oss', name));
}

test('keeps imports and other diagnostics when generated data exceeds the declaration parser stack', () => {
  const pkg = path.join(cwd, 'node_modules/count');
  mkdirSync(pkg, { recursive: true });
  writeFileSync(path.join(pkg, 'package.json'), JSON.stringify({ types: 'index.d.ts' }));
  writeFileSync(path.join(pkg, 'index.d.ts'), 'export declare const count: number;\n');
  const nested = '['.repeat(2000) + '1' + ']'.repeat(2000);
  writeFileSync(
    path.join(cwd, 'deep.ts'),
    `import { count } from 'count'; export const data = ${nested}; export const text: string = count;\n`
  );
  writeFileSync(path.join(cwd, 'other.ts'), 'export const value: string = 1;\n');
  const result = run(['lint', '--type-check', '--load-declarations', '--json', '.']);
  expect(result.status).toBe(1);
  expect(JSON.parse(result.stdout)).toMatchObject([
    { file: 'deep.ts', code: 'TS2322' },
    { file: 'other.ts', code: 'TS2322' },
  ]);
});

test('resolves nested packages from each importer and follows explicit declaration references', () => {
  for (const [root, type] of [
    ['.', 'string'],
    ['sub', 'number'],
  ] as const) {
    const pkg = path.join(cwd, root, 'node_modules/demo');
    mkdirSync(pkg, { recursive: true });
    writeFileSync(path.join(pkg, 'package.json'), JSON.stringify({ types: './types.d.ts' }));
    writeFileSync(path.join(pkg, 'types.d.ts'), `export declare const value: ${type};\n`);
    writeFileSync(
      path.join(cwd, root, 'app.ts'),
      `import { value } from 'demo'; export const result: ${type} = value;\n`
    );
  }
  const types = path.join(cwd, 'node_modules/@types/local');
  mkdirSync(types, { recursive: true });
  writeFileSync(path.join(types, 'package.json'), JSON.stringify({ types: 'index.d.ts' }));
  writeFileSync(path.join(types, 'index.d.ts'), '/// <reference path="./globals.d.ts" />\n');
  writeFileSync(path.join(types, 'globals.d.ts'), 'declare const count: number;\n');
  const node = path.join(cwd, 'node_modules/@types/node');
  mkdirSync(node);
  writeFileSync(path.join(node, 'package.json'), JSON.stringify({ types: 'index.d.ts' }));
  writeFileSync(path.join(node, 'index.d.ts'), "declare module 'node:os' { export function cpus(): unknown[]; }\n");
  writeFileSync(
    path.join(cwd, 'globals.ts'),
    `/// <reference types="local" />
import { cpus } from 'node:os';
export const result: number = count;
export const cores = cpus();
`
  );
  const result = run(['lint', '--type-check', '--load-declarations', '--json', '.']);
  expect(result).toEqual({ status: 0, stdout: '[]\n', stderr: '' });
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
  const source = fixture('blog-project-FutureSelfCard.tsx');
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

function runWithCachedInputs(args: string[]): { status: number | null; stderr: string; stdout: string } {
  const probe = `
    import { registerHooks } from 'node:module';
    import { pathToFileURL } from 'node:url';
    registerHooks({
      load(url, context, next) {
        if (!url.endsWith('/dist/node.js')) return next(url, context);
        return {
          shortCircuit: true,
          format: 'module',
          source: "export * from './node.js?real'; export function format() { throw Error('cache miss') } export { format as lint }",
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
  writeFileSync(path.join(cwd, 'b.ts'), load.replace('  const item', '  notify();\n  const item'));
  expect(run(['clones', '.']).stdout).toContain('redundantLines');
  expect(run(['clones', '--max-gap-tokens', '0', '.'])).toMatchObject({ status: 0, stdout: '[]\n' });
  for (const value of ['0', '-1', 'x']) {
    expect(run(['clones', `--min-tokens=${value}`, '.'])).toMatchObject({ status: 2, stdout: '' });
  }
  writeFileSync(path.join(cwd, 'c.ts'), Buffer.from([0xff]));
  expect(run(['clones', '.'])).toMatchObject({ status: 2, stdout: '' });
});

test('keys format cache by sorting options and sorts only package manifests', () => {
  const input = 'import z from "z";\nimport a from "a";\n';
  const file = path.join(cwd, 'app.ts');
  writeFileSync(file, input);
  const args = ['format', '--cache', 'app.ts'];
  expect(run(args).status).toBe(0);
  expect(run([...args, '--sort-imports']).status).toBe(1);
  expect(run([...args, '--sort-imports', '--write']).status).toBe(0);
  expect(readFileSync(file, 'utf8')).toBe('import a from "a";\nimport z from "z";\n');
  const json = '{"version":"1","name":"x"}';
  const stdin = ['format', '--sort-package-json', '--stdin-filepath'];
  expect(run([...stdin, 'package.json'], json).stdout).toBe('{\n  "name": "x",\n  "version": "1"\n}\n');
  const manifest = readFileSync(new URL('../fixtures/oss/better-auth-api-key-package.json', import.meta.url), 'utf8');
  const expected = run([...stdin, 'package.json'], manifest).stdout;
  expect(run([...stdin, 'src/package.json'], manifest)).toMatchObject({ status: 0, stdout: expected });
  expect(run([...stdin, String.raw`src\package.json`], manifest)).toMatchObject({ status: 0, stdout: expected });
  expect(run([...stdin, 'data.json'], json).stdout).toBe('{\n  "version": "1",\n  "name": "x"\n}\n');
});
