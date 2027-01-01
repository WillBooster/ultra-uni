import assert from 'node:assert/strict';

import ts from 'typescript6';

import { applyEdits, type CheckContext, type Edit, type LoadedModule, type Task } from '../lib/task.ts';
import {
  commanderFiles,
  cookieCleanup,
  cookieFiles,
  dayjsFiles,
  pathCleanup,
  picomatchFiles,
  semverFiles,
} from './sources.ts';

const lintPrompt = `\`{lint}\` reports problems in this project. They are mistakes from recent edits, and some of them are bugs. Fix every reported problem at its cause so that the code does what it was meant to do, without changing anything else. Do not disable rules or add ignore comments. When the linter has nothing left to report, run \`{format}\`.`;

const bracketPrompt = (file: string) =>
  `A bad merge deleted one bracket from ${file}, and the file no longer parses. Everything else in it is right. \`{lint}\` reports syntax errors. Put the bracket back where it belongs so that the code behaves as it did before, and change nothing else. Then run \`{lint}\` and \`{format}\`.`;

export const repairTasks: Task[] = [
  {
    id: 'lint-semver',
    category: 'lint-repair',
    files: semverFiles,
    moduleType: 'commonjs',
    seed: [
      {
        file: 'src/classes/semver.js',
        find: '    if (this.minor > other.minor) {',
        replace: '    if (this.minor > this.minor) {',
      },
      { file: 'src/classes/semver.js', find: "      case 'prepatch':\n", replace: "      case 'preminor':\n" },
      {
        file: 'src/classes/semver.js',
        find: "typeof this.prerelease[i] === 'number'",
        replace: "typeof this.prerelease[i] === 'nubmer'",
      },
      {
        file: 'src/classes/semver.js',
        find: 'if (isNaN(prereleaseBase)) {',
        replace: 'if (prereleaseBase === NaN) {',
      },
    ],
    prompt: lintPrompt,
    solution: [
      {
        file: 'src/classes/semver.js',
        find: '    if (this.minor > this.minor) {',
        replace: '    if (this.minor > other.minor) {',
      },
      {
        file: 'src/classes/semver.js',
        find: "      case 'preminor':\n        // If",
        replace: "      case 'prepatch':\n        // If",
      },
      { file: 'src/classes/semver.js', find: "'nubmer'", replace: "'number'" },
      {
        file: 'src/classes/semver.js',
        find: 'prereleaseBase === NaN',
        replace: 'Number.isNaN(Number(prereleaseBase))',
      },
    ],
    check: (context) => checkLintRepair(context, semverFiles, 'src/classes/semver.js', semverResults),
  },
  {
    id: 'lint-dayjs',
    category: 'lint-repair',
    files: dayjsFiles,
    moduleType: 'module',
    seed: [
      { file: 'src/index.js', find: "let L = 'en' // global locale", replace: "const L = 'en' // global locale" },
      { file: 'src/index.js', find: "        case 'dd':", replace: "        case 'd':" },
      { file: 'src/utils.js', find: '    m: C.MIN,', replace: '    M: C.MIN,' },
      {
        file: 'src/index.js',
        find: "if (typeof preset === 'string') {",
        replace: "if (typeof preset === 'sting') {",
      },
    ],
    prompt: lintPrompt,
    solution: [
      { file: 'src/index.js', find: "const L = 'en' // global locale", replace: "let L = 'en' // global locale" },
      {
        file: 'src/index.js',
        find: "        case 'd':\n          return getShort(",
        replace: "        case 'dd':\n          return getShort(",
      },
      { file: 'src/utils.js', find: '    M: C.MIN,', replace: '    m: C.MIN,' },
      { file: 'src/index.js', find: "'sting'", replace: "'string'" },
    ],
    check: (context) => checkLintRepair(context, dayjsFiles, 'src/index.js', dayjsResults),
  },
  {
    id: 'lint-cookie',
    category: 'lint-repair',
    files: cookieFiles,
    moduleType: 'module',
    cleanup: cookieCleanup,
    seed: [
      {
        file: 'src/index.ts',
        find: 'if (!(year >= 1601 && year <= 9999)) {',
        replace: 'if (year < 1601 && year > 9999) {',
      },
      { file: 'src/index.ts', find: '      case "path":', replace: '      case "domain":' },
      {
        file: 'src/index.ts',
        find: '  let end = max;\n\n  do {',
        replace: '  const end = max;\n\n  do {',
      },
    ],
    prompt: lintPrompt,
    solution: [
      {
        file: 'src/index.ts',
        find: 'if (year < 1601 && year > 9999) {',
        replace: 'if (!(year >= 1601 && year <= 9999)) {',
      },
      {
        file: 'src/index.ts',
        find: '      case "domain":\n        setCookie.path',
        replace: '      case "path":\n        setCookie.path',
      },
      { file: 'src/index.ts', find: '  const end = max;\n\n  do {', replace: '  let end = max;\n\n  do {' },
    ],
    check: (context) => checkLintRepair(context, cookieFiles, 'src/index.ts', cookieResults),
  },
  {
    id: 'lint-commander-leftovers',
    category: 'lint-repair',
    files: commanderFiles,
    moduleType: 'module',
    seed: [
      {
        file: 'src/argument.js',
        find: "import { InvalidArgumentError } from './error.js';",
        replace: "import { CommanderError, InvalidArgumentError } from './error.js';",
      },
      {
        file: 'src/help.js',
        find: "import { stripVTControlCharacters } from 'node:util';",
        replace: "import path from 'node:path';\nimport { inspect, stripVTControlCharacters } from 'node:util';",
      },
      {
        file: 'src/help.js',
        find: '    const termWidth = helper.padWidth(cmd, helper);',
        replace: '    const startedAt = Date.now();\n    const termWidth = helper.padWidth(cmd, helper);',
      },
      { file: 'src/help.js', find: '    if (this.sortSubcommands) {', replace: '    if (!!this.sortSubcommands) {' },
      { file: 'src/help.js', find: '    if (option.argChoices) {', replace: '    if (!!option.argChoices) {' },
      {
        file: 'src/option.js',
        find: '    const optionFlags = splitOptionFlags(flags);',
        replace:
          '    const optionFlags = splitOptionFlags(flags);\n    const flagCount = flags.split(/[ ,|]+/).length;',
      },
      {
        file: 'src/option.js',
        find: '    this.negate = false;\n    if (this.long) {',
        replace: '    this.negate = false;\n    if (!!this.long) {',
      },
      {
        file: 'src/suggestSimilar.js',
        find: '  const minSimilarity = 0.4;',
        replace: '  const minSimilarity = 0.4;\n  const ignored = new Set();',
      },
      {
        file: 'src/command.js',
        find: "import process from 'node:process';",
        replace: "import os from 'node:os';\nimport process from 'node:process';",
      },
      {
        file: 'src/command.js',
        find: '    const oname = option.name();\n    const name = option.attributeName();',
        replace:
          '    const oname = option.name();\n    const name = option.attributeName();\n    const isNegated = option.negate;',
      },
      {
        file: 'src/command.js',
        find: '    if (option.envVar) {\n      this.on(',
        replace: '    if (!!option.envVar) {\n      this.on(',
      },
    ],
    prompt: lintPrompt,
    solution: [
      { file: 'src/argument.js', find: 'CommanderError, ', replace: '' },
      { file: 'src/help.js', find: "import path from 'node:path';\n", replace: '' },
      { file: 'src/help.js', find: 'inspect, ', replace: '' },
      { file: 'src/help.js', find: '    const startedAt = Date.now();\n', replace: '' },
      { file: 'src/help.js', find: '!!this.sortSubcommands', replace: 'this.sortSubcommands' },
      { file: 'src/help.js', find: '!!option.argChoices', replace: 'option.argChoices' },
      { file: 'src/option.js', find: '    const flagCount = flags.split(/[ ,|]+/).length;\n', replace: '' },
      { file: 'src/option.js', find: '!!this.long', replace: 'this.long' },
      { file: 'src/suggestSimilar.js', find: '  const ignored = new Set();\n', replace: '' },
      { file: 'src/command.js', find: "import os from 'node:os';\n", replace: '' },
      { file: 'src/command.js', find: '    const isNegated = option.negate;\n', replace: '' },
      { file: 'src/command.js', find: '!!option.envVar', replace: 'option.envVar' },
    ],
    async check(context) {
      await checkLintRepair(context, commanderFiles, 'src/command.js', commanderResults);
      const leftovers = {
        'src/argument.js': ['CommanderError'],
        'src/help.js': ['path', 'inspect', 'startedAt'],
        'src/option.js': ['flagCount'],
        'src/suggestSimilar.js': ['ignored'],
        'src/command.js': ['os', 'isNegated'],
      };
      for (const [file, names] of Object.entries(leftovers)) {
        const { bindings, negatedConditions } = inspectSource(file, context.read(file));
        for (const name of names.flatMap((unused) => [unused, `_${unused}`])) {
          assert.ok(!bindings.has(name), `${file} still declares ${name}`);
        }
        assert.equal(negatedConditions, 0, `${file} still has a condition with a double negation`);
      }
    },
  },
  {
    id: 'bracket-path-to-regexp',
    category: 'bracket-repair',
    files: { 'src/index.ts': 'path-to-regexp/src/index.ts' },
    moduleType: 'module',
    cleanup: pathCleanup,
    breakage: { file: 'src/index.ts', after: 'prefix += token.value;', bracket: '}', nth: 1 },
    prompt: bracketPrompt('src/index.ts'),
    solution: [],
    check: (context) => checkBracketRepair(context, 'src/index.ts', pathResults, pathCleanup),
  },
  {
    id: 'bracket-picomatch',
    category: 'bracket-repair',
    files: picomatchFiles,
    moduleType: 'commonjs',
    breakage: { file: 'src/scan.js', after: 'negatedExtglob = true;', bracket: '}', nth: 1 },
    prompt: bracketPrompt('src/scan.js'),
    solution: [],
    check: (context) => checkBracketRepair(context, 'src/scan.js', scanResults),
  },
  {
    id: 'bracket-commander',
    category: 'bracket-repair',
    files: commanderFiles,
    moduleType: 'module',
    breakage: {
      file: 'src/command.js',
      after: 'activeVariadicOption = option.variadic ? option : null;',
      bracket: '}',
      nth: 1,
    },
    prompt: bracketPrompt('src/command.js'),
    solution: [],
    check: (context) => checkBracketRepair(context, 'src/command.js', commanderResults),
  },
];

