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
    stdout: 'changed app.ts: 1\nchanged library/keep.generated.ts: 1\nchanged library/main.ts: 1\n',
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
  expect(result).toEqual({ status: 0, stdout: 'changed inner/src/ok.py: 1\nchanged outer.ts: 1\n', stderr: '' });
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
  expect(run(['lint', '.', ...filters, ...patterns], '', 'bun')).toEqual({
    status: 0,
    stdout: `a.js
 no-debugger [unsafe fix] 1: Remove the \`debugger\` statement
b.ts
 no-debugger [unsafe fix] 1
2 warnings
`,
    stderr: '',
  });
  expect(run(['measure', '.', '--language', 'python']).status).toBe(2);
  expect(run(['lint', '.', '--language', 'unknown', '--no-error-on-unmatched-pattern']).status).toBe(2);
  expect(run(['lint', '--no-error-on-unmatched-pattern', ...patterns, 'g.js'])).toEqual({
    status: 0,
    stdout: '',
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
  const args = ['lint', '--quiet', '.', '--max-warnings'];
  expect(run([...args, '2'])).toEqual({ status: 0, stdout: '', stderr: '' });
  expect(run([...args, '1'])).toEqual({ status: 1, stdout: '2 warnings, over --max-warnings 1\n', stderr: '' });
  expect(run([...args, '1.5']).status).toBe(2);
  writeFileSync(path.join(cwd, 'err.json'), '{');
  expect(run([...args, '2'])).toMatchObject({
    status: 1,
    stdout: expect.stringMatching(/^err\.json\n error syntax-error [^\n]+\n1 error, 2 warnings\n$/u),
  });
});

test('prints errors before warnings up to the limit while counting every finding', () => {
  writeFileSync(path.join(cwd, 'a.js'), 'debugger;\n'.repeat(201));
  writeFileSync(path.join(cwd, 'b.json'), '{');
  const result = run(['lint', '.', '--max-warnings', '200']);
  expect(result.status).toBe(1);
  expect(result.stdout).toMatch(/^b\.json\n error syntax-error [^\n]+\na\.js\n/u);
  expect(result.stdout).toContain(' 198, 199: Remove');
  expect(result.stdout).toMatch(/\n1 error, 201 warnings, over --max-warnings 200, 2 more with --limit 202\n$/u);
  expect(run(['lint', '.', '--limit', '202']).stdout).toContain(' 200, 201: Remove');
  expect(run(['lint', '.', '--limit', '1']).stdout).not.toContain('a.js');
});

test('states a message once and keeps the names, columns and fixability of each finding', () => {
  writeFileSync(
    path.join(cwd, 'a.ts'),
    `import { one as one, two as two, three } from './b.js';
export const all = [one, two, three], n: number = 'x', s: string = 1;
export function f(a: number, b: number) {}
`
  );
  writeFileSync(
    path.join(cwd, 'b.ts'),
    "export const [one, two, three]: string[] = [];\nexport const m: number = 'y';\n"
  );
  expect(run(['lint', '--type-check', '.'])).toEqual({
    status: 1,
    stdout: `a.ts
 error TS2322 2:39 \`"x"\` number, 2:56 \`1\` string: Cannot assign '$1' to '$2'.
 no-useless-rename [safe fix] 1 one, 1 two: This renames \`$1\` to itself; write \`$1\` once
 no-unused-vars [unsafe fix] 3 a, 3:30 b: The parameter \`$1\` is never used; remove it or start its name with \`_\`
b.ts
 error TS2322 2:14 \`"y"\` number
3 errors, 4 warnings, 2 fixable with --fix
`,
    stderr: '',
  });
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
  const args = ['lint', '.'];
  const aware = run([...args, '--type-aware']);
  expect(aware.status).toBe(0);
  expect(rules(aware.stdout)).toEqual(['typescript/unbound-method', 'no-debugger']);
  expect(run([...args, '--type-aware', '--max-warnings', '1']).status).toBe(1);
  const checked = run([...args, '--type-check'], '', 'bun');
  expect(checked.status).toBe(1);
  expect(rules(checked.stdout)).toEqual(['error TS2322', 'typescript/unbound-method', 'no-debugger']);
  const types = run([...args, '--type-aware', '--type-check', '-A', 'all']);
  expect(types.status).toBe(1);
  expect(rules(types.stdout)).toEqual(['error TS2322']);
  const quiet = run([...args, '--type-aware', '--type-check', '--quiet']);
  expect(quiet.stdout).toMatch(/^app\.ts\n error TS2322 3:14: [^\n]+\n1 error, 2 warnings\n$/u);
});

