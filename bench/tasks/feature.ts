import assert from 'node:assert/strict';

import { finalCheck, type Task } from '../lib/task.ts';
import { commanderFiles, cookieCleanup, cookieFiles, pathCleanup } from './sources.ts';

export const featureTasks: Task[] = [
  {
    id: 'feature-cookie-strict',
    category: 'feature',
    files: cookieFiles,
    moduleType: 'module',
    cleanup: cookieCleanup,
    prompt: `\`parseSetCookie\` in src/index.ts silently ignores attribute values that it cannot use. Add a \`strict?: boolean\` option to \`ParseOptions\`, documented like the other option. When it is \`true\`, \`parseSetCookie\` throws \`new TypeError("cookie attribute is invalid: <name>")\`, where \`<name>\` is the attribute name as written in the header, if \`Max-Age\`, \`Expires\`, \`Priority\` or \`SameSite\` has a missing, empty or unusable value. Unknown attributes are still ignored in strict mode, and the behavior without \`strict\` does not change.

${finalCheck}`,
    solution: [
      {
        file: 'src/index.ts',
        find: '  decode?: (str: string) => string | undefined;\n}\n\n/**\n * Cookies object.',
        replace:
          '  decode?: (str: string) => string | undefined;\n\n  /**\n   * Makes `parseSetCookie` throw a `TypeError` for an attribute value that it cannot use.\n   */\n  strict?: boolean;\n}\n\n/**\n * Cookies object.',
      },
      {
        file: 'src/index.ts',
        find: '        if (val && maxAgeRegExp.test(val)) setCookie.maxAge = Number(val);',
        replace:
          '        if (val && maxAgeRegExp.test(val)) setCookie.maxAge = Number(val);\n        else if (options?.strict) throw new TypeError(`cookie attribute is invalid: ${attr}`);',
      },
      {
        file: 'src/index.ts',
        find: '    index = endIdx + 1;\n  }\n\n  return setCookie;',
        replace: `    const key = new Map([
      ['expires', 'expires'],
      ['priority', 'priority'],
      ['samesite', 'sameSite'],
    ] as const).get(attr.toLowerCase() as 'expires');
    if (options?.strict && key) {
      const own = parseSetCookie(\`a=b;\${str.slice(index, endIdx)}\`);
      if (own[key] === undefined) throw new TypeError(\`cookie attribute is invalid: \${attr}\`);
    }

    index = endIdx + 1;
  }

  return setCookie;`,
      },
    ],
    async check({ compile, load }) {
      compile(`import { parseSetCookie, type ParseOptions } from './src/index.ts';
const given: ParseOptions = { strict: true };
const absent: ParseOptions = {};
parseSetCookie('a=b', given);
parseSetCookie('a=b', absent);
// @ts-expect-error -- the option is a boolean
const wrong: ParseOptions = { strict: 'yes' };`);
      const { parseSetCookie } = await load('src/index.ts');
      const valid =
        'a=b; Max-Age=10; Expires=Wed, 21 Oct 2015 07:28:00 GMT; Priority=High; SameSite=lax; Secure; Path=/';
      assert.deepEqual(parseSetCookie(valid, { strict: true }), parseSetCookie(valid));
      assert.equal(parseSetCookie(valid, { strict: true }).maxAge, 10);
      for (const attribute of [
        'Max-Age=ten',
        'max-age',
        'Max-Age=',
        'Expires=someday',
        'EXPIRES',
        'Expires=',
        'Priority=urgent',
        'Priority=',
        'Priority',
        'SameSite=maybe',
        'SameSite',
        'SameSite=',
      ]) {
        const header = `a=b; Secure; ${attribute}; HttpOnly`;
        const message = `cookie attribute is invalid: ${attribute.split('=')[0]}`;
        assert.throws(() => parseSetCookie(header, { strict: true }), { name: 'TypeError', message });
        const expected = { name: 'a', value: 'b', secure: true, httpOnly: true };
        assert.deepEqual(parseSetCookie(header), expected);
        assert.deepEqual(parseSetCookie(header, { strict: false }), expected);
        for (const repeated of [`${valid}; ${attribute}`, `a=b; ${attribute}; ${valid.slice('a=b; '.length)}`]) {
          assert.throws(() => parseSetCookie(repeated, { strict: true }), { name: 'TypeError', message });
        }
      }
      assert.deepEqual(parseSetCookie('a=b; Foo=; Bar; constructor=x; __proto__', { strict: true }), {
        name: 'a',
        value: 'b',
      });
      assert.equal(parseSetCookie('a=b; Max-Age=1', { strict: true, decode: () => 'B' }).value, 'B');
    },
  },
  {
    id: 'feature-path-defaults',
    category: 'feature',
    files: { 'src/index.ts': 'path-to-regexp/src/index.ts' },
    moduleType: 'module',
    cleanup: pathCleanup,
    prompt: `Add a \`defaults?: ParamData\` option to \`CompileOptions\` in src/index.ts. The function that \`compile\` returns uses \`defaults[name]\` whenever the parameter or wildcard \`name\` is \`undefined\` or \`null\` in the data it is given. A default counts as given data, so an optional group whose parameters all have a value is part of the result, and a default of the wrong type throws the same error as such data does. Neither the passed data nor \`defaults\` may be modified.

${finalCheck}`,
    solution: [
      {
        file: 'src/index.ts',
        find: '  encode?: Encode | false;\n  /**',
        replace:
          '  encode?: Encode | false;\n  /**\n   * Values for missing parameters.\n   */\n  defaults?: ParamData;\n  /**',
      },
      {
        file: 'src/index.ts',
        find: '    const path = fn(params, missing);',
        replace: `    const data: ParamData = { ...options.defaults };
    for (const [name, value] of Object.entries(params)) {
      if (value != null) data[name] = value;
    }
    const path = fn(data, missing);`,
      },
    ],
    async check({ compile: compileUsage, load }) {
      compileUsage(`import { compile, type CompileOptions, type ParamData } from './src/index.ts';
declare const data: ParamData;
const given: CompileOptions = { defaults: data };
const absent: CompileOptions = {};
compile('/:a', given);
compile('/:a', absent);
// @ts-expect-error -- the option is ParamData
const wrong: CompileOptions = { defaults: 1 };`);
      const { compile } = await load('src/index.ts');
      const defaults = Object.freeze({ lang: 'en', rest: Object.freeze(['a', 'b']) });
      assert.equal(compile('/:lang/:page', { defaults })({ page: 'x' }), '/en/x');
      assert.equal(compile('/:lang/:page', { defaults })({ page: 'x', lang: undefined }), '/en/x');
      // oxlint-disable-next-line unicorn/no-null -- the prompt names null as missing data
      assert.equal(compile('/:lang/:page', { defaults })(Object.freeze({ page: 'x', lang: null })), '/en/x');
      assert.equal(compile('/:lang/:page', { defaults })({ page: 'x', lang: 'ja' }), '/ja/x');
      assert.equal(compile('/files/*rest', { defaults })(), '/files/a/b');
      assert.equal(compile('/p{/:lang}', { defaults })({}), '/p/en');
      assert.equal(compile('/p{/:lang/:other}', { defaults })({}), '/p');
      assert.equal(compile('/p{/:lang}')({}), '/p');
      assert.equal(compile('/:q', { defaults: { q: 'a b' } })({}), '/a%20b');
      assert.throws(() => compile('/:lang/:page', { defaults })({}), { message: 'Missing parameters: page' });
      assert.throws(() => compile('/:lang', { defaults: { lang: ['x'] } })({}), {
        message: 'Expected "lang" to be a non-empty string',
      });
      assert.throws(() => compile('/:lang', { defaults })({ lang: '' }), {
        message: 'Expected "lang" to be a non-empty string',
      });
    },
  },
  {
    id: 'feature-commander-deprecated',
    category: 'feature',
    files: commanderFiles,
    moduleType: 'module',
    prompt: `This is an argument parser library. Its main classes are \`Command\` in src/command.js and \`Option\` in src/option.js, and src/help.js prints the help. Add deprecated options:

1. \`Option\` gets a chainable method \`deprecated(message)\`. The message is an optional string.
2. In the help, the description of such an option shows \`deprecated\`, or \`deprecated: <message>\` when there is a message, as the last item of the extra information in parentheses, as in \`Port number (default: 80, deprecated: use --listen)\`.
3. When such an option is given on the command line, the command writes \`warning: option '<flags>' is deprecated\`, followed by \`: <message>\` when there is a message, and a newline to its configured error output (\`writeErr\` of \`configureOutput\`). It warns once per \`parse\` call even if the option is repeated. A value from an environment variable or a default does not warn.

${finalCheck}`,
    solution: [
      {
        file: 'src/option.js',
        find: '  /**\n   * Whether the option is mandatory and must have a value after parsing.',
        replace: `  /**
   * Mark the option as deprecated.
   *
   * @param {string} [message]
   * @return {Option}
   */

  deprecated(message) {
    this.deprecation = message ? \`deprecated: \${message}\` : 'deprecated';
    return this;
  }

  /**
   * Whether the option is mandatory and must have a value after parsing.`,
      },
      {
        file: 'src/help.js',
        find: '      extraInfo.push(`env: ${option.envVar}`);\n    }',
        replace:
          '      extraInfo.push(`env: ${option.envVar}`);\n    }\n    if (option.deprecation) {\n      extraInfo.push(option.deprecation);\n    }',
      },
      {
        file: 'src/command.js',
        find: "    this.on('option:' + oname, (val) => {",
        replace: `    this.on('option:' + oname, (val) => {
      if (option.deprecation && !this._warnedOptions?.has(option)) {
        (this._warnedOptions ??= new Set()).add(option);
        this._outputConfiguration.writeErr(
          \`warning: option '\${option.flags}' is \${option.deprecation}\\n\`,
        );
      }`,
      },
      {
        file: 'src/command.js',
        find: '  _prepareForParse() {',
        replace: '  _prepareForParse() {\n    this._warnedOptions = undefined;',
      },
    ],
    async check({ load }) {
      const { Command } = await load('src/command.js');
      const { Option } = await load('src/option.js');
      process.env.BENCH_OLD = 'from-env';
      let errors = '';
      const build = () => {
        errors = '';
        const command = new Command('tool').exitOverride().configureOutput({
          writeErr: (text: string) => {
            errors += text;
          },
        });
        return command
          .addOption(new Option('-p, --port <n>', 'Port number').default(80).deprecated('use --listen'))
          .addOption(new Option('--old [x]', 'Old one').env('BENCH_OLD').deprecated())
          .addOption(new Option('--list <x...>', 'A list').deprecated('no lists'))
          .option('--fine', 'Fine');
      };
      const portWarning = "warning: option '-p, --port <n>' is deprecated: use --listen\n";
      const command = build();
      const help = command.helpInformation().replaceAll(/\s+/gu, ' ');
      assert.ok(help.includes('Port number (default: 80, deprecated: use --listen)'), help);
      assert.ok(help.includes('Old one (env: BENCH_OLD, deprecated)'), help);
      command.parse(['--fine'], { from: 'user' });
      assert.equal(errors, '');
      assert.deepEqual(command.opts(), { port: 80, old: 'from-env', fine: true });
      command.parse(['-p', '1', '--port=2'], { from: 'user' });
      assert.equal(errors, portWarning);
      assert.equal(command.opts().port, '2');
      command.parse(['-p', '3'], { from: 'user' });
      assert.equal(errors, portWarning + portWarning);
      build().parse(['--old', '--list', 'a', 'b'], { from: 'user' });
      assert.equal(
        errors,
        "warning: option '--old [x]' is deprecated\nwarning: option '--list <x...>' is deprecated: no lists\n"
      );
    },
  },
  {
    id: 'feature-mri-array',
    category: 'feature',
    files: { 'src/index.js': 'mri/src/index.js' },
    moduleType: 'module',
    cleanup: [
      {
        file: 'src/index.js',
        find: '!!~opts.string.indexOf(key) ?',
        replace: 'opts.string.includes(key) ?',
      },
      {
        file: 'src/index.js',
        find: '!!~opts.boolean.indexOf(key) ?',
        replace: 'opts.boolean.includes(key) ?',
      },
      {
        file: 'src/index.js',
        find: '(out._.push((x = +val,x * 0 === 0) ? x : val),!!val)',
        replace: '(out._.push((x = +val,Number.isFinite(x)) ? x : val),!!val)',
      },
      { file: 'src/index.js', find: ': (x = +val,x * 0 === 0) ?', replace: ': (x = +val,Number.isFinite(x)) ?' },
    ],
    prompt: `The argument parser in src/index.js returns a plain value for an option that is given once and an array for one that is given repeatedly. Add an option \`opts.array\`, a string or an array of strings like \`opts.string\`, that names options whose result is always an array. Aliases of such an option are arrays too. Each element is converted as it is today, and an option that is not given stays absent. A default from \`opts.default\` that is not an array is wrapped in one, and \`--no-name\` still gives \`false\`. An option can be in \`opts.array\` and \`opts.string\` at once.

${finalCheck}`,
    solution: [
      {
        file: 'src/index.js',
        find: '\topts.string = toArr(opts.string);',
        replace:
          '\tconst negated = new Set();\n\topts.array = toArr(opts.array).slice();\n\topts.string = toArr(opts.string);',
      },
      {
        file: 'src/index.js',
        find: '\tif (defaults) {\n\t\tfor (k in opts.default) {\n\t\t\tname',
        replace:
          '\tfor (i=opts.array.length; i-- > 0;) opts.array.push(...(opts.alias[opts.array[i]] || []));\n\n\tif (defaults) {\n\t\tfor (k in opts.default) {\n\t\t\tname',
      },
      {
        file: 'src/index.js',
        find: '\t\t\tout[name] = false;',
        replace: '\t\t\tout[name] = false;\n\t\t\tnegated.add(name);',
      },
      {
        file: 'src/index.js',
        find: '\tif (alibi) {\n\t\tfor (k in out) {',
        replace:
          '\tfor (const key of opts.array) {\n\t\tif (key in out && !(out[key] === false && negated.has(key))) out[key] = Array.isArray(out[key]) ? out[key] : [out[key]];\n\t}\n\n\tif (alibi) {\n\t\tfor (k in out) {',
      },
    ],
    async check({ load }) {
      const { default: mri } = await load('src/index.js');
      const parse = (args: string[], options?: object) => structuredClone(mri(args, options)) as unknown;
      assert.deepEqual(parse(['--a', '1']), { _: [], a: 1 });
      assert.deepEqual(parse(['--a', '1'], { array: 'a' }), { _: [], a: [1] });
      assert.deepEqual(parse(['--a', '1', '--a', 'x', '--b', '2', 'y'], { array: ['a'] }), {
        _: ['y'],
        a: [1, 'x'],
        b: 2,
      });
      assert.deepEqual(parse(['--a', '1'], { array: 'a', string: 'a' }), { _: [], a: ['1'] });
      assert.deepEqual(parse(['-a', '1'], { array: ['all'], alias: { all: 'a' } }), { _: [], all: [1], a: [1] });
      assert.deepEqual(parse(['--all', '1'], { array: ['a'], alias: { all: 'a' } }), { _: [], all: [1], a: [1] });
      assert.deepEqual(parse([], { array: 'a' }), { _: [] });
      assert.deepEqual(parse([], { array: 'a', default: { a: 5 } }), { _: [], a: [5] });
      assert.deepEqual(parse([], { array: 'a', default: { a: [5, 6] } }), { _: [], a: [5, 6] });
      assert.deepEqual(parse([], { array: 'a', default: { a: false } }), { _: [], a: [false] });
      // oxlint-disable unicorn/no-null -- null is a default that is not an array
      assert.deepEqual(parse([], { array: 'a', alias: { a: 'all' }, default: { a: null } }), {
        _: [],
        a: [null],
        all: [null],
      });
      // oxlint-enable unicorn/no-null
      assert.deepEqual(parse(['--a'], { array: 'a' }), { _: [], a: [true] });
      assert.deepEqual(parse(['--a=false'], { array: 'a', boolean: 'a' }), { _: [], a: [false] });
      assert.deepEqual(parse(['--no-a'], { array: 'a' }), { _: [], a: false });
    },
  },
];