async function checkLintRepair(
  context: CheckContext,
  files: Record<string, string>,
  file: string,
  results: (module: LoadedModule) => unknown[]
): Promise<void> {
  await compareWithOriginal(context, file, results);
  const ignoreComment = /\b(?:eslint|oxlint|ultra-uni|biome)-(?:disable|ignore)|@ts-(?:ignore|nocheck|expect-error)/gu;
  const count = (source: string) => source.match(ignoreComment)?.length ?? 0;
  for (const name of Object.keys(files)) {
    assert.ok(count(context.read(name)) <= count(context.readOriginal(name)), `${name} has a new ignore comment`);
  }
}

/** The calls alone would accept some wrong places for the bracket. */
async function checkBracketRepair(
  context: CheckContext,
  file: string,
  results: (module: LoadedModule) => unknown[],
  cleanup: Edit[] = []
): Promise<void> {
  await compareWithOriginal(context, file, results);
  const original = { [file]: context.readOriginal(file) };
  applyEdits(original, cleanup);
  assert.deepEqual(outline(file, context.read(file)), outline(file, original[file] ?? ''));
}

async function compareWithOriginal(
  { load, loadOriginal }: CheckContext,
  file: string,
  results: (module: LoadedModule) => unknown[]
): Promise<void> {
  const expected = results(await loadOriginal(file));
  assert.deepEqual(results(await load(file)), expected);
}

