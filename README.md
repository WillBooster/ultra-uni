---
purpose: One single tool covers all static analysis processing.
goals:
  - Replaces oxfmt and oxlint.
  - Covers every static analysis tool as a superset, including code-gauge.
  - Runs in as wide a range of environments as possible, of which Cloudflare Workers is one.
---

# ultra-uni

[![Test](https://github.com/WillBooster/ultra-uni/actions/workflows/test.yml/badge.svg)](https://github.com/WillBooster/ultra-uni/actions/workflows/test.yml)
[![Test rust](https://github.com/WillBooster/ultra-uni/actions/workflows/test-rust.yml/badge.svg)](https://github.com/WillBooster/ultra-uni/actions/workflows/test-rust.yml)
[![wbfy](https://img.shields.io/badge/wbfy-22.13.0-1e90ff.svg)](https://github.com/WillBooster/shared/tree/main/packages/wbfy)

All-in-one metrics, linter, and formatter for multiple languages, built for WebAssembly and Cloudflare Workers.

## Usage

Import the package in Node.js, Bun, Cloudflare Workers (bundled by Wrangler), and Next.js or vinext apps, both in server code and in client components. It loads its WebAssembly binary on import, so the functions need no setup call.

On Node.js, the package reads its WebAssembly binary from beside its own module, so a framework server build must keep the package external:

- Next.js: set `serverExternalPackages: ['ultra-uni']` in `next.config`.
- vinext without the Cloudflare Vite plugin, including static export: set `ssr: { external: ['ultra-uni'] }` in `vite.config`. vinext with the Cloudflare Vite plugin needs nothing.

The Next.js Edge runtime is not supported. In a vinext app built with the Cloudflare Vite plugin whose server code imports the package, leave build-time prerendering (`vinext({ prerender: true })`, off by default) off: it runs the Worker bundle on Node.js, which cannot load the package's WebAssembly import.

```ts
import { detectLanguage, fix, format, lint, measure, supportedLanguages, syntaxTree } from 'ultra-uni';

measure('python', 'def f(x):\n    return 1 if x else 2\n');
// => { lines: { total: 2, code: 2, comment: 0, blank: 0 }, functionCount: 1,
//      cyclomaticComplexity: 3, cognitiveComplexity: 1, maxNestingDepth: 1 }

lint('javascript', 'if (!!ready) start(); \n');
// => [{ rule: 'no-extra-boolean-cast', severity: 'warning',
//       message: 'The double negation is redundant because only the truthiness of the value counts here; remove it',
//       start: { line: 1, column: 5 }, end: { line: 1, column: 12 }, fix: 'safe' },
//     { rule: 'trailing-whitespace', severity: 'warning', message: 'Trailing whitespace',
//       start: { line: 1, column: 22 }, end: { line: 1, column: 23 } }]

fix('javascript', 'if (!!ready) start();\n');
// => 'if (ready) start();\n'

format('javascript', 'const x = 1; \n\n');
// => 'const x = 1;\n'

syntaxTree('typescript', 'const x = 1;');
// => '(program (lexical_declaration (variable_declarator name: (identifier) value: (number))))'
```

Every function throws on an unsupported language, and `syntaxTree` also throws for `text`, which has no grammar.

Supported languages (`supportedLanguages()`): `c`, `cpp`, `csharp`, `css`, `dart`, `haskell`, `html`, `java`, `javascript`, `json`, `json5`, `jsonc`, `jsp`, `kotlin`, `php`, `python`, `ruby`, `rust`, `text`, `tsx`, `typescript`, and `zig`.

`detectLanguage(path)` returns the language of a file, or `undefined`, without reading the file. Pass the path with its directories, because some of them decide too, such as `.vscode`. A `.h` file is `cpp`, which covers most C headers too. A `.json` file is `jsonc` if its path is well known for a tool that accepts comments, such as `tsconfig.json`, and `json` otherwise.

Haskell coverage follows the bundled grammar. GHC unboxed sums produce syntax diagnostics, and formatting requires a successful parse.

### Preprocessor configurations

C, C++, and C# files hold every build that their conditional directives (`#if`, `#ifdef`, `#ifndef`, `#elif`, `#elifdef`, `#elifndef`, `#else`, and `#endif`) can select, so `measure`, `lint`, and `format` analyze all of them instead of one configuration. A configuration is feasible when some definitions of the names its conditions read select it, after the file's own `#define` and `#undef` lines and without reaching an `#error`. When only `#error` leaves no configuration feasible, `#error` does not rule configurations out. The search treats every name that the file does not define, including `__has_include` and similar queries, as free. Included files are not read.

- `measure`: describes the source as written, because that is what a reader has to understand. The code of every arm that some feasible configuration activates counts once, wherever several configurations show it; an arm that no feasible configuration activates counts like a comment. The code is parsed through a set of feasible configurations in which every arm that holds code, directly or in a nested group, and that some feasible configuration activates is active at least once, so code that does not parse as written, such as a signature split across arms, is still measured. Arms that hold only directives and comments, such as `#define` lines that detect a compiler, are searched only inside function bodies, where whether they can be active decides whether their group scores. A function is identified by its position in the file, so two complete definitions in different arms are two functions, while signatures in different arms that share one body are one function. `lines` covers the whole file as written. Conditional directives that do not pair up are repaired as `lint` repairs them.
  - A conditional group inside a function body scores like the control flow it expresses when at least two of its arms can be active, counting the empty `#else` of a group without one: the first such arm's directive like an `if`, each later `#elif`, `#elifdef`, or `#elifndef` like a chained branch (`elif`), and `#else` like an `else`, with the code inside the arms one nesting level deeper for `cognitiveComplexity` and `maxNestingDepth`. The logical operators in the conditions of those directives count as in the condition of an `if`, spelled as written. Groups outside function bodies, such as include guards, add no complexity; their code counts as usual.
- `lint`: reports the diagnostics of a set of feasible configurations in which every arm that any feasible configuration activates is active at least once. Positions refer to the original file, and a diagnostic found in several configurations is reported once. Conditional directives that do not pair up are reported as `syntax-error` diagnostics, and the rest of the file is linted as a compiler reads it after those errors: a stray `#elif`, `#else`, or `#endif`, and an `#elif` or `#else` after `#else`, is skipped, and a group without `#endif` ends at the end of the file.
- `format`: formats the code of every arm through the same set of configurations, throwing when any of them has a syntax error, and keeps a whitespace edit only when every configuration that shows that whitespace makes it, then checks that each configuration still parses to the same tree, and otherwise returns the file unchanged. Conditional directive lines, including their indentation and line endings, never change. When kept text retains CRLF in a uniformly CRLF file, the formatted file keeps that convention.

The search for configurations has a fixed limit on the total work of each call, the same in every environment. A call throws when it reaches the limit, when the solver cannot decide which configurations are feasible, or when no configuration is feasible even though `#error` does not rule configurations out, as when every configuration evaluates an invalid condition such as `#if 1 / 0`. `format` also throws when the conditional directives do not pair up, such as on a missing `#endif`.

### Metrics

- `lines`: a line is `blank` if it holds only whitespace, `comment` if all its tokens belong to comments, and `code` otherwise.
- `functionCount`: functions, methods, constructors, property accessors, and lambdas that have a body; every Ruby block counts as a lambda.
- `cyclomaticComplexity`: McCabe complexity of the whole file: 1, plus 1 per function, plus 1 per conditional (including Rust's `let ... else`), loop, exception handler, chained branch (`elif`, `elsif`, `elseif`), guard (e.g., `case ... when`), case other than a default or an unguarded `_` wildcard (or Haskell's `otherwise` guard), and logical or coalescing operator (`&&`, `||`, `and`, `or`, `xor`, `??`, `?:`, `orelse`, and the short-circuit assignments `&&=`, `||=`, `??=`).
- `cognitiveComplexity`: a simplified SonarSource cognitive complexity: 1 plus the nesting level per conditional, loop, handler, and switch (Rust's `let ... else` scores only through its `else`); 1 per `else` branch of a conditional, loop, or handler (not the `else` of a ternary expression or of a switch), chained branch (`elif`, `elsif`, `elseif`), or guard (e.g., `case ... when`); and 1 per sequence of the same logical operator (grouping parentheses start a new sequence). A function nested inside another function also raises the nesting level by 1. The `if` of an `else if` scores only through its `else`, without a point or nesting level of its own.
- `maxNestingDepth`: the deepest nesting of conditionals, loops, handlers, and switches.

CSS, HTML, JSON, JSP, and text have no functions or control flow, so their complexity metrics are omitted (`undefined`).

### Linting and formatting

PHP analysis uses the grammar for `short_open_tag=Off`. Use `<?php` or `<?=` to mark PHP code. The grammar treats a bare `<?` in a template as text, so PHP syntax checks, code formatting, and complexity metrics skip statements written inside a short tag.

Each diagnostic has a stable rule ID and a half-open range. Lines and columns start at 1. Columns count UTF-16 code units, so subtracting 1 gives a JavaScript string index within the line.

| Rule                  | What it reports                                                                                                   |
| --------------------- | ----------------------------------------------------------------------------------------------------------------- |
| `syntax-error`        | Unexpected or missing syntax that the grammar of a parsed language detects                                        |
| `trailing-whitespace` | Spaces or tabs at the end of a line outside protected values                                                      |
| `unreachable-code`    | The first unreachable statement after a direct return, throw, raise, break, or continue in a Java or Python block |
| `empty-conditional`   | A semicolon serving as the entire body of an `if`                                                                 |
| `duplicate-case`      | A repeated literal with the same spelling among the direct cases of a C, C++, or PHP switch                       |
| `duplicate-key`       | A repeated simple quoted key in a Python dictionary                                                               |
| `duplicate-attribute` | Repeated HTML attributes (case-insensitive) or JSX attributes (case-sensitive)                                    |
| `bare-except`         | A Python exception handler with no exception type                                                                 |

`syntax-error` has the severity `error`, and every other rule `warning`. The `rules` option of `lint` and `fix` changes the severity of a rule or turns it off:

```ts
lint('javascript', source, { rules: { 'no-debugger': 'error', 'no-unused-vars': 'off' } });
```

### JavaScript and TypeScript rules

JavaScript, TypeScript, and TSX also have the rules below, which are all on by default. They keep the names and the usual meaning they have in ESLint and its plugins.

- ESLint: `constructor-super`, `for-direction`, `getter-return`, `no-async-promise-executor`, `no-caller`, `no-class-assign`, `no-compare-neg-zero`, `no-cond-assign`, `no-const-assign`, `no-constant-binary-expression`, `no-constant-condition`, `no-control-regex`, `no-debugger`, `no-delete-var`, `no-dupe-class-members`, `no-dupe-else-if`, `no-dupe-keys`, `no-duplicate-case`, `no-empty-character-class`, `no-empty-pattern`, `no-empty-static-block`, `no-eval`, `no-extra-boolean-cast`, `no-func-assign`, `no-global-assign`, `no-import-assign`, `no-invalid-regexp`, `no-irregular-whitespace`, `no-loss-of-precision`, `no-misleading-character-class`, `no-new-native-nonconstructor`, `no-nonoctal-decimal-escape`, `no-obj-calls`, `no-self-assign`, `no-self-compare`, `no-setter-return`, `no-shadow-restricted-names`, `no-sparse-arrays`, `no-this-before-super`, `no-unassigned-vars`, `no-unreachable`, `no-unsafe-finally`, `no-unsafe-negation`, `no-unsafe-optional-chaining`, `no-unused-expressions`, `no-unused-labels`, `no-unused-private-class-members`, `no-unused-vars`, `no-useless-backreference`, `no-useless-catch`, `no-useless-escape`, `no-useless-rename`, `no-with`, `require-yield`, `use-isnan`, `valid-typeof`
- `oxc`: `oxc/bad-array-method-on-arguments`, `oxc/bad-char-at-comparison`, `oxc/bad-comparison-sequence`, `oxc/bad-match-all-arg`, `oxc/bad-min-max-func`, `oxc/bad-object-literal-comparison`, `oxc/bad-replace-all-arg`, `oxc/const-comparisons`, `oxc/double-comparisons`, `oxc/missing-throw`, `oxc/number-arg-out-of-range`, `oxc/only-used-in-recursion`, `oxc/uninvoked-array-callback`
- `typescript`: `typescript/no-extra-non-null-assertion`, `typescript/no-misused-new`, `typescript/no-non-null-asserted-optional-chain`, `typescript/no-this-alias`, `typescript/no-unnecessary-parameter-property-assignment`, `typescript/no-wrapper-object-types`, `typescript/prefer-as-const`, `typescript/prefer-namespace-keyword`
- `unicorn`: `unicorn/no-await-in-promise-methods`, `unicorn/no-empty-file`, `unicorn/no-invalid-fetch-options`, `unicorn/no-invalid-remove-event-listener`, `unicorn/no-single-promise-in-promise-methods`, `unicorn/no-unnecessary-await`, `unicorn/no-useless-fallback-in-spread`, `unicorn/no-useless-length-check`, `unicorn/no-useless-spread`, `unicorn/prefer-set-size`, `unicorn/prefer-string-starts-ends-with`

The rules see one file and no types. Rules that need type information, such as `typescript/no-floating-promises`, `typescript/await-thenable`, and `typescript/unbound-method`, do not exist here; use typescript-eslint or tsgolint for them. In code with a syntax error, they report nothing but `syntax-error`, because they would misread the code around it.

A finding should mean that the code needs a change, so some rules differ from their originals:

| Rule                                                                            | Difference                                                                                                                                                                                                                                                                                                                                                                                                                | Reason                                                                                                                      |
| ------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------- |
| `no-unused-vars`                                                                | Accepts names that start with `_`, properties left out of a rest (`const { a, ...rest } = b`), Express error handlers with four parameters, parameters of `override` methods, JSX factories (`React`, `h`, and names in `@jsx` comments), ambient declarations, and top-level names of a script (a file with no top-level `import` or `export`, no `#!` line, and no use of the global `require`, `module`, or `exports`) | The name is needed although nothing in the source reads it                                                                  |
| `no-empty-pattern`                                                              | Accepts `{}` and `[]` as a parameter                                                                                                                                                                                                                                                                                                                                                                                      | They skip a parameter that the function does not need                                                                       |
| `no-unused-private-class-members`                                               | Accepts classes without code                                                                                                                                                                                                                                                                                                                                                                                              | A declaration names private members so that other types do not match it                                                     |
| `getter-return`                                                                 | Accepts a getter that ends in a call, and in TypeScript one that ends in a `switch` without a default                                                                                                                                                                                                                                                                                                                     | The call may always throw, and the `switch` may cover every case                                                            |
| `no-setter-return`                                                              | Accepts `return` with a value that acts, such as an assignment or a call                                                                                                                                                                                                                                                                                                                                                  | The setter does its work there                                                                                              |
| `no-unused-expressions`                                                         | Accepts `a && f()`, `a ? f() : g()`, `!function () {}()`, reads such as `count`, `this.name`, and `expect(x).to.be.true`, and type checks such as `kind satisfies never`; reports unfinished assertions such as `expect(x).not`                                                                                                                                                                                           | The accepted forms act: a read can run a getter or subscribe to a value, and under a JSDoc comment it declares the property |
| `no-useless-escape`                                                             | Checks only strings and templates, and accepts escaped quotes and `\/`                                                                                                                                                                                                                                                                                                                                                    | These escapes are harmless and often clearer, and a regular expression can be meant for another engine                      |
| `no-control-regex`                                                              | Reports only control characters written as themselves                                                                                                                                                                                                                                                                                                                                                                     | `\x00-\x1f` is how code that sanitizes input names them                                                                     |
| `no-dupe-keys`, `no-dupe-class-members`, `no-duplicate-case`, `no-dupe-else-if` | Point at the later duplicate                                                                                                                                                                                                                                                                                                                                                                                              | That is the one to rename or remove                                                                                         |
| `no-dupe-else-if`                                                               | Accepts repeated conditions with calls                                                                                                                                                                                                                                                                                                                                                                                    | A call can return another value the second time                                                                             |
| `no-cond-assign`                                                                | Accepts `while (item = items.next())`, `while (node = node.parent)`, and `if (a.on = !a.on)`                                                                                                                                                                                                                                                                                                                              | They compute the next value, which nobody writes for a comparison                                                           |
| `no-func-assign`                                                                | Accepts a function that replaces itself                                                                                                                                                                                                                                                                                                                                                                                   | It does its set-up only once                                                                                                |
| `require-yield`                                                                 | Accepts a generator that only throws                                                                                                                                                                                                                                                                                                                                                                                      | It fulfills an interface                                                                                                    |
| `no-self-assign`                                                                | Accepts `x = x as T` and `x = /** @type {T} */ (x)`                                                                                                                                                                                                                                                                                                                                                                       | The assignment narrows the type of the variable                                                                             |
| `no-unassigned-vars`                                                            | Accepts `let x!: T`, `var undefined`, top-level names of a script, and the variable of a JSX `ref={x}`                                                                                                                                                                                                                                                                                                                    | Something else assigns it, such as the Solid compiler                                                                       |
| `no-constant-binary-expression`                                                 | Accepts `(x = new X()) && f(x)` and `0 && (module.exports = { a })`                                                                                                                                                                                                                                                                                                                                                       | `&&` only puts the assignment first; Node.js reads the export names from the second form                                    |
| `no-unreachable`                                                                | Reports adjacent statements once and accepts a `break` after a `return`                                                                                                                                                                                                                                                                                                                                                   | One mistake needs one finding                                                                                               |
| `no-constant-condition`                                                         | Accepts literal conditions of loops such as `while (true)`, and placeholders such as `"_DEV_"`                                                                                                                                                                                                                                                                                                                            | They are deliberate; a build replaces the placeholders                                                                      |
| `no-self-compare`                                                               | Reports only `<` and `>`                                                                                                                                                                                                                                                                                                                                                                                                  | `x !== x` and `x >= x` are traditional tests for NaN                                                                        |
| `no-loss-of-precision`                                                          | Reports only integers and overflow                                                                                                                                                                                                                                                                                                                                                                                        | Extra decimals round harmlessly                                                                                             |
| `no-shadow-restricted-names`                                                    | Accepts `globalThis`, and an `undefined` parameter or a `var undefined` without a value                                                                                                                                                                                                                                                                                                                                   | Polyfills define `globalThis`, and the others hold `undefined` anyway                                                       |
| `no-unsafe-optional-chaining`                                                   | Leaves `(a?.b)!.c` to `typescript/no-non-null-asserted-optional-chain`, and accepts `(a \|\| [])?.b`                                                                                                                                                                                                                                                                                                                      | One mistake needs one finding, and `[]` is never `undefined`                                                                |
| `oxc/bad-comparison-sequence`                                                   | Accepts an equality whose right side is a boolean, as in `a === b !== !c`                                                                                                                                                                                                                                                                                                                                                 | It compares two boolean results on purpose                                                                                  |
| `oxc/const-comparisons`                                                         | Also reports `x === 1 && x === 2` and `x !== 1 \|\| x !== 2`                                                                                                                                                                                                                                                                                                                                                              | The result is as constant as that of a range                                                                                |
| `oxc/double-comparisons`                                                        | Accepts `a < b \|\| a > b`                                                                                                                                                                                                                                                                                                                                                                                                | It differs from `a !== b` for dates and NaN                                                                                 |
| `oxc/only-used-in-recursion`                                                    | Skips methods                                                                                                                                                                                                                                                                                                                                                                                                             | Another class may fix their parameters                                                                                      |
| `typescript/no-misused-new`                                                     | Reports only `constructor` in an interface                                                                                                                                                                                                                                                                                                                                                                                | `new (): T` in the interface `T` describes a constructor variable of the same name                                          |
| `typescript/no-this-alias`                                                      | Reports an alias only when `this` is available at each use and has the same type, also in JavaScript                                                                                                                                                                                                                                                                                                                      | Elsewhere the alias is necessary or walks a chain of objects                                                                |
| `typescript/prefer-as-const`                                                    | Accepts annotations such as `const a: 'x' = 'x'`                                                                                                                                                                                                                                                                                                                                                                          | Isolated declarations need them                                                                                             |
| `unicorn/no-empty-file`                                                         | Accepts a file with a comment                                                                                                                                                                                                                                                                                                                                                                                             | The comment says why the file exists                                                                                        |
| `unicorn/no-invalid-fetch-options`                                              | Without a `method`, reports only when the first argument is certainly a URL                                                                                                                                                                                                                                                                                                                                               | A `Request` brings its own method                                                                                           |
| `unicorn/no-useless-spread`                                                     | Accepts `for (const x of [...xs])`, `[...x.map(f)]` unless `x` is known to be an array, and `...['-f', file]` beside other items                                                                                                                                                                                                                                                                                          | The copy protects the loop from changes to `xs`, `map` of an iterator returns no array, and the inner array groups items    |
| `unicorn/no-useless-length-check`                                               | Reports only checks beside the call that repeats them                                                                                                                                                                                                                                                                                                                                                                     | A check around a whole loop can make its intent clearer                                                                     |

These default rules of oxlint are missing on purpose:

- `no-ex-assign`: code that assigns to a caught error wraps or replaces it on purpose.
- `no-iterator`: no current code uses `__iterator__`.
- `oxc/erasing-op`: `x * 0` keeps the sign of `x` and gives `NaN` for infinite values, and `stride * 0` spells out an offset.
- `typescript/no-duplicate-enum-values`: equal values are usually aliases, such as a new name beside a deprecated one.
- `typescript/no-useless-empty-export`: a redundant `export {}` does no harm, and in a declaration file it keeps the other declarations private.
- `typescript/no-unsafe-declaration-merging`: merging an interface into a class is how TypeScript code declares the members of mixins.
- `typescript/triple-slash-reference`: some type packages can be loaded only this way.
- `unicorn/no-new-array`: `new Array(size)` is the usual way to allocate an array; `oxc/uninvoked-array-callback` reports the mistake that it causes.
- `unicorn/no-thenable`: objects with a `then` method are thenables on purpose, such as a promise that never settles.

`eslint-disable`, `eslint-enable`, `eslint-disable-line`, and `eslint-disable-next-line` comments, and the same with `oxlint-`, turn off all or the listed rules. They do not affect `syntax-error`.

`fix` applies the fixes of the diagnostics with `fix: 'safe'`, which keep the behavior of the program. `fix(language, source, { unsafe: true })` also applies the fixes with `fix: 'unsafe'`, such as removing an unused variable; review the result. A fix never introduces a syntax error or drops a comment. Source with a syntax error and source in other languages is returned unchanged.

### Formatting

`format` trims trailing whitespace and trailing blank lines, normalizes CRLF to LF, and adds a final newline to non-empty code. It preserves whitespace in literals, JSX text, CSS custom properties, preformatted HTML and attribute values, Ruby data sections, PHP and JSP template text, and embedded JSP code. A protected value that reaches the end of the file keeps its original ending.

| Language                               | Additional formatting                                                                                               |
| -------------------------------------- | ------------------------------------------------------------------------------------------------------------------- |
| CSS, Dart, JavaScript, TypeScript, TSX | Two-space block indentation, statement or declaration breaks, and spacing around supported operators and separators |
| C#, Java, PHP, Rust, Zig               | Four-space block indentation, statement breaks, and spacing around supported operators and separators               |
| Kotlin, Python                         | Inline spacing for operators, parameters, and argument lists                                                        |

JavaScript, TypeScript, and TSX also format named imports and exports, object destructuring, and ternary expressions.

For example, `format('javascript', 'function add(a,b){return a+b;}')` returns:

```js
function add(a, b) {
  return a + b;
}
```

#### JSON, JSON with comments, and JSON5

The layout aims for lines of at most 100 columns; a long string, for example, still takes more. The result does not depend on the layout of the input, except for blank lines, of which one stays between entries on different lines, and the lines that comments are on.

- An object that is a member's value or the whole file has one member per line. Such objects grow, and each edit then changes only its own line.
- An object in an array stays on one line if it fits, like a row of a table.
- An array stays on one line if it fits, unless it has several non-empty objects or arrays, which each get a line.
- Numbers fill each line, because one number per line hides their structure.
- `json` and `jsonc` have no trailing commas, because many parsers that accept comments reject them. `json5` has them where the brackets are on different lines, so that adding an entry changes one line.
- `json5` keys that are plain ASCII names have no quotes, and strings use double quotes unless single quotes take fewer escapes.
- A comment with `ultra-uni-ignore`, `prettier-ignore`, or `oxfmt-ignore` keeps the entry after it as written.

`lint` reports syntax that the language does not have as `syntax-error`: comments, trailing commas, and other JSON5 syntax in `json`, and JSON5 syntax other than comments and trailing commas in `jsonc`. `format` still accepts such files, and files without a value, and removes trailing commas.

Formatting throws on syntax errors. It reparses layout changes and keeps the previous layout when the syntax tree would change. Rust macro token trees keep their inline layout.

## Development

Tools are pinned in `mise.toml` (including zig and wasm-bindgen) and the Rust toolchain in `rust-toolchain.toml`, which mise also reads; run `mise install`, then `bun install` and `bun run test`.

The module documentation of `crates/ultra-uni/src/formatter/mod.rs` explains how to write a formatter.