test('allowing all rules keeps syntax errors and prevents writes and warning counts', () => {
  const source = 'if (!!ready) run();\n';
  writeFileSync(path.join(cwd, 'app.js'), source);
  const args = ['lint', '--allow', 'all', '--deny-warnings', '--fix', '.'];
  expect(run(args)).toMatchObject({ status: 0, stdout: '' });
  expect(readFileSync(path.join(cwd, 'app.js'), 'utf8')).toBe(source);
  writeFileSync(path.join(cwd, 'bad.json'), '{');
  const syntax = run(args);
  expect(syntax.status).toBe(1);
  expect(rules(syntax.stdout)).toEqual(['error syntax-error']);
});

const clockArgs = ['lint', 'app.ts', '--load-declarations'];
const clockMethod = 'typescript/unbound-method';
const clockMismatch = ['error TS2322', clockMethod];

test('loads installed declarations only when requested for project checks', () => {
  clockProject();
  expect(run(clockArgs).status).toBe(2);
  expect(rules(run(['lint', 'app.ts', '--type-check']).stdout)).toEqual(['error TS2307']);
  expect(rules(run([...clockArgs, '--type-aware'], '', 'bun').stdout)).toEqual([clockMethod]);
});

test('resolves linked packages even when their entry is also selected', () => {
  clockProject();
  for (const paths of [[], ['packages/time/types/index.d.ts']]) {
    const result = run([...clockArgs, '--type-check', ...paths]);
    expect(result.status).toBe(1);
    expect(rules(result.stdout)).toEqual(clockMismatch);
  }
});

test('keeps installed declarations out of lint and fixes', () => {
  const { dependency, declaration } = clockProject();
  const result = run([...clockArgs, '--type-check', '--fix-dangerously']);
  expect(rules(result.stdout)).toEqual(clockMismatch);
  expect(readFileSync(dependency, 'utf8')).toBe(declaration);
  expect(run(['lint', '--fix-dangerously', dependency]).status).toBe(0);
  expect(readFileSync(dependency, 'utf8')).toBe(declaration.replace('String', 'string'));
});

test('reads updated installed declarations even for cached importers', () => {
  const { dependency } = clockProject();
  const args = [...clockArgs, '--type-check', '--cache'];
  expect(rules(run(args).stdout)).toEqual(clockMismatch);
  writeFileSync(dependency, 'export declare class Clock { now(): string }\n');
  const cached = runWithCachedInputs(args);
  expect(cached).toMatchObject({ status: 0, stderr: '' });
  expect(rules(cached.stdout)).toEqual([clockMethod]);
});

test('groups the messages of a rule and states a message once whether or not it has a fix', () => {
  writeFileSync(
    path.join(cwd, 'app.js'),
    `export function run({ value: value }, param) {
  debugger;
  const unused = 1;
  return value;
}
export const pick = ({ value /* kept */: value }) => value;
export function last(other, _other) {}
`
  );
  expect(run(['lint', 'app.js']).stdout).toBe(`app.js
 no-useless-rename [safe fix] 1: This renames \`value\` to itself; write \`value\` once
 no-useless-rename 6
 no-unused-vars#1 [unsafe fix] 1 param: The parameter \`$1\` is never used; remove it or start its name with \`_\`
 no-unused-vars#1 7:22 other
 no-unused-vars#2 [unsafe fix] 3: \`unused\` is never used; remove it
 no-debugger [unsafe fix] 2: Remove the \`debugger\` statement
6 warnings, 1 fixable with --fix
`);
});