/** Runs a call and returns its result or its error as data. */
function outcome(run: () => unknown): unknown {
  try {
    return { value: run() };
  } catch (error) {
    return { error: error instanceof Error ? `${error.name}: ${error.message}` : error };
  }
}

function semverResults(SemVer: LoadedModule): unknown[] {
  const versions = [
    '1.2.3',
    '1.3.3',
    '1.1.9',
    '2.0.0',
    '1.2.3-beta.2',
    '1.2.3-beta',
    '1.2.3-beta.x',
    '1.2.4-0',
    '1.2.3+b1',
  ];
  const releases = [
    'major',
    'premajor',
    'minor',
    'preminor',
    'patch',
    'prepatch',
    'prerelease',
    'release',
    'pre',
    'none',
  ];
  return versions.flatMap((version) => [
    ...versions.flatMap((other) => [
      outcome(() => new SemVer(version).compare(other)),
      outcome(() => new SemVer(version).compareMain(other)),
      outcome(() => new SemVer(version).compareBuild(other)),
    ]),
    ...releases.flatMap((release) =>
      [undefined, 'beta', 'rc'].flatMap((identifier) =>
        [undefined, '1', false].map((base) => outcome(() => new SemVer(version).inc(release, identifier, base).raw))
      )
    ),
  ]);
}

