import assert from 'node:assert/strict';

import { finalCheck, type Task } from '../lib/task.ts';
import { commanderFiles, semverFiles } from './sources.ts';

const stepsIntro =
  'Make the following changes in order. After each step, run `{format}` and then `{lint}`, and fix what they report about the code you changed before you start the next step.';

export const editTasks: Task[] = [
  {
    id: 'steps-ms',
    category: 'multi-edit',
    files: { 'src/index.ts': 'ms/src/index.ts' },
    moduleType: 'module',
    prompt: `${stepsIntro}

1. In src/index.ts, \`fmtShort\` and \`fmtLong\` repeat one \`if\` per unit. Replace both chains with a loop over one shared table of units. The results of \`format\` do not change.
2. Add an option \`maxUnit?: 'y' | 'mo' | 'w' | 'd' | 'h' | 'm' | 's'\` to \`Options\`. \`format\` then uses no larger unit than that one, so \`format(172_800_000, { maxUnit: 'h' })\` is \`'48h'\`.
3. Export a function \`formatRange(from: number, to: number, options?: Options): string\` that returns both formatted values joined with \`' - '\`, smaller value first. If both values format to the same string, it returns that string once.`,
    solution: [
      {
        file: 'src/index.ts',
        find: '  long?: boolean;\n}',
        replace: "  long?: boolean;\n  maxUnit?: 'y' | 'mo' | 'w' | 'd' | 'h' | 'm' | 's';\n}",
      },
      {
        file: 'src/index.ts',
        find: '/**\n * Short format for `ms`.\n */',
        through: 'return `${ms} ms`;\n}\n',
        replace: `const units = [
  ['y', y, 'year'],
  ['mo', mo, 'month'],
  ['w', w, 'week'],
  ['d', d, 'day'],
  ['h', h, 'hour'],
  ['m', m, 'minute'],
  ['s', s, 'second'],
] as const;
`,
      },
      {
        file: 'src/index.ts',
        find: '  return options?.long ? fmtLong(ms) : fmtShort(ms);\n}',
        replace: `  const msAbs = Math.abs(ms);
  const first = options?.maxUnit ? units.findIndex(([short]) => short === options.maxUnit) : 0;
  for (const [short, size, name] of units.slice(first)) {
    if (msAbs >= size) return options?.long ? plural(ms, msAbs, size, name) : \`\${Math.round(ms / size)}\${short}\`;
  }
  return options?.long ? \`\${ms} ms\` : \`\${ms}ms\`;
}

export function formatRange(from: number, to: number, options?: Options): string {
  const low = format(Math.min(from, to), options);
  const high = format(Math.max(from, to), options);
  return low === high ? low : \`\${low} - \${high}\`;
}`,
      },
    ],
    async check({ compile, load, loadOriginal, read }) {
      compile(`import { format, formatRange, ms } from './src/index.ts';
type Options = NonNullable<Parameters<typeof format>[1]>;
const given: Options[] = (['y', 'mo', 'w', 'd', 'h', 'm', 's'] as const).map((maxUnit) => ({ maxUnit }));
const absent: Options = {};
ms(1, given[0]);
const range: string = formatRange(1, 2);
formatRange(1, 2, { ...absent, long: true, maxUnit: 'h' });
// @ts-expect-error -- this is no unit
const wrong: Options = { maxUnit: 'x' };`);
      assertCount(read('src/index.ts'), />=/gu, 4, 'comparisons of size');
      const { format, formatRange, ms } = await load('src/index.ts');
      const original = await loadOriginal('src/index.ts');
      const second = 1000;
      const sizes = [1, 60, 3600, 86_400, 604_800, 2_629_800, 31_557_600].map((size) => size * second);
      for (const value of [0, 1, 999, ...sizes.flatMap((size) => [size - 1, size, size * 1.4, size * 1.5, size * 7])]) {
        for (const signed of [value, -value]) {
          for (const options of [undefined, { long: true }, { long: false }]) {
            assert.equal(format(signed, options), original.format(signed, options));
            assert.equal(ms(signed, options), original.ms(signed, options));
          }
        }
      }
      assert.equal(format(172_800_000, { maxUnit: 'h' }), '48h');
      assert.equal(format(-172_800_000, { maxUnit: 'h', long: true }), '-48 hours');
      assert.equal(format(31_557_600_000, { maxUnit: 'mo' }), '12mo');
      assert.equal(format(90_000, { maxUnit: 'd' }), '2m');
      assert.equal(format(500, { maxUnit: 's' }), '500ms');
      assert.equal(ms(7_200_000, { maxUnit: 'm' }), '120m');
      assert.equal(formatRange(1000, 60_000), '1s - 1m');
      assert.equal(formatRange(60_000, 1000, { long: true }), '1 second - 1 minute');
      assert.equal(formatRange(3_600_000, 86_400_000, { maxUnit: 'm' }), '60m - 1440m');
      assert.equal(formatRange(1000, 1001), '1s');
    },
  },
  {
    id: 'steps-scule',
    category: 'multi-edit',
    files: { 'src/index.ts': 'scule/src/index.ts', 'src/types.ts': 'scule/src/types.ts' },
    moduleType: 'module',
    prompt: `${stepsIntro}

1. In src/index.ts, add and export \`constantCase\`, which turns \`'fooBar-baz'\` into \`'FOO_BAR_BAZ'\`. It takes a string or an array of parts like \`snakeCase\`, and no argument gives \`''\`.
2. \`pascalCase\`, \`trainCase\` and \`titleCase\` repeat the expression that uppercases the first letter of a part after optional normalization. Move it into one helper that is not exported.
3. Add an optional third parameter \`options?: { keepEmpty?: boolean }\` to \`splitByCase\`. With \`keepEmpty: false\` the result has no empty parts. Otherwise the result does not change.
4. \`titleCase\` accepts \`exceptions?: readonly string[]\` in its options. When it is given, those words, compared without regard to case, are the ones written in lowercase, in place of the built-in list.`,
    solution: [
      {
        file: 'src/index.ts',
        find: 'export function flatCase(): "";',
        replace:
          'export function constantCase(str?: string | readonly string[]): string {\n  return snakeCase(str || "").toUpperCase();\n}\n\nexport function flatCase(): "";',
      },
      {
        file: 'src/index.ts',
        find: '>(str: T, separators?: Separator) {',
        replace:
          '>(str: T, separators: Separator | undefined, options: { keepEmpty?: boolean } | undefined): string[];\nexport function splitByCase(str: string, separators?: readonly string[], options?: { keepEmpty?: boolean }) {\n  const parts = splitAll(str, separators) as string[];\n  return options?.keepEmpty === false ? parts.filter(Boolean) : parts;\n}\n\nfunction splitAll<T extends string, Separator extends readonly string[]>(str: T, separators?: Separator) {',
      },
      {
        file: 'src/index.ts',
        find: '  str: T,\n  opts?: UserCaseOptions,\n): TrainCase<T, UserCaseOptions["normalize"], " ">;',
        replace:
          '  str: T,\n  opts?: UserCaseOptions & { exceptions?: readonly string[] },\n): TrainCase<T, UserCaseOptions["normalize"], " ">;',
      },
      {
        file: 'src/index.ts',
        find: '        .map((p) => upperFirst(opts?.normalize ? p.toLowerCase() : p))\n        .join("")',
        replace: '        .map((p) => capitalize(p, opts))\n        .join("")',
      },
      {
        file: 'src/index.ts',
        find: '    .map((p) => upperFirst(opts?.normalize ? p.toLowerCase() : p))\n    .join("-")',
        replace: '    .map((p) => capitalize(p, opts))\n    .join("-")',
      },
      {
        file: 'src/index.ts',
        find: '        : upperFirst(opts?.normalize ? p.toLowerCase() : p),',
        replace: '        : capitalize(p, opts),',
      },
      {
        file: 'src/index.ts',
        find: 'export function lowerFirst',
        replace:
          'function capitalize(part: string, opts?: CaseOptions): string {\n  return upperFirst(opts?.normalize ? part.toLowerCase() : part);\n}\n\nexport function lowerFirst',
      },
      {
        file: 'src/index.ts',
        find: '      titleCaseExceptions.test(p)\n',
        replace:
          '      ((opts as { exceptions?: string[] })?.exceptions?.some((word) => word.toLowerCase() === p.toLowerCase()) ??\n      titleCaseExceptions.test(p))\n',
      },
    ],
    async check({ compile, load, loadOriginal, read }) {
      compile(`import { constantCase, splitByCase, titleCase } from './src/index.ts';
const words: readonly string[] = ['a'];
constantCase();
constantCase('a');
constantCase(['a', 'b']);
splitByCase('a-b', ['-'], { keepEmpty: false });
splitByCase('a-b', ['-'], {});
splitByCase('a-b', ['-'], undefined);
titleCase('a', { exceptions: words, normalize: true });
titleCase('a', {});
// @ts-expect-error -- the option is a boolean
splitByCase('a-b', ['-'], { keepEmpty: 'no' });
// @ts-expect-error -- the words are strings
titleCase('a', { exceptions: [1] });`);
      assertCount(read('src/index.ts'), /\bnormalize\s*\?[^.:?]/gu, 1, 'expressions that normalize a part');
      const scule = await load('src/index.ts');
      const original = await loadOriginal('src/index.ts');
      const inputs = [
        '',
        'fooBar-baz',
        'FOOBar',
        'foo--bar',
        '-a/b.c_d',
        'the_end-of-line',
        'HTMLParser2go',
        ['a', 'bC', ''],
      ];
      for (const input of inputs) {
        for (const name of [
          'pascalCase',
          'camelCase',
          'kebabCase',
          'snakeCase',
          'flatCase',
          'trainCase',
          'titleCase',
        ]) {
          assert.deepEqual(scule[name](input), original[name](input), name);
          if (/^(?:pascal|camel|train|title)/u.test(name)) {
            assert.deepEqual(scule[name](input, { normalize: true }), original[name](input, { normalize: true }), name);
          }
        }
        if (typeof input !== 'string') continue;
        assert.deepEqual(scule.splitByCase(input), original.splitByCase(input));
        assert.deepEqual(scule.splitByCase(input, ['o']), original.splitByCase(input, ['o']));
        assert.deepEqual(scule.splitByCase(input, undefined, { keepEmpty: true }), original.splitByCase(input));
        assert.deepEqual(
          scule.splitByCase(input, undefined, { keepEmpty: false }),
          original.splitByCase(input).filter(Boolean)
        );
      }
      assert.equal(scule.constantCase(), '');
      assert.equal(scule.constantCase('fooBar-baz'), 'FOO_BAR_BAZ');
      assert.equal(scule.constantCase(['foo', 'Bar']), 'FOO_BAR');
      assert.equal(scule.titleCase('the-end-of-line', { exceptions: ['END'] }), 'The end Of Line');
      assert.equal(scule.titleCase('foo-End', { exceptions: ['end'] }), 'Foo end');
      assert.equal(scule.titleCase('the-end-of-line', { exceptions: [] }), 'The End Of Line');
      assert.deepEqual(Object.keys(scule).toSorted(), [...Object.keys(original), 'constantCase'].toSorted());
    },
  },
  {
    id: 'steps-semver',
    category: 'multi-edit',
    files: semverFiles,
    moduleType: 'commonjs',
    prompt: `${stepsIntro}

1. In src/classes/semver.js, \`comparePre\` and \`compareBuild\` contain the same loop over identifiers. Move it into one function in that file and use it in both. Their results do not change.
2. Add a method \`diff(other)\` to \`SemVer\`. \`other\` is a version string or a \`SemVer\`. It returns the first of \`'major'\`, \`'minor'\`, \`'patch'\`, \`'prerelease'\` and \`'build'\` in which the two versions differ, or \`null\` if they are the same.
3. Add a method \`isStable()\` that is \`true\` if the major version is at least 1 and there is no prerelease.
4. Add a method \`next(release)\` that returns a new \`SemVer\` incremented like \`inc(release)\`, without changing the instance it is called on. It keeps the options of that instance.`,
    solution: [
      {
        file: 'src/classes/semver.js',
        find: '    let i = 0\n    do {\n      const a = this.prerelease[i]',
        through: '} while (++i)',
        replace: '    return compareLists(this.prerelease, other.prerelease)',
      },
      {
        file: 'src/classes/semver.js',
        find: '    let i = 0\n    do {\n      const a = this.build[i]',
        through: '} while (++i)',
        replace: '    return compareLists(this.build, other.build)',
      },
      {
        file: 'src/classes/semver.js',
        find: 'class SemVer {',
        replace: `const compareLists = (left, right) => {
  for (let i = 0; i < Math.max(left.length, right.length); i++) {
    if (left[i] === undefined) return -1
    if (right[i] === undefined) return 1
    if (left[i] !== right[i]) return compareIdentifiers(left[i], right[i])
  }
  return 0
}

class SemVer {`,
      },
      {
        file: 'src/classes/semver.js',
        find: '  // preminor will bump the version up to the next minor release, and immediately',
        replace: `  diff (other) {
    if (!(other instanceof SemVer)) {
      other = new SemVer(other, this.options)
    }
    for (const part of ['major', 'minor', 'patch']) {
      if (this[part] !== other[part]) return part
    }
    if (this.comparePre(other) !== 0) return 'prerelease'
    return this.build.join('.') === other.build.join('.') ? null : 'build'
  }

  isStable () {
    return this.major >= 1 && this.prerelease.length === 0
  }

  next (release) {
    return new SemVer(this.raw, this.options).inc(release)
  }

  // preminor will bump the version up to the next minor release, and immediately`,
      },
    ],
    async check({ load, loadOriginal, read }) {
      assertCount(read('src/classes/semver.js'), /\bcompareIdentifiers\(/gu, 2, 'calls of compareIdentifiers');
      const SemVer = await load('src/classes/semver.js');
      const Original = await loadOriginal('src/classes/semver.js');
      const versions = [
        '1.2.3',
        '1.2.3-a.1',
        '1.2.3-a.b',
        '1.2.3-a',
        '1.2.3+x.1',
        '1.2.3+x.2',
        '1.2.3+x',
        '2.0.0',
        '0.1.0',
        '1.3.0',
        '1.2.4',
      ];
      for (const a of versions) {
        for (const b of versions) {
          for (const method of ['compare', 'compareMain', 'comparePre', 'compareBuild']) {
            assert.equal(new SemVer(a)[method](b), new Original(a)[method](b), `${method}(${a}, ${b})`);
          }
        }
      }
      const diffs = {
        '2.0.0': 'major',
        '1.3.0': 'minor',
        '1.2.4': 'patch',
        '1.2.3-a': 'prerelease',
        '1.2.3+x': 'build',
      };
      for (const [other, expected] of Object.entries(diffs)) {
        assert.equal(new SemVer('1.2.3').diff(other), expected);
        assert.equal(new SemVer(other).diff(new SemVer('1.2.3')), expected);
      }
      for (const [other, expected] of Object.entries({
        '2.3.4-a+x': 'major',
        '1.3.4-a+x': 'minor',
        '1.2.4-a+x': 'patch',
        '1.2.3-a+x': 'prerelease',
      })) {
        assert.equal(new SemVer('1.2.3').diff(other), expected);
      }
      for (const [left, right, expected] of [
        ['1.2.3-a.1', '1.2.3-a.2', 'prerelease'],
        ['1.2.3-a.1', '1.2.3-b.1', 'prerelease'],
        ['1.2.3+x.1', '1.2.3+x.2', 'build'],
        ['1.2.3+x.1', '1.2.3+y.1', 'build'],
      ]) {
        assert.equal(new SemVer(left).diff(right), expected);
        assert.equal(new SemVer(left).diff(new SemVer(right)), expected);
      }
      // oxlint-disable-next-line unicorn/no-null -- the prompt asks for null
      assert.equal(new SemVer('1.2.3-a+x').diff('1.2.3-a+x'), null);
      assert.deepEqual(
        ['1.0.0', '0.9.0', '1.0.0-rc.1', '2.0.0+x'].map((version) => new SemVer(version).isStable()),
        [true, false, false, true]
      );
      for (const version of ['1.2.3', '1.2.3-a.1', '1.2.3+x.1', '1.2.3-a.1+x.1']) {
        for (const release of ['major', 'minor', 'patch', 'prerelease']) {
          const instance = new SemVer(version);
          const { raw, version: normalized, build } = instance.next(release);
          const expected = new Original(version).inc(release);
          assert.deepEqual([raw, normalized, build], [expected.raw, expected.version, expected.build]);
          assert.deepEqual([instance.raw, instance.build], [version, new Original(version).build]);
        }
      }
      const version = new SemVer('v1.2.3-a', { loose: true });
      const next = version.next('minor');
      assert.ok(next instanceof SemVer);
      assert.equal(next.version, '1.3.0');
      assert.equal(next.loose, true);
      assert.equal(new SemVer('1.2.3', { includePrerelease: true }).next('major').includePrerelease, true);
      assert.equal(version.version, '1.2.3-a');
      assert.deepEqual(version.prerelease, ['a']);
    },
  },
  {
    id: 'plain-suggest-bug',
    category: 'no-advantage',
    files: commanderFiles,
    moduleType: 'module',
    seed: [
      {
        file: 'src/suggestSimilar.js',
        find: 'd[i][j] = Math.min(d[i][j], d[i - 2][j - 2] + 1);',
        replace: 'd[i][j] = Math.min(d[i][j], d[i - 1][j - 2] + 1);',
      },
    ],
    prompt: `A user reports a wrong suggestion. \`suggestSimilar('ab-', ['ba'])\` in src/suggestSimilar.js, whose two words are two edits apart, must return an empty string but suggests \`ba\`. Find the cause, which affects other words too, and fix it. Swapping two neighboring characters still counts as one edit.

${finalCheck}`,
    solution: [{ file: 'src/suggestSimilar.js', find: 'd[i - 1][j - 2] + 1', replace: 'd[i - 2][j - 2] + 1' }],
    async check({ load, loadOriginal }) {
      const { suggestSimilar } = await load('src/suggestSimilar.js');
      const original = await loadOriginal('src/suggestSimilar.js');
      const words = [
        'ab-',
        'ba',
        'abc',
        'acb',
        'install',
        'isntall',
        'intsall',
        'uninstall',
        'serve',
        'sevre',
        'sever',
        'list',
        'lsit',
      ];
      for (const word of words) {
        for (const candidate of words) {
          assert.equal(
            suggestSimilar(word, [candidate]),
            original.suggestSimilar(word, [candidate]),
            `${word} ${candidate}`
          );
        }
        assert.equal(suggestSimilar(`--${word}`, words), original.suggestSimilar(`--${word}`, words));
        assert.equal(suggestSimilar(word, words), original.suggestSimilar(word, words));
      }
    },
  },
  {
    id: 'plain-queue',
    category: 'no-advantage',
    files: { 'src/index.js': 'yocto-queue/index.js' },
    moduleType: 'module',
    prompt: `Add a method \`enqueueFront(value)\` to the \`Queue\` class in src/index.js. It adds a value that the next \`dequeue()\` returns, in constant time.

${finalCheck}`,
    solution: [
      {
        file: 'src/index.js',
        find: '\tdequeue() {',
        replace:
          '\tenqueueFront(value) {\n\t\tconst node = new Node(value);\n\t\tnode.next = this.#head;\n\t\tthis.#head = node;\n\t\tthis.#tail ??= node;\n\t\tthis.#size++;\n\t}\n\n\tdequeue() {',
      },
    ],
    async check({ load }) {
      const { default: Queue } = await load('src/index.js');
      const queue = new Queue();
      queue.enqueueFront(2);
      queue.enqueue(3);
      queue.enqueueFront(1);
      assert.equal(queue.size, 3);
      assert.deepEqual([...queue], [1, 2, 3]);
      assert.deepEqual([queue.dequeue(), queue.dequeue(), queue.dequeue(), queue.dequeue()], [1, 2, 3, undefined]);
      assert.equal(queue.size, 0);
      queue.enqueueFront(4);
      queue.enqueue(5);
      assert.equal(queue.peek(), 4);
      assert.deepEqual([...queue.drain()], [4, 5]);
      for (let sequence = 0; sequence < 3 ** 6; sequence++) {
        const actual = new Queue();
        const expected: number[] = [];
        for (let step = 0; step < 6; step++) {
          const operation = Math.floor(sequence / 3 ** step) % 3;
          if (operation === 0) {
            actual.enqueue(step);
            expected.push(step);
          } else if (operation === 1) {
            actual.enqueueFront(step);
            expected.unshift(step);
          } else {
            assert.equal(actual.dequeue(), expected.shift());
          }
          assert.deepEqual([...actual], expected);
          assert.equal(actual.size, expected.length);
        }
      }
      // Copying or walking the queue each time exceeds the time limit of a check. Bun is too fast for that at moving the
      // entries of an array.
      for (const method of ['unshift', 'splice'] as const) {
        const original = Array.prototype[method] as (...args: unknown[]) => unknown;
        Object.defineProperty(Array.prototype, method, {
          value(this: unknown[], ...args: unknown[]) {
            const start = method === 'unshift' ? 0 : Number(args[0]);
            const moved = start < 0 ? -start : this.length - start;
            assert.ok(moved < 1000, `${method} moves many entries`);
            return original.apply(this, args);
          },
        });
      }
      const count = 500_000;
      for (let value = 0; value < count; value++) queue.enqueueFront(value);
      assert.equal(queue.size, count);
    },
  },
  {
    id: 'plain-message',
    category: 'no-advantage',
    files: commanderFiles,
    moduleType: 'module',
    prompt: `When a value is not one of the choices of an option or an argument, the error says \`Allowed choices are low, high.\`. Put each choice in double quotes, as in \`Allowed choices are "low", "high".\`, for both options and arguments.

${finalCheck}`,
    solution: [
      {
        file: 'src/option.js',
        find: "this.argChoices.join(', ')",
        replace: 'this.argChoices.map((choice) => `"${choice}"`).join(\', \')',
      },
      {
        file: 'src/argument.js',
        find: "this.argChoices.join(', ')",
        replace: 'this.argChoices.map((choice) => `"${choice}"`).join(\', \')',
      },
    ],
    async check({ load }) {
      const { Option } = await load('src/option.js');
      const { Argument } = await load('src/argument.js');
      for (const target of [new Option('--level <name>'), new Argument('<level>')]) {
        target.choices(['low', 'high']);
        assert.throws(() => target.parseArg('x'), { message: 'Allowed choices are "low", "high".' });
        assert.equal(target.parseArg('low'), 'low');
      }
    },
  },
];

/** A refactoring does not change behavior, so its check counts what the refactoring has to remove. */
function assertCount(source: string, pattern: RegExp, maximum: number, name: string): void {
  const count = source.match(pattern)?.length ?? 0;
  assert.ok(count <= maximum, `Expected at most ${maximum} ${name}, found ${count}`);
}