test('keeps line breaks in the code that a message quotes', () => {
  writeFileSync(
    path.join(cwd, 'app.ts'),
    'declare function read(key: string): { id: number } | null;\nread(`a\n b`).id;\nread(`a b`).id;\n'
  );
  expect(run(['lint', '--type-check', '-A', 'all', 'app.ts']).stdout).toBe(
    String.raw`app.ts
 error TS2531 2 "read(\`a\n b\`)", 4 "read(\`a b\`)": '$1' is possibly 'null'.
2 errors
`.replaceAll('\\`', '`')
  );
});

test('orders files alike with and without project checks and offers only fixes that the command accepts', () => {
  writeFileSync(path.join(cwd, 'a.txt'), 'text  \n');
  writeFileSync(path.join(cwd, 'b.ts'), 'import { a as a } from "./x";\nexport const b = a;\n');
  writeFileSync(path.join(cwd, 'c.txt'), 'text  \n');
  const result = run(['lint', '.']);
  expect(result.stdout).toMatch(/^a\.txt\n.*\nb\.ts\n.*\nc\.txt\n.*\n3 warnings, 1 fixable with --fix\n$/u);
  expect(run(['lint', '--type-aware', '.'])).toEqual(result);
  const input = readFileSync(path.join(cwd, 'b.ts'), 'utf8');
  expect(run(['lint', '--stdin-filepath', 'b.ts'], input).stdout).toMatch(/\[safe fix\] .*\n1 warning\n$/u);
});

test('prints the column of a finding that could be at another name in its line', () => {
  for (const [line, column] of [
    ['export const string: S = get(), number = get();', 14],
    ['export const string = get(), number: S = get();', 30],
  ]) {
    writeFileSync(path.join(cwd, 'app.ts'), `type S = string; declare function get(): number;\n${line}\n`);
    expect(run(['lint', '--type-check', '-A', 'all', 'app.ts']).stdout).toContain(` error TS2322 2:${column}: `);
  }
});

test('tells a name that looks like a placeholder from the names of other findings', () => {
  const declarations = ['const $1 = 2;', 'const alpha = 1;', 'const beta = 2;'];
  const text = '`$1` is never used; remove it';
  const file = path.join(cwd, 'app.js');
  writeFileSync(file, [...declarations, 'export {};', ''].join('\n'));
  expect(run(['lint', 'app.js']).stdout).toBe(`app.js
 no-unused-vars#1 [unsafe fix] 1:7: ${text}
 no-unused-vars#2 [unsafe fix] 2 alpha, 3 beta: ${text}
3 warnings
`);
  writeFileSync(file, [...declarations.toReversed(), 'export {};', ''].join('\n'));
  expect(run(['lint', 'app.js']).stdout).toBe(`app.js
 no-unused-vars#1 [unsafe fix] 1 beta, 2 alpha: ${text}
 no-unused-vars#2 [unsafe fix] 3:7: ${text}
3 warnings
`);
});