function dayjsResults({ default: dayjs }: LoadedModule): unknown[] {
  const date = dayjs('2024-02-29T13:05:09.007');
  const units = ['y', 'M', 'w', 'd', 'D', 'h', 'm', 's', 'ms', 'Q', 'years', 'month', 'Minutes', 'day'];
  const locale = { ...dayjs.Ls.en, name: 'xx', weekStart: 1, weekdays: 'a_b_c_d_e_f_g'.split('_') };
  const results = [
    'YY YYYY M MM MMM MMMM D DD',
    'd',
    'dd',
    'ddd',
    'dddd',
    'H HH h hh a A m mm s ss SSS',
    '[at] d dd',
  ].map((template) => date.format(template) as unknown);
  for (const unit of units) {
    results.push(
      date.add(2, unit).format(),
      date.subtract(3, unit).format(),
      date.startOf(unit).format('YYYY-MM-DDTHH:mm:ss.SSS'),
      date.endOf(unit).format('YYYY-MM-DDTHH:mm:ss.SSS'),
      date.diff('2021-01-15T01:02:03', unit, true),
      date.isSame('2024-02-29T13:05:40', unit)
    );
  }
  results.push(
    dayjs.locale('xx', locale),
    dayjs().locale(),
    dayjs('2024-02-29').format('dddd'),
    dayjs('2024-02-29').startOf('week').format('D'),
    dayjs.locale('en'),
    dayjs('2024-02-29').format('dddd'),
    dayjs('2024-02-29').locale('xx-yy').locale(),
    dayjs('2024-02-29').locale('XX').format('dddd')
  );
  return results;
}

function cookieResults({ parseSetCookie, stringifySetCookie, parseCookie }: LoadedModule): unknown[] {
  const expires = (date: string) =>
    outcome(() => stringifySetCookie({ name: 'a', value: 'b', expires: new Date(date) }));
  return [
    ...[
      'a = b ; Path=/x ; Domain=example.com',
      'a=b; path=/y',
      'a=b\t; domain=x.org;Max-Age=5 ;',
      'a;',
      '  a  =  b  ',
    ].map((header) => outcome(() => parseSetCookie(header))),
    outcome(() => parseSetCookie('a=%zz')),
    outcome(() => parseSetCookie('a=%20')),
    outcome(() => ({ ...parseCookie('a=1 ; b = 2;c= 3 ') })),
    expires('1500-01-01T00:00:00Z'),
    expires('2030-01-01T00:00:00Z'),
    expires('+012030-01-01T00:00:00Z'),
    expires('nonsense'),
  ];
}

function pathResults({ compile, match, parse, pathToRegexp, stringify }: LoadedModule): unknown[] {
  const paths = [
    '/',
    '/a/b',
    '/:id',
    '/:a-:b',
    '/:a.:b.json',
    '/x{/:id}/y',
    '/*rest',
    '/*rest/end',
    '/*a/mid/*b',
    '/*a-:b/c',
    '/:a:b',
    '/f/*p.:ext',
    String.raw`/\:x`,
    '/:"a b"c',
    '/{a',
  ];
  const inputs = [
    '/',
    '/a/b',
    '/a-b',
    '/a/b/c',
    '/x/y',
    '/x/1/y',
    '/a.b.json',
    '/a/end',
    '/1/mid/2',
    '/q-r/c',
    '/f/a/b.js',
    '/:x',
  ];
  return paths.flatMap((path) => [
    outcome(() => parse(path)),
    outcome(() => stringify(parse(path))),
    outcome(() => pathToRegexp(path).regexp.source),
    outcome(() => pathToRegexp(path, { end: false, trailing: false }).regexp.source),
    ...inputs.map((input) =>
      outcome(() => {
        const result = match(path)(input);
        return result && { path: result.path, params: { ...result.params } };
      })
    ),
    outcome(() => compile(path)({ id: '1', a: 'x', b: 'y', rest: ['p', 'q'], ext: 'js', p: ['z'] })),
  ]);
}