/** The severity and rule of each message in the output of `lint`. */
function rules(stdout: string): string[] {
  return Array.from(stdout.matchAll(/^ ((?:error )?[^ #]+)/gmu), ([, rule = '']) => rule);
}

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
  const { stdout } = run(['lint', '--type-check', '--load-declarations', 'queue.ts']);
  expect(stdout).toContain('queue.ts\n');
  expect(stdout).not.toMatch(/^ error TS2339.* (?:52|72)\b/mu);
});

test('uses installed runtime declarations for JSX without an explicit React import', () => {
  const react = path.join(cwd, 'node_modules/@types/react');
  mkdirSync(react, { recursive: true });
  for (const name of ['index', 'global', 'jsx-runtime']) {
    writeFileSync(path.join(react, `${name}.d.ts`), fixture(`definitely-typed-react-${name}.d.ts`));
  }
  writeFileSync(path.join(cwd, 'App.tsx'), fixture('nono-not-found.tsx'));
  writeFileSync(path.join(cwd, 'options.json'), JSON.stringify({ moduleResolution: 'bundler' }));
  const args = ['lint', '--type-check', '--project-config', 'options.json', 'App.tsx'];
  const missing = 'error TS7026';
  expect(rules(run(args).stdout)).toContain(missing);
  args.push('--load-declarations');
  const loaded = rules(run(args).stdout);
  expect(loaded).toContain('error TS2307');
  expect(loaded).not.toContain(missing);
  writeFileSync(
    path.join(react, 'index.d.ts'),
    'export namespace JSX { interface IntrinsicElements { div: { className: number } } }\n'
  );
  expect(run(args).stdout).toMatch(/^ error TS2322 6:10\b/mu);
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
  const result = run(['lint', '--type-check', '--load-declarations', '.']);
  expect(result.status).toBe(1);
  expect(result.stdout).toMatch(/^deep\.ts\n error TS2322 [^\n]+\nother\.ts\n error TS2322 [^\n]+\n2 errors\n$/u);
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
  const result = run(['lint', '--type-check', '--load-declarations', '.']);
  expect(result).toEqual({ status: 0, stdout: '', stderr: '' });
});

test('honors the configured equality mode and severity', () => {
  writeFileSync(path.join(cwd, 'app.ts'), 'export const ok = x != null && x == y;\n');
  writeFileSync(path.join(cwd, 'rules.json'), JSON.stringify({ rules: { eqeqeq: ['error', 'smart'] } }));
  const result = run(['lint', '--config', 'rules.json', 'app.ts']);
  expect(result.status).toBe(1);
  expect(result.stdout).toMatch(/^app\.ts\n error eqeqeq \[unsafe fix\] 1:34: [^\n]+\n1 error\n$/u);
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
  const args = ['lint', '.', '--fix', '--project-config', 'options.json'];
  writeFileSync(config, JSON.stringify({ rules: { 'no-debugger': 'off' } }));
  expect(run([...args, '--type-aware']).status).toBe(2);
  expect(readFileSync(file, 'utf8')).toBe(source);
  writeFileSync(config, JSON.stringify({ rules: { 'typescript/unbound-method': 'error' } }));
  expect(run(args).status).toBe(2);
  const result = run([...args, '--type-check']);
  expect(result.status).toBe(1);
  expect(result.stdout).toMatch(
    /^changed app\.ts: 3\napp\.ts\n error typescript\/unbound-method 3:29: [^\n]+\n1 error\n$/u
  );
  expect(readFileSync(file, 'utf8')).toContain('if (clock) setTimeout(clock.now, 1);');
});

test('uses only selected project inputs and skips project diagnostics when input fails', () => {
  writeFileSync(path.join(cwd, 'score.ts'), 'export const score = 1;\n');
  writeFileSync(path.join(cwd, 'app.ts'), "import { score } from './score'; export const value = score;\n");
  writeFileSync(path.join(cwd, 'package.json'), '{"type":"module"}\n');
  const args = ['lint', '--type-check'];
  expect(run([...args, 'score.ts', 'app.ts'])).toEqual({ status: 0, stdout: '', stderr: '' });
  expect(rules(run([...args, '.']).stdout)).toEqual(['error TS2835']);
  writeFileSync(path.join(cwd, 'broken.ts'), Buffer.from([0xff]));
  expect(run([...args, '.'])).toMatchObject({ status: 2, stdout: '' });
  expect(run([...args, '--stdin-filepath', 'app.ts']).status).toBe(2);
  expect(run([...args, cli]).status).toBe(2);
});

test('reports the edited source and requires explicit permission for unsafe fixes', () => {
  const file = path.join(cwd, 'app.ts');
  const before = 'const unused = 1;\nexport const n: number = false;\n';
  writeFileSync(file, before);
  const args = ['lint', '--type-check', 'app.ts'];
  expect(run([...args, '--fix']).status).toBe(1);
  expect(readFileSync(file, 'utf8')).toBe(before);
  const result = run([...args, '--fix-dangerously'], '', 'bun');
  expect(readFileSync(file, 'utf8')).toBe('export const n: number = false;\n');
  expect(result.stdout).toMatch(/^changed app\.ts: after 0 \(-1\)\napp\.ts\n error TS2322 1:14: [^\n]+\n1 error\n$/u);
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
  const result = run(['lint', '--type-check', '--quiet', 'App.TSX']);
  expect(result.status).toBe(1);
  expect(result.stdout).toMatch(/^App\.TSX\n error TS2307[^ ]* 1:19 /u);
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
  const args = ['lint', '--config', 'rules.json', '--fix', 'app.ts'];
  const result = run(args);
  expect(result.status).toBe(1);
  expect(result.stdout).toMatch(/^changed app\.ts: 1\napp\.ts\n error eqeqeq \[unsafe fix\] 2:7: [^\n]+\n1 error\n$/u);
  expect(readFileSync(file, 'utf8')).toBe('if (ready) debug();\nif (x == y) debug();\n');
  expect(run([...args, '--unsafe'])).toEqual({ status: 0, stdout: 'changed app.ts: 2\n', stderr: '' });
  expect(readFileSync(file, 'utf8')).toContain('x === y');
});

test.each(['node', 'bun'])('supports editor input and warning policy in %s', (runtime) => {
  const stdin = ['--stdin-filepath', 'app.js'];
  expect(run(['format', ...stdin], 'let x=1', runtime)).toEqual({ status: 0, stdout: 'let x = 1;\n', stderr: '' });
  expect(run(['lint', ...stdin], 'debugger;', runtime).status).toBe(0);
  expect(run(['lint', '--deny-warnings', ...stdin], 'debugger;', runtime)).toMatchObject({
    status: 1,
    stdout: expect.stringContaining('app.js\n no-debugger'),
  });
});

test('sums counts and takes the deepest nesting across files', () => {
  writeFileSync(path.join(cwd, 'one.py'), 'def f(x):\n    if x: return 1\n');
  writeFileSync(path.join(cwd, 'two.py'), 'def g(x):\n    if x: return 2\n');
  const result = run(['measure', 'one.py', 'two.py', './two.py']);
  expect(result).toEqual({
    status: 0,
    stdout: 'functions 2, cyclomatic 6, cognitive 2, ncss 6, max nesting 1\n',
    stderr: '',
  });
});

test('names the functions worth splitting and their costliest blocks', () => {
  writeFileSync(path.join(cwd, 'a.js'), branches('small', 7) + branches('large', 8));
  writeFileSync(path.join(cwd, 'b.js'), `function outer() {\n${branches('inner', 9)}}\n`);
  writeFileSync(path.join(cwd, 'notes.md'), '# Notes\n');
  const { stdout } = run(['measure', '.']);
  expect(stdout.split('\n').slice(1)).toEqual([
    'split functions of cognitive complexity over 15, at their costliest blocks:',
    'b.js:2-14 inner 19: 4 (2), 5 (2), 6 (2)',
    'a.js:12-23 large 17: 14 (2), 15 (2), 16 (2)',
    '',
  ]);
  expect(run(['measure', '--limit', '1', '.']).stdout).toContain('(1 more with --limit 2)');
  const listed = (source: string): string[] =>
    [...run(['measure', '--stdin-filepath', 'c.js'], source).stdout.matchAll(/^c\.js:\S+ (\w+)/gmu)].map(
      ([, name = '']) => name
    );
  expect(listed(nest('outer', 8, nest('middle', 8, nest('inner', 16, ''))))).toEqual(['outer', 'inner']);
  expect(listed(nest('outer', 2, nest('middle', 2, nest('inner', 16, ''))))).toEqual(['inner']);
});

function nest(name: string, count: number, body: string): string {
  return `function ${name}(x) {\n${'  if (x) x();\n'.repeat(count)}${body}}\n`;
}

function branches(name: string, count: number): string {
  return `function ${name}(x) {\n  for (const y of x) {\n${'    if (y) y();\n'.repeat(count)}  }\n}\n`;
}

test('locates the syntax errors that prevent formatting and leaves the file alone', () => {
  const file = path.join(cwd, 'app.js');
  const source = 'const a = 1;\nif (a {\n  b();\n}\n';
  writeFileSync(file, source);
  for (const args of [['app.js'], ['--write', 'app.js'], ['--stdin-filepath', 'app.js']]) {
    const result = run(['format', ...args], source);
    expect(result).toMatchObject({ status: 2, stdout: '' });
    expect(result.stderr).toMatch(
      /^app\.js: Cannot format code with syntax errors\n error syntax-error 2:\d+: [^\n]+\n$/u
    );
  }
  expect(readFileSync(file, 'utf8')).toBe(source);
});

test('reports changed lines from which the previous contents map to the rewritten file', () => {
  const file = path.join(cwd, 'app.js');
  writeFileSync(file, 'a();\n\n\n\nb();\nif (x) {c()}\nd();\ne( );\n\n\n');
  expect(run(['format', '--write', 'app.js']).stdout).toBe('changed app.js: after 2 (-2), 4-6 (+2), 8 (-2)\n');
  const before = fixture('mermaid-layered.ts').toString();
  const layout = path.join(cwd, 'layout.ts');
  writeFileSync(layout, before);
  const { stdout } = run(['format', '--write', 'layout.ts']);
  const old = before.split('\n');
  const rewritten = readFileSync(layout, 'utf8').split('\n');
  const ranges = [...stdout.matchAll(/(after )?(\d+)(?:-(\d+))?(?: \(([+-]\d+)\))?(?=,|\n)/gu)];
  expect(ranges.length).toBeGreaterThan(5);
  let shift = 0;
  let next = 1;
  for (const [, deletion, first, last = first, net = '0'] of [...ranges, ['', '', String(rewritten.length + 1)]]) {
    const end = deletion ? Number(first) + 1 : Number(first);
    for (let line = next; line < end; line++) expect(rewritten[line - 1]).toBe(old[line - 1 - shift]);
    shift += Number(net);
    next = deletion ? end : Number(last) + 1;
  }
  expect(shift).toBe(rewritten.length - old.length);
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

test('locates each change between repeated lines and joins only the ranges over the limit', () => {
  const file = path.join(cwd, 'app.js');
  const fix = (source: string): string => {
    writeFileSync(file, source);
    return run(['lint', '--fix-dangerously', 'app.js']).stdout;
  };
  const ticks = 'await tick();\n'.repeat(3);
  expect(fix(`const unused = 1;\n${ticks}const extra = 2;\nexport {};\n`)).toBe(
    'changed app.js: after 0 (-1), after 3 (-1)\n'
  );
  expect(fix(`if (!!a) run();\n${ticks}if (!!b) run();\n`)).toBe('changed app.js: 1, 5\n');
  const ranges = fix(`if (!!a) run();\n${ticks}`.repeat(22)).trim().split(', ');
  expect(ranges).toHaveLength(20);
  expect(ranges.slice(0, 2)).toEqual(['changed app.js: 1-9', '13']);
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
  expect(result.stdout).toBe('7 redundant: a.ts:1-7 b.ts:2-8\n');
  expect(run(['clones', '--limit', '0', '.']).stdout).toBe('1 more with --limit 1\n');
  expect(run(['clones', '--min-tokens', '500', '.'])).toMatchObject({ status: 0, stdout: '' });
  writeFileSync(path.join(cwd, 'b.ts'), load.replace('  const item', '  notify();\n  const item'));
  expect(run(['clones', '.']).stdout).toContain('redundant');
  expect(run(['clones', '--max-gap-tokens', '0', '.'])).toMatchObject({ status: 0, stdout: '' });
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