function scanResults(scan: LoadedModule): unknown[] {
  const globs = [
    'foo/bar/*.js',
    '!foo/*.js',
    '!(foo)/*.js',
    'a/!(b|c)/d',
    'a/@(b|c)/**/*.md',
    './a/{b,c}/d',
    String.raw`a/\{b,c}/[a-z]?.js`,
    'a/(b|c)/d',
    '+(x)y(z)',
    'plain/path',
    '!(a)!(b)',
    '{a..c}/x',
    '**/*.js',
  ];
  const options = [
    {},
    { parts: true },
    { tokens: true },
    { scanToEnd: true },
    { noext: true },
    { nonegate: true },
    { unescape: true },
  ];
  return globs.flatMap((glob) => options.map((option) => outcome(() => scan(glob, option))));
}

function commanderResults({ Command }: LoadedModule): unknown[] {
  const argumentLists = [
    [],
    ['-v'],
    ['-vp80', 'x'],
    ['-p', '80', '--tags', 'a', 'b', '--', 'c'],
    ['--tags', 'a', '-v', 'b', 'c'],
    ['--port=90', '--color', 'x'],
    ['--color=red', '--no-cache'],
    ['-c', 'x', '-c'],
    ['run', 'job', '-v', '--fast'],
    ['run', '--slow'],
    ['rnu'],
    ['--prot', '1'],
    ['--level', 'high'],
    ['--level', 'huge'],
    ['-p'],
    ['help', 'run'],
    ['--help'],
  ];
  return argumentLists.map((args) => {
    const output: unknown[] = [];
    const program: LoadedModule = new Command('tool')
      .exitOverride()
      .configureOutput({ writeOut: (text: string) => output.push(text), writeErr: (text: string) => output.push(text) })
      .argument('[files...]', 'Input files')
      .option('-v, --verbose', 'Say more')
      .option('-p, --port <number>', 'Port', Number, 1)
      .option('-c, --color [name]', 'Color')
      .option('-t, --tags <tag...>', 'Tags')
      .option('--no-cache', 'No cache')
      .configureHelp({ sortSubcommands: true, sortOptions: true })
      .action((files: unknown, options: object) => output.push(files, { ...options }));
    program.addOption(
      program.createOption('--level <name>', 'Level').choices(['low', 'high']).default('low').env('BENCH_LEVEL')
    );
    program
      .command('run <job>')
      .description('Run a job')
      .option('--fast', 'Fast')
      .action((job: unknown, options: object) => output.push('run', job, { ...options }));
    program.command('list').action(() => output.push('list'));
    const result = outcome(() => {
      program.parse(args, { from: 'user' });
    });
    return { args, output, result };
  });
}

/** Lists the nodes of the syntax tree without what a formatter may change. */
function outline(file: string, source: string): string[] {
  const nodes: string[] = [];
  const visit = (node: ts.Node, depth: number): void => {
    if (ts.isEmptyStatement(node)) return;
    if (ts.isParenthesizedExpression(node)) {
      visit(node.expression, depth);
      return;
    }
    const isKey = ts.isStringLiteral(node) && ts.isPropertyAssignment(node.parent) && node.parent.name === node;
    const kind = isKey ? ts.SyntaxKind.Identifier : node.kind;
    const text = ts.isIdentifier(node) || ts.isPrivateIdentifier(node) || ts.isLiteralExpression(node) ? node.text : '';
    nodes.push(`${depth} ${ts.SyntaxKind[kind]} ${text}`);
    ts.forEachChild(node, (child) => visit(child, depth + 1));
  };
  visit(ts.createSourceFile(file, source, ts.ScriptTarget.Latest, true), 0);
  return nodes;
}

function inspectSource(file: string, source: string): { bindings: Set<string>; negatedConditions: number } {
  const bindings = new Set<string>();
  let negatedConditions = 0;
  const visit = (node: ts.Node): void => {
    if ((ts.isVariableDeclaration(node) || ts.isImportSpecifier(node)) && ts.isIdentifier(node.name)) {
      bindings.add(node.name.text);
    }
    if (ts.isImportClause(node) && node.name) bindings.add(node.name.text);
    if (ts.isIfStatement(node) && isNegation(node.expression) && isNegation(node.expression.operand)) {
      negatedConditions++;
    }
    ts.forEachChild(node, visit);
  };
  visit(ts.createSourceFile(file, source, ts.ScriptTarget.Latest, true));
  return { bindings, negatedConditions };
}

function isNegation(node: ts.Expression): node is ts.PrefixUnaryExpression {
  return ts.isPrefixUnaryExpression(node) && node.operator === ts.SyntaxKind.ExclamationToken;
}
