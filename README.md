---
purpose: AI coding agents finish correct edits with fewer retries and fewer tokens, in every language they work in.
goals:
  - Every finding is a real problem; a missed problem is better than a false one.
  - Every finding gives the location and the change needed to fix it without another lookup.
  - Mistakes typical of AI agents are caught in every supported language.
  - Output and formatted code cost few tokens and keep later edits small and unambiguous.
  - Runs wherever agents run, including Cloudflare Workers.
nonGoals:
  - Layout or rules that only improve human readability.
  - Output or option compatibility with oxfmt and oxlint.
  - Replacing language compilers and type checkers.
milestones:
  - Agents complete a fixed set of editing tasks at least as often, with fewer total tokens, as with oxlint --format agent and oxfmt.
---

# ultra-uni

[![npm version](https://img.shields.io/npm/v/ultra-uni.svg)](https://www.npmjs.com/package/ultra-uni)
[![license](https://img.shields.io/npm/l/ultra-uni.svg)](https://www.npmjs.com/package/ultra-uni)
[![Test](https://github.com/WillBooster/ultra-uni/actions/workflows/test.yml/badge.svg)](https://github.com/WillBooster/ultra-uni/actions/workflows/test.yml)
[![Test rust](https://github.com/WillBooster/ultra-uni/actions/workflows/test-rust.yml/badge.svg)](https://github.com/WillBooster/ultra-uni/actions/workflows/test-rust.yml)
[![semantic-release](https://img.shields.io/badge/%20%20%F0%9F%93%A6%F0%9F%9A%80-semantic--release-e10079.svg)](https://github.com/semantic-release/semantic-release)
[![wbfy](https://img.shields.io/badge/wbfy-22.16.3-1e90ff.svg)](https://github.com/WillBooster/shared/tree/main/packages/wbfy)

Linter, formatter and metrics for AI coding agents, in one package for many languages. Runs in Node.js, Bun, browsers and Cloudflare Workers.

## Usage

```sh
npm install ultra-uni
npx ultra-uni measure src
```

Import the package in Node.js, Bun, Cloudflare Workers (bundled by Wrangler), and Next.js or vinext apps, both in server code and in client components. The functions need no setup call.

Node.js, Bun and the CLI load a prebuilt Node-API addon on macOS (arm64 and x64), Linux (arm64 and x64, glibc or musl) and Windows (x64). The matching optional dependency must have the same version as `ultra-uni`. When it is missing or cannot load, the package uses the bundled WebAssembly binary. Set `ULTRA_UNI_WASM=1` before import to force WebAssembly. Browsers and Cloudflare Workers always use WebAssembly.

The WebAssembly binary holds compressed parser tables for almost every grammar. The first call that needs a grammar unpacks its tables, which takes from 1 ms to about 25 ms on a recent laptop, the longest for C and C++. Later calls that use the same WebAssembly instance skip this. The native addon uses the same formatting limits as WebAssembly so that switching engines preserves layout on large files.

In Cloudflare Workers the `workerd` entry point checks the memory needed to parse, analyze and format a file. When a check fails, the call throws an error with the message `Worker memory budget exceeded`. This also applies to `fix` and `typeCheck`. Treat it as a resource error and keep the original file. A later call on a smaller input can use the same Worker. Node.js, Bun and browser imports leave these checks disabled.

The Worker limits Wasm memory to 110 MiB. Every growth request checks that limit. An operation that would exceed it stops before allocating more pages. The Worker discards the interrupted instance and clears the memory for a new instance of the same compiled module. Calls are synchronous. A nested call from a callback such as an option's `toJSON` is rejected.

Wasm retains pages after a call. The Worker also estimates space for string arguments and JavaScript results alongside those pages, allowing up to 127 MiB combined in a 128 MiB isolate. It reserves two bytes per UTF-16 code unit of input, even for ASCII text, including project paths and contents. Returning a large syntax tree can exceed the allowance even when measuring the file succeeds. The estimates can be conservative and cannot account for all JavaScript objects, concurrent requests or other memory used by the application.

On Node.js, the package resolves the native addon or reads its WebAssembly binary relative to its own module, so a framework server build must keep the package external:

- Next.js: set `serverExternalPackages: ['ultra-uni']` in `next.config`.
- vinext without the Cloudflare Vite plugin, including static export: set `ssr: { external: ['ultra-uni'] }` in `vite.config`. vinext with the Cloudflare Vite plugin needs nothing.

The Next.js Edge runtime is not supported. In a vinext app built with the Cloudflare Vite plugin whose server code imports the package, leave build-time prerendering (`vinext({ prerender: true })`, off by default) off: it runs the Worker bundle on Node.js, which cannot load the package's WebAssembly import.

```ts
import { detectLanguage, fix, format, lint, measure, supportedLanguages, syntaxTree } from 'ultra-uni';

measure('python', 'def f(x):\n    return 1 if x else 2\n');
// => { lines: { total: 2, code: 2, comment: 0, blank: 0 }, functionCount: 1,
//      cyclomaticComplexity: 3, cognitiveComplexity: 1, ncss: 2, maxNestingDepth: 1,
//      functions: [{ start: { line: 1, column: 1 }, end: { line: 2, column: 25 },
//                    cyclomaticComplexity: 2, cognitiveComplexity: 1, ncss: 2, maxNestingDepth: 1 }] }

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

For editors and services, two operations return an `EditResult` with `code` and `diagnostics`.

- `lintAndFix(language, source, options)` accepts the options of `fix`. The code is the result of `fix`, and the diagnostics are what `lint` reports on that result. The last fix pass can supply both, even when there was nothing to fix.
- `formatWithDiagnostics(language, source)` returns formatted code with an empty diagnostics array on success. When syntax errors with a known location prevent formatting, it returns the original code and those syntax errors. For an incomplete statement in C or C++ it returns only the place and the missing semicolon, comma or operand. `lint` accepts a C call without a semicolon if it is alone on its line, because it can be a macro. The formatter can accept code that the linter flags, including JSON5 syntax in JSON. Run `lint` for a separate validity check. Failures without syntax diagnostics and Worker budget errors still throw.

Use `formatFiles(files, options)` to format an in-memory map of paths to source strings. The options match `format`. The result contains two maps keyed by every input path, `files` for the resulting text and `diagnostics` for syntax errors that prevented formatting. A syntax rejection keeps that file intact as in `formatWithDiagnostics`. Unknown file types pass through unchanged with no diagnostics. Other failures, including Worker memory limits, throw.

Use `verifyFiles` for single-file lint with optional formatting, fixes and project checks. Both batch operations require well-formed UTF-16 paths and contents. They reject unpaired surrogates because a round trip through UTF-8 would change the returned text. Both apply `sortPackageJson` only to files named `package.json`.

```ts
import { verifyFiles } from 'ultra-uni';

const { files, lint, types } = verifyFiles(
  {
    'lib.ts': 'export const load = async () => 42',
    'app.ts': 'import {load} from "./lib.js"; load()',
  },
  {
    format: {},
    fix: 'safe',
    lint: { rules: { 'no-debugger': 'error' } },
    project: { rules: { 'typescript/no-floating-promises': 'error' } },
  }
);
// lint['app.ts'][0].start locates the unhandled promise in files['app.ts'].
```

Processing runs in order. `format` accepts formatter options. On syntax rejection it keeps the original text, and `lint` has the syntax errors of `formatWithDiagnostics`. A `fix` of `'safe'` applies safe fixes, while `'unsafe'` also permits changes to behavior. The `lint` and `project` settings match `lint` and `checkProject`. All diagnostics refer to the returned files. Project lint appears alongside single-file findings in `lint`, and type errors appear in `types`. Each map includes every input path, with unknown file types preserved and empty arrays for checks that did not run. With `project`, all paths must be project-relative and distinct after normalization. Without fixes, the two lint passes share JavaScript and TypeScript syntax and bindings.

Supported languages (`supportedLanguages()`): `c`, `cpp`, `csharp`, `css`, `dart`, `dunlin`, `go`, `graphql`, `haskell`, `html`, `java`, `javascript`, `json`, `json5`, `jsonc`, `jsp`, `kotlin`, `less`, `markdown`, `php`, `python`, `ruby`, `rust`, `scss`, `text`, `tsx`, `typescript`, `vue`, `yaml`, and `zig`.

`detectLanguage(path)` returns the language of a file, or `undefined`, without reading the file. Pass the path with its directories, because some of them decide too, such as `.vscode`. A `.h` file is `cpp`, which covers most C headers too. A `.json` file is `jsonc` if its path is well known for a tool that accepts comments, such as `tsconfig.json`, and `json` otherwise. The extensions `.graphql`, `.graphqls` and `.gql` select `graphql`.

Haskell coverage follows the bundled grammar. GHC unboxed sums produce syntax diagnostics, and formatting requires a successful parse.

### Command line

Install `ultra-uni` in the project and run the CLI with Node.js 20 or newer or Bun.

```sh
bunx ultra-uni lint --deny-warnings src/*.ts
bunx ultra-uni lint --type-check --max-warnings 0 src package.json
bunx ultra-uni lint --type-check --load-declarations src
bunx ultra-uni lint --config rules.json --fix src/app.ts
bunx ultra-uni lint --limit 1000 src
bunx ultra-uni format --check --language typescript --language tsx src
bunx ultra-uni format --write src/app.ts
bunx ultra-uni format --stdin-filepath src/app.ts < src/app.ts
bunx ultra-uni measure src/app.ts src/util.ts
bunx ultra-uni clones src
```

Supply files or directories. The shell expands wildcards. The CLI resolves parent directories and uses physical paths for language detection and deduplication. Input must be UTF-8 without NUL bytes. Explicit files must have a supported language and bypass automatic exclusions. A symbolic link as a path argument is an error.

Directory searches skip symlinked inputs, nested Git repositories, unknown file types and common dependency, build, fixture, lock and minified files. They read `.gitignore` and `.ultra-uniignore`, plus `.eslintignore` for lint or `.prettierignore` for format. Each file applies to its directory and descendants. Searches include ancestor rules up to the repository root. These automatic ignore files must be regular files. A symlink in place of one stops the search before any edits, because skipping it could expose excluded files to writes.

Use `--language <name>`, `--ignore-path <file>` and `--ignore-pattern <pattern>` to filter the selection, including explicit files. Each option can be repeated. Ignore patterns use Git syntax relative to the working directory, or the selected directory for paths outside it. User patterns are case-sensitive unless Git reports `core.ignoreCase=true` for the project. Use `--no-error-on-unmatched-pattern` to allow an empty selection. Missing paths still fail.

The directory names `build`, `coverage`, `dist`, `target` and `vendor` are skipped during traversal with that exact capitalization, even when an ignore pattern re-includes them. For a source directory with one of these names, pass it explicitly. Ignore files still apply. An explicitly selected nested repository uses its own Git settings.

Add `--cache` to `lint` or `format` to reuse clean single-file checks. The CLI matches each selected file's contents, language and tool build against the latest fingerprint for its path and options in `.cache/ultra-uni`. It always runs requested project checks because another file can change their results. Each new clean result appends about 136 bytes. Old entries stay on disk until you delete that directory to clear the cache.

Use `--stdin-filepath` with any command to read standard input and infer the language from a virtual path. For example, when `.vscode` links to a shared directory, `lint .vscode/settings.json` uses the target directory's JSON dialect. Use `lint --stdin-filepath .vscode/settings.json < .vscode/settings.json` to request JSONC. Standard input mode never writes files.

- `lint` runs single-file checks. The optional JSON configuration takes the same `rules` and `sourceType` as `lint`. For example, `{"rules":{"eqeqeq":"error","no-debugger":"off"}}` enables strict equality checks and disables debugger warnings. `--fix` edits files and reports the remaining findings. Use `--fix --unsafe` or `--fix-dangerously` to permit changes that can affect behavior.
- `lint` prints the files with findings, those with errors first, and one line per message and kind of fix with the lines it applies to. Only the first line for a message states its text, so a line without text repeats a message given above. When findings differ only in quoted names, the text has `$1`, `$2` and so on, and the names follow each line number. Backticks enclose a name that contains spaces or punctuation that would be ambiguous, and a name with a backtick or a line break is a JSON string. A number such as `#2` tells apart the messages of one rule. `error` marks the findings that fail the command regardless of warning limits. `[safe fix]` marks those that `--fix` corrects and `[unsafe fix]` those that also need `--unsafe`. A UTF-16 column follows the line number in lines over 200 UTF-16 code units. In shorter lines it is left out when the finding starts where the quoted names first occur, or at the first code of a line that has none of them. The last line counts all findings. For structured results, call the JavaScript API.

  ```text
  src/app.ts
   error TS2322 12:9 `"x"` number, 30:9 `1` string: Cannot assign '$1' to '$2'.
   no-useless-rename [safe fix] 3: This renames `load` to itself; write `load` once
   no-unused-vars [unsafe fix] 18 index, 24 key: The parameter `$1` is never used; remove it or start its name with `_`
  src/util.ts
   no-unused-vars [unsafe fix] 7 options
  2 errors, 4 warnings, 1 fixable with --fix
  ```

- `--limit N` sets how many findings `lint`, groups `clones` and functions `measure` print. The defaults are 200, 50 and 10. The last line of `lint` and `clones` and the heading of the functions in `measure` give the limit that shows everything. The exit status and warning limits of `lint` count every finding.
- `lint --fix` and `format --write` print `changed <file>: ` and the changed lines for each file they rewrite, as in `changed src/app.ts: 3, 7-9 (+2), after 11 (-4)`. Line numbers refer to the file after that command. The number in parentheses is the net change in lines, which shifts all that follows. `after 11` means that lines were only deleted after line 11. Beyond 20 ranges, close ones are joined over the unchanged lines between them.
- `lint --type-aware` also runs the project lint rules on the selected files after fixes. `--type-check` includes these rules and TypeScript errors. Use `--project-config <file>` for a JSON object of `checkProject` options. Pass all relevant project sources, declarations and package manifests under the working directory. Project checks require files on disk and do not infer settings from `tsconfig.json`.
- Add `--load-declarations` to either project check to read referenced `.d.ts`, `.d.mts` and `.d.cts` files in `node_modules` as type context. The CLI follows imports, re-exports and explicit triple-slash references using TypeScript package resolution with the project's `moduleResolution` setting. It reads package manifests from disk for this lookup and looks up `@types/node` for Node built-ins such as `node:fs` and `path`. Dependencies added this way are never linted, diagnosed or edited. The CLI does not scan installed packages for ambient types, load dependency implementations or add local source files to your selection. Without this option the checker sees only selected files.
- `lint --quiet` hides warnings. `--max-warnings N` counts them across all files even when hidden. `--deny-warnings` is equivalent to `--max-warnings 0`.
- `lint --type-check -A all` reports syntax and type errors only. `-A all` (or `--allow all`) excludes other findings from the output and warning count and prevents fixes. Without `--type-check` it reports only syntax diagnostics.
- `format` lists files that need formatting. Use `--write` to update them. With standard input it prints the formatted text unless you pass `--check`. When syntax errors prevent formatting, it reports the first 20 on standard error. It can also format code that `lint` rejects, such as JSON5 syntax in JSON, so use `lint` to check validity.
- `measure` prints the totals of `summarizeFiles`. Below them it lists the functions of cognitive complexity above 15 as `<file>:<lines> <name> <complexity>` with the lines and costs of their [`cognitiveBlocks`](#metrics). The complexity of a function includes its nested functions, which are listed too when they exceed 15 themselves. The order is by complexity without those listed nested functions, highest first. Functions that only wrap listed ones come last. An input failure suppresses the result.
- `clones` prints one line per group of [`findClones`](#copied-code), such as `7 redundant: a.ts:1-7,20-26 b.ts:2-8`, with the redundant lines and the range of every copy. A range includes lines that do not match. `--min-tokens`, `--min-similarity` and `--max-gap-tokens` set the options. An input failure suppresses the result.

The CLI stages changes in the file's directory, checks the staged file's owner, group and mode and renames it into place. This requires a writable directory. It uses `cp -p` on Unix to copy file permissions, including ACLs where the platform supports them. On Windows the replacement can inherit directory permissions. The CLI refuses to split hard links. An error on one file does not undo changes to other files.

Exit status 1 means lint errors, warnings above the selected limit, or formatting differences in check mode. Invalid input, failed operations and an unexpected empty file selection return 2. Successful commands return 0.

### Preprocessor configurations

C, C++, and C# files hold every build that their conditional directives (`#if`, `#ifdef`, `#ifndef`, `#elif`, `#elifdef`, `#elifndef`, `#else`, and `#endif`) can select, so `measure`, `lint`, and `format` analyze all of them instead of one configuration. A configuration is feasible when some definitions of the names its conditions read select it, after the file's own `#define` and `#undef` lines and without reaching an `#error`. When only `#error` leaves no configuration feasible, `#error` does not rule configurations out. The search treats every name that the file does not define, including `__has_include` and similar queries, as free. Included files are not read.

- `measure`: describes the source as written, because that is what a reader has to understand. The code of every arm that some feasible configuration activates counts once, wherever several configurations show it; an arm that no feasible configuration activates counts like a comment. The code is parsed through a set of feasible configurations in which every arm that holds code, directly or in a nested group, and that some feasible configuration activates is active at least once, so code that does not parse as written, such as a signature split across arms, is still measured. Arms that hold only directives and comments, such as `#define` lines that detect a compiler, are searched only inside function bodies, where whether they can be active decides whether their group scores; elsewhere their `#include` and `#define` lines count in `ncss` unless the condition is `0`. A function is identified by its position in the file, so two complete definitions in different arms are two functions, while signatures in different arms that share one body are one function. `lines` covers the whole file as written. Conditional directives that do not pair up or that lack an identifier after `#ifdef`, `#ifndef`, `#elifdef`, or `#elifndef` are repaired as `lint` repairs them. Where `lint` would throw because the directives cannot be analyzed, `measure` still measures the text as written, scores no directive as a branch, and sets `directivesIgnored: true`.
  - A conditional group inside a function body scores like the control flow it expresses when at least two of its arms can be active, counting the empty `#else` of a group without one: the first such arm's directive like an `if`, each later `#elif`, `#elifdef`, or `#elifndef` like a chained branch (`elif`), and `#else` like an `else`, with the code inside the arms one nesting level deeper for `cognitiveComplexity` and `maxNestingDepth`. The logical operators in the conditions of those directives count as in the condition of an `if`, spelled as written. Groups outside function bodies, such as include guards, add no complexity; their code counts as usual.
- `lint`: reports the diagnostics of a set of feasible configurations in which every arm that any feasible configuration activates is active at least once. Positions refer to the original file, and a diagnostic found in several configurations is reported once. Conditional directives that do not pair up or that lack an identifier after `#ifdef`, `#ifndef`, `#elifdef`, or `#elifndef` are reported as `syntax-error` diagnostics, and the rest of the file is linted after repairing them: a missing identifier is treated as an unknown condition, a stray `#elif`, `#else`, or `#endif`, and an `#elif` or `#else` after `#else`, is skipped, and a group without `#endif` ends at the end of the file.
- `format` of C and C++ lays out combinations of arms whose brackets balance, [as described below](#c-and-c).
- `format` of C#: formats the code of every arm through the same set of configurations, throwing when any of them has a syntax error, and keeps a whitespace edit only when every configuration that shows that whitespace makes it, then checks that each configuration still parses to the same tree, and otherwise returns the file unchanged. Conditional directive lines, including their indentation and line endings, never change. When kept text retains CRLF in a uniformly CRLF file, the formatted file keeps that convention.

The search for configurations has a fixed limit on the total work of each call, the same in every environment. `lint` and `format` of C# throw when they reach the limit, when the solver cannot decide which configurations are feasible, or when no configuration is feasible even though `#error` does not rule configurations out, as when every configuration evaluates an invalid condition such as `#if 1 / 0`.

For C and C++, `format` tries the search when brackets do not balance in one of the initial combinations of arms. If the search fails, it can still format the balanced combinations and leave the remaining arms as written. When none balance or the code looks incomplete, the syntax check can still throw. In all three languages, `format` throws when conditional directives do not pair up, such as on a missing `#endif`.

### Metrics

For project totals, `summarizeFiles(entries)` consumes an iterable of `[path, source]` pairs once. Each occurrence counts, including repeated paths. Unknown file types and languages without complexity metrics contribute nothing. The CLI's `measure` prints the same totals. `directivesIgnored` has the paths of files with ignored directives in input order.

For a project report, `measureFiles(files, cloneOptions)` takes a map of paths to sources and optional [clone settings](#copied-code). It returns `metrics`, the result of `measureDetailed` for each recognized path, and `clones`, the groups returned by `findClones`. Conditional directives affect complexity as usual. Clone detection uses the code as written.

```ts
import { measureFiles, summarizeFiles } from 'ultra-uni';

const files = {
  'one.ts': 'export const f = (x: number) => x + 1;',
  'two.ts': 'export const g = (x: number) => x + 1;',
};
const totals = summarizeFiles(Object.entries(files));
const { metrics, clones } = measureFiles(files, { minTokens: 10 });
```

Use `measure(language, source)` for line counts and per-function results. For a project total, `measureSummary(language, source)` skips those details and returns `functionCount`, `cyclomaticComplexity`, `cognitiveComplexity`, `ncss` and `maxNestingDepth`. It sets `directivesIgnored` under the same conditions as `measure`. Languages without complexity metrics contribute zero to every field.

Use `measureDetailed(language, source)` for per-function limits and line attribution. It adds the UTF-8 length in `bytes` and the one-based `codeLineNumbers` in source order. Each function includes its grammar `nodeType`, its `name` when available and its `parameterCount`. A function written as a value takes the name of the variable, field or key that binds it, also through parentheses, casts and React's `memo`, `forwardRef` and `useCallback`. Any other argument, and a function that is one of several possible values as in `a || (() => {})`, has only the name that it declares itself, if any. A function that declares a name keeps it when it is assigned to `module.exports`, so `module.exports = function load() {}` is `load`. A named function also has a `containerName` if it is a member of a type, module or object. It is `Rules` for Go's `func (r *Rules) decide()`, `api.admin` for `const api = { admin: { load() {} } }`, and `admin` for `return { admin: { load() {} } }`. A function assigned to a member, as in `exports.run = () => {}`, has no `containerName`, and the methods of an object assigned to one have the target as written if it is a plain path such as `module.exports`, and otherwise none. A package or namespace that a file declares for all that follows, as in Go or with PHP's `namespace App;`, is not reported. A destructured argument counts once, grouped Go parameters count once per name, and an explicit Ruby block parameter counts once. Syntactic receivers such as TypeScript's `this` count zero. When conditional signatures share a body, the result uses the earliest name and largest parameter count among the analyzed views.

Computed method names such as `[Symbol.iterator]` retain their written brackets. A computed key over 256 UTF-8 bytes is omitted because it can contain nested function bodies.

Each detailed function also has `cognitiveContributions` in source order. Their `points` sum to that function's cognitive complexity. Each `start` locates a construct (`syntax`), an operator in a logical sequence (`logical`), a directive including its condition (`directive`), or a nested function with its cost at the enclosing depth (`nested-function`). Inspect the nested function's own entry for its breakdown. When different preprocessor views prevent a consistent breakdown, one `function` entry gives the total.

To locate the parts worth extracting, read `cognitiveBlocks`. The list gives up to three non-overlapping control structures or nested functions with their ranges and cognitive costs in this function, highest cost first. Ties follow source order. A control structure that accounts for more than half the function's cost gives way to its children when they account for at least three quarters of its cost. Nested functions stay whole. Merging preprocessor configurations leaves the list empty.

#### Extended metrics

Use `measureExtended(language, source)` for detailed metrics with Halstead counts, variable dependencies and function tokens. For conditional compilation it uses the same configurations as complexity, counting each code token once at its original position. This excludes directive lines and unreachable branches. Syntax errors can limit token recovery. When `directivesIgnored` is true, only tokens exposed by the original parse count, so opaque C# branches can be missing. Languages without complexity metrics return zero counts and empty arrays.

```ts
import { functionTokens, measureExtended } from 'ultra-uni';

const report = measureExtended('javascript', 'function add(x, y) { return x + y }');
const { halstead, depDegree } = report.functionExtras[0];
const sequence = functionTokens(report, 0);
```

Halstead counts and dependency degree are syntactic estimates for ranking refactoring candidates. On shared languages they target the level of approximation used by code-gauge. Individual counts can differ. For example, `not in` counts as one Python comparison. Compare results from the same analyzer version when tracking trends.

- `halstead` at file level and in each entry of `functionExtras` counts operators and operands by spelling. Operators include arithmetic, assignments, comparisons, member access and keywords such as `return`. In C#, an unqualified `nameof(...)` counts as an operator even when it resolves to a user-defined callable. Operands include identifiers and literals. Vocabulary is the sum of distinct counts and length is the sum of total counts. Volume is length times log₂(vocabulary), difficulty is half the distinct operator count times the ratio of total to distinct operands, and effort is volume times difficulty. Empty counts give zero.
- `functionExtras` follows `functions` in order. Each entry covers the entire range including nested functions. `depDegree` counts variable reads with a preceding parameter, declaration or assignment of that name in the range. This syntactic approximation tracks function scopes and ignores control flow. A captured read counts for the enclosing function that defines the variable.
  - Haskell uses lexical scope, so a read can precede its binding in a recursive `let` or `where` group or in the result of a list comprehension. Parameters include patterns on both sides of an infix definition. Only explicit bindings count, including record puns but excluding fields introduced by `{..}`.
  - C# accessors inherit indexer parameters and receive an implicit `value` in `set`, `init`, `add` and `remove`.
- In Rust `match` arms and `if let` or `while let` conditions, a bare name starting with an uppercase letter is assumed to denote a constant or unit variant. A local with an unconventional uppercase name can therefore be missed.
- In Go, a bare identifier used as a key is treated as a field name in a composite literal with a named type or a nested literal whose element type cannot be inferred from the syntax. This can miss a read when a named type denotes a map or slice. Other key expressions and keys in explicit map, slice and array literals count as expressions.
- `tokenStart` and `tokenEnd` select a half-open slice of the file's `tokens` array. `functionTokens(report, index)` returns an `Int32Array` for one function, numbering names by first occurrence within it and comparing literals by token kind. Use these sequences for similarity comparisons within one package version.

The native equivalents are `ultra_uni::extended::measure_extended_source` and `ExtendedMetrics::function_tokens`.

For a whole project, `measureExtendedFiles(files, cloneOptions)` returns a `ProjectMetrics<ExtendedMetrics>`. Its `metrics` map has the same entries as calling `measureExtended` on each recognized file. Its `clones` include copies across files. Clone detection compares the code as written and keeps clone data inside WebAssembly. In C, C++ and C#, extended metrics follow the analyzed configurations, so a disabled branch can contain a clone without a corresponding measured function. For projects too large to hold in memory, use [transferable clone data](#copied-code) to process one source at a time.

#### Migrating single-file measurements from code-gauge

For callers of `measureCode`, change the import to `ultra-uni/gauge`. The adapter covers the 13 shared language names, including JSX. For example, a threshold check can keep reading `ncssCount` and zero-based UTF-16 columns.

```ts
import { detectLanguage, measureCode } from 'ultra-uni/gauge';

const language = detectLanguage('index.ts');
if (language) {
  const report = measureCode('export const twice = (x: number) => x * 2;', { language });
  console.log(report.ncssCount, report.functions[0]?.startColumn);
}
```

The adapter uses ultra-uni's language detection and metric definitions. Recalculate baselines before comparing revisions. For example, `duplicateBlockCount` counts extra copies in each [clone group](#copied-code), even when a copy contains gaps. The `duplication` options default to `minTokens: 40`, `maxGapTokens: 30` and `minSimilarityPercent: 70`.

In C, C++ and C#, check `directivesIgnored` before applying complexity thresholds. When true, conditional directives contributed no branches because the analyzer could not evaluate them.

Set `includeSyntaxTree: true` to parse again for the tree. For totals alone, use `summarizeFiles` to skip function details and clone detection. For project scans, use `measureExtendedFiles` directly. The adapter does not provide the code-gauge CLI or its native worker pool.

#### Rust API

Rust callers can depend on the `ultra-uni` crate in this repository and use `measure_source` directly. `Detail::Summary`, `Detail::Full` and `Detail::Detailed` correspond to the three JavaScript measurement functions. The result exposes typed fields and implements `serde::Serialize` with the same JSON keys as the JavaScript API.

```rust
use ultra_uni::{Detail, measure_source};

let metrics = measure_source("python", "def f(x): return x + 1", Detail::Detailed).unwrap();
let complexity = metrics.complexity.unwrap();
assert_eq!(complexity.function_count, 1);
```

#### Copied code

Use `findClones(files, options)` to find copied code within and across files. It takes a map of paths to contents and ignores files of languages without complexity metrics. The groups with the most `redundantLines` come first. These are the matching lines of every copy but the largest, which a shared function could replace.

```ts
import { findClones } from 'ultra-uni';

const [group] = findClones({ 'a.ts': first, 'b.ts': second }, { minTokens: 50, minSimilarity: 70 });
// group.copies[0] => { path: 'a.ts', start, end, tokens: 61, lineNumbers: [1, 2, 3, 5, 6] }
```

For a streaming scan, call `prepareFile(language, source)` independently on each file. It returns `metrics` as in `measureDetailed` and an opaque `cloneData` array. Use `prepareExtendedFile` to get `measureExtended` results with the same clone data. You can release the source, send the array from a worker by transferring its buffer, and replace only the entries for changed paths. Keep all the arrays from the same version of ultra-uni. Each call to `findPreparedClones` compares the entire supplied set.

```ts
import { detectLanguage, findPreparedClones, prepareFile } from 'ultra-uni';

const prepared = new Map<string, Uint32Array>();
for (const [path, source] of entries) {
  const language = detectLanguage(path);
  if (language) prepared.set(path, prepareFile(language, source).cloneData);
}
const groups = findPreparedClones(Object.fromEntries(prepared));
```

A copy is a run of sibling statements or of sibling JSX elements, because that is what can move into a function or a component. Two of them are copies when their tokens match in order as follows.

- Statement-terminating semicolons (except on a Rust block's final expression) and redundant trailing list commas do not count.
- A variable matches another one if it stands for that one throughout the copy. Plain string values match across quote styles (`'hello'`, `"hello"`, and, outside directive prologues, untagged single-line JavaScript `` `hello` ``). Other literals match only the same spelling, so `16` does not match `0x10`. At least half of the names and literals must be spelled alike, so tables and lists of similar calls are not copies.
- When a statement contains a multiline string or string fragment, the two statements must share at least one such fragment or string. Comparison ignores leading and trailing ASCII whitespace on each line. This keeps wrappers around different SQL queries from counting as copies just because the queries use the same database API. JSX text can differ, so components with edited labels can still match.
- Edited, added and removed statements lower the similarity, which is the share of matching tokens in the larger copy. `minSimilarity` sets the least percentage. `lineNumbers` lists only lines with matching tokens.
- `minTokens` sets the least number of matching tokens. Statements of one shape count once, so a long list of similar assignments does not reach it by repetition.
- `maxGapTokens` limits the tokens in consecutive skipped statements between matches on either side. Zero disallows skipped statements. Edits within a matched statement still count toward similarity. By default there is no additional gap limit.
- Dependencies do not count, because every module has to state its own. These are the import, include, package and re-export declarations of each language, Rust's `mod a;`, and statements that only load modules with `import()`, `require`, `require_relative`, `autoload`, PHP's `include`, or Zig's `@import` and `@cImport`, however they write its path and wherever they store the module or a member of it. Everything else counts, such as `require('a')(b)` and the body of a Rust macro, which is compared as plain tokens. Reordered statements do not match.

Code with conditional directives is compared as written.

Rust callers can use the `clones` module. `CloneSource::read` handles one file and can run in parallel, and `find_clones` compares the results. For detailed metrics and clone detection together, `ultra_uni::measure_source_with_clones(language, source)` returns the pair `(Metrics, CloneSource)` from the same parse.

#### Definitions

- `lines`: a line is `blank` if it holds only whitespace, `comment` if all its tokens belong to comments, and `code` otherwise.
- `functions`: one entry per function in source order: its half-open range and the metrics below. Functions, methods, constructors, property accessors, and lambdas count when they have a body, as do every Ruby block, every Haskell binding at the top level or in a class or instance (one written directly as a lambda, without parentheses or a type annotation, is only that lambda, with its range), every Dunlin view, action, invariant and terminal condition, and every Zig test. `cognitiveComplexity` and `ncss` include the functions nested inside, with their code one nesting level deeper, while `cyclomaticComplexity` and `maxNestingDepth` describe the function's own control flow.
- `functionCount`: the length of `functions`.
- `cyclomaticComplexity`: the sum of the McCabe complexities of the functions and of the code that runs outside them. A function, an initializer block, or top-level code starts at 1, and each conditional, loop, exception handler, guard (`case … when`), case, and short-circuit operator adds 1. Top-level code counts in JavaScript, TypeScript, Python, and Ruby, and elsewhere only when a file has statements outside every declaration (C#, Kotlin, and PHP).
- `cognitiveComplexity`: [SonarSource cognitive complexity](https://www.sonarsource.com/resources/cognitive-complexity/): 1 plus the nesting level per conditional, loop, handler, and switch; 1 per `else` (except in Python's `a if b else c` and a switch), chained branch (`elif`), guard, `goto`, or jump to a label; and 1 per sequence of the same logical operator, AND (`&&`, `and`) or OR (`||`, `or`), however it is spelled. The `if` of an `else if` scores and nests only as its `else`. It has no point for recursion, which needs to know what a call refers to.
- `ncss`: non-commenting source statements: 1 per import, declaration, statement, case label, and `else`, `catch`, or `finally` clause, and per `#include` and `#define`. Braces, `try` itself, annotations, and the parts of a `for` header count nothing of their own. A block with another keyword, such as Rust's `unsafe { … }`, `async { … }`, and `const { … }` or C#'s `checked { … }`, counts where it stands as a statement. A label counts where the language makes it a statement (C, C++, C#, Dart, Go, Java, JavaScript, PHP, and TypeScript), but not where it is a part of the loop or block it names (Kotlin, Rust, and Zig). Each `requires` and `ensures` clause of Dunlin counts as a statement. A statement in another header counts, such as the `v := f()` of Go's `if v := f(); v > 0` and the communication of a `select` case. The members of a type count where the type is defined: in its named declaration, which in TypeScript includes an object type that is a part of the union or intersection an alias names, and in C, C++, and Zig also in a `struct { … }` written inside another declaration, which defines a type there. The members of an object or struct type that only annotates another declaration in TypeScript or Go do not count. The cases of an `enum` do not count, because together they are one list of names. Nor does a parameter, even one that also declares a property, such as Kotlin's `class A(val x: Int)` or the components of a Java record: it is part of the declaration it belongs to.
- `maxNestingDepth`: the deepest nesting of conditionals, loops, handlers, and switches.

The definitions follow the effort of reading the code where the usual ones leave a choice:

- Case labels that share a body are one path, because the reader follows one body. A default adds none, except for its guard: `default`, `else`, or a pattern that is only `_`, and Haskell's `otherwise` and `True` guards. A name that takes whatever is left (`other => …`) is a path, because the syntax often cannot tell it from a constant.
- `??`, `?:`, `orelse`, `??=`, `&&=`, and `||=` add a path but no cognitive point: they branch, yet read as a value with a fallback, which is why SonarSource leaves out such shorthand.
- Rust's `let … else` is a branch whose `else` scores, like the early return it replaces.
- A C# exception filter (`catch … when`) scores like the guard of a case, because it is the same condition.
- Comprehensions, generator expressions, and LINQ queries add nothing, because they state a result rather than a control flow.
- Alternatives inside a pattern (`1 or 2`, `1 | 2`) add nothing, because they describe one value.
- The further equations of a Haskell function score like the cases of one switch, which they are.
- Grouping parentheses do not end a sequence of the same logical operator, because they do not change how it reads. A different operator does, in the order in which the operators are written, so `a || b && c || d` and `a && (b || c) && d` have three sequences each: the specification adds a point “for each new sequence of like operators” because mixed operators are harder to read, and SonarSource's Java analyzer counts them in written order too.
- An accessor without a body (`get;`) is no statement, because it only completes its property.
- Tokens inside a Rust macro call add nothing, because only the macro defines what they mean.

`measure` reads no functions or control flow in CSS, SCSS, LESS, GraphQL, HTML, JSON, JSP, Markdown, Vue, YAML, and text, so their complexity metrics are omitted (`undefined`).

### Linting and formatting

PHP analysis uses the grammar for `short_open_tag=Off`. Use `<?php` or `<?=` to mark PHP code. The grammar treats a bare `<?` in a template as text, so PHP syntax checks, code formatting, and complexity metrics skip statements written inside a short tag.

Each diagnostic has a stable rule ID and a half-open range. Lines and columns start at 1. Columns count UTF-16 code units, so subtracting 1 gives a JavaScript string index within the line.

| Rule                       | What it reports                                                                                                   |
| -------------------------- | ----------------------------------------------------------------------------------------------------------------- |
| `syntax-error`             | Unexpected or missing syntax detected by a grammar or the [HTML end-tag check](#html-and-vue)                     |
| `trailing-whitespace`      | Spaces or tabs at the end of a line outside protected values                                                      |
| `unreachable-code`         | The first unreachable statement after a direct return, throw, raise, break, or continue in a Java or Python block |
| `empty-conditional`        | A semicolon serving as the entire body of an `if`                                                                 |
| `duplicate-case`           | A repeated literal with the same spelling among the direct cases of a C, C++, or PHP switch                       |
| `duplicate-key`            | A repeated simple quoted key in a Python dictionary                                                               |
| `duplicate-attribute`      | Repeated HTML attributes (case-insensitive) or JSX attributes (case-sensitive)                                    |
| `bare-except`              | A Python exception handler with no exception type                                                                 |
| `elided-code`              | A comment that stands for missing code, such as `// ... existing code ...`                                        |
| `no-empty`                 | An empty `catch` block in JavaScript or TypeScript                                                                |
| `swallowed-error`          | The same in other languages; see [swallowed errors](#swallowed-errors)                                            |
| `bidirectional-unicode`    | Control characters that make code read in another order than it runs (CVE-2021-42574)                             |
| `invisible-tag-characters` | Invisible characters from U+E0000 to U+E007F outside flag emoji                                                   |
| `no-focused-tests`         | `it.only`, `test.only`, `describe.only`, `fit` and `fdescribe` in JavaScript and TypeScript                       |
| `constant-assertion`       | `expect(true).toBe(true)` and other assertions that compare a literal with itself                                 |

When brackets do not balance, `syntax-error` uses indentation to find the missing or surplus one, and reports it there instead of where the grammar gives up, if the code parses better with that bracket corrected. HTML, Vue, JSP, Markdown, and YAML keep the location from their parsers.

`syntax-error` defaults to `error`. The other rules in this table default to `warning`. The `rules` option of `lint` and `fix` sets the severity of a rule or turns it off.

```ts
lint('javascript', source, { rules: { 'no-debugger': 'error', 'no-unused-vars': 'off' } });
```

`elided-code`, `no-empty`, `swallowed-error`, `no-focused-tests` and `constant-assertion` do not check code more than 200 levels deep in the syntax tree, which about 100 `else if` branches in a row reach. In JSON, JSON5, JSONC, GraphQL and YAML, `elided-code` has no such limit and checks every comment that the parser recognizes.

#### Code that was left out

`elided-code` checks the comments of every supported language, including the scripts and styles in HTML and Vue, the scriptlets in JSP and the HTML in PHP. Plain text has no comments. A comment matches when its whole text is a phrase for missing code: dots and a name for the code (`... other methods`), or a sentence that says the rest stays the same. Documentation comments, comments that continue the one above, strings and code blocks in Markdown do not match, because they can show shortened examples. A phrase with dots on both sides, as in `// ... existing code ...`, matches even below another comment. Two spaces after the comment marker, as in `//  ... existing code ...`, show that it is an example that belongs to the comment above.

#### Swallowed errors

`no-empty` and `swallowed-error` report a handler without code. They accept one that explains itself: with a comment in it, on its line, or next to it if that comment is about failure; with an error name that starts with `ignore`, `expected`, `tolerated` or `optional`; or with a function name such as `closeQuietly`, `tryParse` or `test_save_with_exception`. One comment can explain several `try` statements in a row. They also accept an empty handler when the value that remains shows that there was an error: when the `try` block returns a value, when it assigns a variable or property that code after the handler in the same function reads, as in `let a; try { a = read(); } catch {} if (!a) { … }`, or that the condition or update of a loop around it reads, as in `while (!done) { try { run(); done = true; } catch {} }`, when it converts a value in place, as in `a.b = JSON.parse(a.b)`, and when it leaves the function or an iteration before code that runs after a failure. They accept this without checking that the later code treats the value as an error. They also accept a `try` block that throws on purpose, and cleanup in a handler that throws the first error again.

A handler for a specific type, such as `except ValueError: pass`, names the failure that the code expects, so no rule reports it. Only the broad types below count.

A handler that starts on a line of more than 300 bytes is not checked, because such lines are mostly generated code. A `catch` or `__except` block is checked only if its opening brace and what follows the whitespace after it are within 1,000 bytes of the keyword.

| Language                                                                       | What counts as a handler without code                                                                                                                                                                                                                                                                                                                        |
| ------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| JavaScript, TypeScript, and the scripts in HTML and Vue                        | `catch {}` (`no-empty`). `promise.catch(() => {})` does not count. The promise that `catch` returns hides the error, but `promise` itself still rejects for its other callers, and the rule does not establish which of the two callers use                                                                                                                  |
| Java, Kotlin, JSP                                                              | `catch` of `Exception`, `Throwable`, `RuntimeException`, `Error`, `IOException`, `SQLException`, `InterruptedException`, `ExecutionException`, `GeneralSecurityException` or `ReflectiveOperationException`, unless the name is `_`                                                                                                                          |
| C#                                                                             | `catch {}` and `catch (Exception)` without `when`                                                                                                                                                                                                                                                                                                            |
| PHP                                                                            | `catch` of `Exception`, `Throwable` or `Error`, unless later code reads the variable                                                                                                                                                                                                                                                                         |
| Dart                                                                           | `catch (e) {}`, `on Object {}`, `on Exception {}` and `on Error {}`, with or without `catch (e)`, unless the name is `_`                                                                                                                                                                                                                                     |
| C, C++                                                                         | `catch (...)`, `catch (const std::exception&)` and `__except` with the filter `1` or `EXCEPTION_EXECUTE_HANDLER`                                                                                                                                                                                                                                             |
| Python                                                                         | `except:`, `except Exception:` and `except BaseException:` with only `pass` or `...`                                                                                                                                                                                                                                                                         |
| Ruby                                                                           | `rescue` without a type, or of `StandardError` or `Exception`, unless later code reads the variable                                                                                                                                                                                                                                                          |
| Go                                                                             | `if err != nil {}` and `defer func() { recover() }()`. Go has no exceptions. `_ = call()` does not count, because it says that the code does not want the error                                                                                                                                                                                              |
| Rust                                                                           | `if let Err(_) = call() {}` and `Err(_) => {}`, also with `()` as the body of the arm or a variable in place of `_`, when no other arm matches an `Err` and not all others panic. `let _ = call();` and `.ok()` do not count, for the same reason                                                                                                            |
| Zig                                                                            | `call() catch {}`, except in a `defer`, after `_ =`, in a block that ends with `@panic`, `@trap`, an exit or `return error.…`, for a sleep, for output, such as `print`, `write…` or a log, for clean-up, such as `close`, `cancel` or `delete…`, and for a call that gets `err` or `status`. `else \|_\| {}` does not count, because the syntax requires it |
| Haskell                                                                        | `\(_ :: SomeException) -> return ()`, also with `pure ()`, as an argument of `catch` or `handle`                                                                                                                                                                                                                                                             |
| Dunlin                                                                         | None: every arm of a `match` has to give a value                                                                                                                                                                                                                                                                                                             |
| CSS, SCSS, LESS, GraphQL, HTML, JSON, JSON5, JSONC, Markdown, plain text, YAML | None: they have no error handling                                                                                                                                                                                                                                                                                                                            |

No rule reports `@ts-ignore`, because the source does not show whether the error it hides is one of the code or of a type declaration.

#### Invisible characters

`bidirectional-unicode` reports the overrides U+202D and U+202E in every language. It accepts the embeddings U+202A and U+202B and the isolates U+2066 to U+2068 where right-to-left text needs them: closed on the same line and within one string, comment or run of text. In GraphQL, HTML, JSON, JSON5, JSONC, Markdown, plain text, Vue and YAML, translations can also leave them open on a line with right-to-left letters, and use an override that changes no order. The marks U+200E, U+200F and U+061C are never reported. Escapes such as `\u202E` are not reported.

### Type checking an in-memory project

`typeCheck` checks TypeScript and TSX across files, including `.mts` and `.cts`. Pass a map from paths relative to the project root to file contents. Include any JavaScript or declaration files the program uses. They supply types without semantic checks of their own. The checker reads only the files you provide and its built-in definitions. It does not run the program or load options from `tsconfig.json`.

```ts
import { typeCheck } from 'ultra-uni';

const errors = typeCheck({
  'score.ts': 'export function score(n: number): number { return n * 2 }',
  'app.ts': "import { score } from './score.js'; score('five')",
});
// errors['app.ts'][0].code === 'TS2345'
```

Every input path has an entry. Each diagnostic has a TypeScript code, an error severity, a message and a half-open range in the same one-based UTF-16 coordinates as `lint`. Rust callers can use `typecheck::check`.

Both `@ts-ignore` and `@ts-expect-error` suppress semantic diagnostics on the targeted line. A leading `// @ts-nocheck` skips semantic checks while preserving exports for other files. For some missing expressions in JavaScript and TypeScript, TS1109 points to the next token or the end of the file. Call `lint` separately for other syntax errors and lint rules.

The checker treats class fields as JavaScript fields that are defined when an instance is created. It can report an uninitialized field that overwrites an inherited field even with `strict: false`. A `declare` field supplies a type without overwriting the inherited value.

The optional second argument accepts these settings.

- `strict` defaults to `true`. It checks unannotated parameters, distinguishes null and undefined in assignments and property access and reports instance fields with no initializer or constructor assignment. It can miss assignments that occur on only some constructor paths.
- `browser` defaults to `true`. It includes selected DOM interfaces, element and event maps, browser globals, style properties and canvas signatures. Names declared only as types do not create runtime globals.
- `moduleResolution` defaults to `'nodenext'`. Relative ECMAScript imports require extensions in `.mts` files and in packages whose nearest supplied `package.json` sets `"type": "module"`. Use `'bundler'` to accept extensionless imports.
- `allowImportingTsExtensions` defaults to `true`. Set it to `false` to report TS5097 for resolved relative value imports and exports that specify TypeScript source extensions. Resolution still supplies types for subsequent checks.
- `isolatedModules` defaults to `false`. Set it to `true` to require type-only syntax when re-exporting types.
- `jsx` defaults to `true`. Set it to `false` to report JSX syntax and imports that resolve to TSX source. Attribute checks use supplied `JSX.IntrinsicElements` declarations and parameter types of function components.
- `reportUnusedExpectError` defaults to `false`. Set it to `true` to report TS2578 for redundant directives, including those above simple scalar declarations. A partial check can miss the error a directive suppresses, so complex target lines do not trigger an unused-directive diagnostic.

To regenerate the global name lists and the browser declarations, use the [pinned TypeScript library sources](https://github.com/microsoft/TypeScript/tree/050880ce59e30b356b686bd3144efe24f875ebc8/src/lib).

```sh
cargo run --release --locked -p ultra-uni --example index_globals -- path/to/TypeScript/src/lib crates/ultra-uni/src/js/typecheck
cargo run --release --locked -p ultra-uni --example index_browser -- path/to/TypeScript/src/lib crates/ultra-uni/src/js/typecheck
```

This is a partial TypeScript checker. It checks assignments, return values, calls, properties, imports and references. It understands common generic and structural types and narrows unions in guarded code. It can miss errors or report valid code in programs that rely on advanced type transformations, inherited members, complex control flow, package exports or platform declarations beyond its built-in set. It bounds inference on recursive or very large types. A clean result does not guarantee that the TypeScript compiler will accept the program.

### Type-aware lint

Use `checkProject` to get type errors and lint warnings from one project analysis. It accepts the files and options of `typeCheck`. The `types` map has the same results as `typeCheck` by default. Set `typeCheck: false` to skip type diagnostics and return empty arrays there. The CLI chooses this setting from `--type-check`. The `lint` map contains only the project rules below. Each map has an entry for every input path.

```ts
import { checkProject } from 'ultra-uni';

const { types, lint } = checkProject(
  {
    'clock.ts': 'export class Clock { now() { return Date.now() } }',
    'app.ts': "import { Clock } from './clock.js'; const read = new Clock().now",
  },
  { rules: { 'typescript/unbound-method': 'error' } }
);
```

- `typescript/unbound-method` warns when a method reference can lose its receiver, including through destructuring. Bind the method, call it through its receiver or declare `this: void` when it needs no receiver. Arrow fields carry their own binding.
- `typescript/no-redundant-type-constituents` checks unions and intersections for `any`, `never`, `unknown` and literals already covered by a primitive. It follows simple type aliases and skips unresolved references, since a missing dependency is insufficient evidence to remove a type.
- `typescript/no-floating-promises` warns about discarded promises and arrays of promises, including results of mapping an async function over an array. Await the promise, handle its rejection, or use `void` to signal intentional discard.
- `typescript/await-thenable` warns about awaiting known non-thenable values such as numbers or arrays. Use `Promise.all` to wait for the promises in an array. Incomplete types can leave the thenability of a value unknown.

All four rules default to `warning`. Use `rules` to set each to `error`, `warning` or `off`. The lint rules respect ESLint and oxlint disable comments. They check TypeScript and TSX files, including supplied TypeScript declarations. JavaScript files supply types only. A syntax error skips the project lint rules for that file. Run `lint` separately for single-file checks and syntax errors.

The checker may miss warnings involving complex generic types and incomplete declarations. It cannot determine whether a callback API will restore a method's receiver.

### JavaScript and TypeScript rules

JavaScript, TypeScript, and TSX also have the following rules enabled as warnings by default. They keep the names and the usual meaning they have in ESLint and its plugins.

By default, `lint` and `fix` use `sourceType: 'auto'`. A script can share its top-level names with other scripts on the page, so `no-unused-vars` and `no-unassigned-vars` skip those names. When the caller knows the file is a module, pass `{ sourceType: 'module' }` to check those bindings even without an `import` or `export`. Removing an unused variable still requires `unsafe: true`. Other languages ignore this option.

- ESLint: `constructor-super`, `for-direction`, `getter-return`, `no-async-promise-executor`, `no-caller`, `no-class-assign`, `no-compare-neg-zero`, `no-cond-assign`, `no-const-assign`, `no-constant-binary-expression`, `no-constant-condition`, `no-control-regex`, `no-debugger`, `no-delete-var`, `no-dupe-class-members`, `no-dupe-else-if`, `no-dupe-keys`, `no-duplicate-case`, `no-empty-character-class`, `no-empty-pattern`, `no-empty-static-block`, `no-eval`, `no-extra-boolean-cast`, `no-func-assign`, `no-global-assign`, `no-import-assign`, `no-invalid-regexp`, `no-irregular-whitespace`, `no-loss-of-precision`, `no-misleading-character-class`, `no-new-native-nonconstructor`, `no-nonoctal-decimal-escape`, `no-obj-calls`, `no-self-assign`, `no-self-compare`, `no-setter-return`, `no-shadow-restricted-names`, `no-sparse-arrays`, `no-this-before-super`, `no-unassigned-vars`, `no-unreachable`, `no-unsafe-finally`, `no-unsafe-negation`, `no-unsafe-optional-chaining`, `no-unused-expressions`, `no-unused-labels`, `no-unused-private-class-members`, `no-unused-vars`, `no-useless-backreference`, `no-useless-catch`, `no-useless-escape`, `no-useless-rename`, `no-with`, `use-isnan`, `valid-typeof`
- `oxc`: `oxc/bad-array-method-on-arguments`, `oxc/bad-char-at-comparison`, `oxc/bad-comparison-sequence`, `oxc/bad-match-all-arg`, `oxc/bad-min-max-func`, `oxc/bad-object-literal-comparison`, `oxc/bad-replace-all-arg`, `oxc/const-comparisons`, `oxc/double-comparisons`, `oxc/missing-throw`, `oxc/number-arg-out-of-range`, `oxc/only-used-in-recursion`, `oxc/uninvoked-array-callback`
- `typescript`: `typescript/no-extra-non-null-assertion`, `typescript/no-misused-new`, `typescript/no-non-null-asserted-optional-chain`, `typescript/no-this-alias`, `typescript/no-unnecessary-parameter-property-assignment`, `typescript/no-wrapper-object-types`, `typescript/prefer-as-const`, `typescript/prefer-namespace-keyword`
- `unicorn`: `unicorn/no-await-in-promise-methods`, `unicorn/no-empty-file`, `unicorn/no-invalid-fetch-options`, `unicorn/no-invalid-remove-event-listener`, `unicorn/no-single-promise-in-promise-methods`, `unicorn/no-unnecessary-await`, `unicorn/no-useless-fallback-in-spread`, `unicorn/no-useless-length-check`, `unicorn/no-useless-spread`, `unicorn/prefer-set-size`, `unicorn/prefer-string-starts-ends-with`

These single-file rules do not use type information. They skip files with syntax errors because they could misread nearby code. The `syntax-error` rule and the rules for all languages above still report. See [Type-aware lint](#type-aware-lint) for project rules.

A finding should mean that the code needs a change, so some rules differ from their originals:

| Rule                                                                            | Difference                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          | Reason                                                                                                                                                                                       |
| ------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `no-unused-vars`                                                                | Accepts names that start with `_`, properties left out of a rest (`const { a, ...rest } = b`), Express error handlers with four parameters, parameters of `override` methods and of public instance methods in a class that `implements` an interface, JSX factories (`React`, `h`, and names in `@jsx` comments), ambient declarations, unexported types of a file that has only types and declarations, and top-level names of scripts in `auto` mode (no top-level `import` or `export`, no `#!` line, and no use of a global `require`, `module`, or `exports`) | The name is needed although nothing in the source reads it                                                                                                                                   |
| `no-empty-pattern`                                                              | Accepts `{}` and `[]` as a parameter                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                | They skip a parameter that the function does not need                                                                                                                                        |
| `no-unused-private-class-members`                                               | Checks ECMAScript private members, TypeScript private parameter properties and ordinary private fields written via `this` in functions outside construction. A type query is not a runtime read. Skips declaration-only classes, decorated ordinary TypeScript private fields and TypeScript members of `@Component`, `@Directive` and local bases.                                                                                                                                                                                                                 | Readers outside the file can use ordinary TypeScript methods and initialization-only fields.                                                                                                 |
| `getter-return`                                                                 | Accepts a bare `return` beside one with a value, a getter that ends in a call or an assignment to a variable, and in TypeScript one that ends in a `switch` without a default                                                                                                                                                                                                                                                                                                                                                                                       | A bare `return` says that there is no value, the call may always throw, the assignment records that something read the property, and the `switch` may cover every case                       |
| `no-setter-return`                                                              | Accepts `return` with a value that acts, such as an assignment or a call                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            | The setter does its work there                                                                                                                                                               |
| `no-unused-expressions`                                                         | Accepts `a && f()`, `a ? f() : g()`, `!function () {}()`, member reads such as `this.name` and `expect(x).to.be.true`, names that the file does not declare, reads of a Svelte rune (`$state`), JSX elements, and type checks such as `kind satisfies never`; reports a name that the file declares (`count;`), a method that it defines (`app.start;`), and unfinished assertions such as `expect(x).not`                                                                                                                                                          | The accepted forms act: a member read can run a getter or subscribe to a value, and under a JSDoc comment it declares the property. A local name does nothing, and often its `()` is missing |
| `no-useless-escape`                                                             | Checks only strings and templates, and accepts escaped quotes and `\/`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              | These escapes are harmless and often clearer, and a regular expression can be meant for another engine                                                                                       |
| `no-control-regex`                                                              | Reports only control characters written as themselves                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               | `\x00-\x1f` is how code that sanitizes input names them                                                                                                                                      |
| `no-dupe-keys`, `no-dupe-class-members`, `no-duplicate-case`, `no-dupe-else-if` | Point at the later duplicate                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        | That is the one to rename or remove                                                                                                                                                          |
| `no-dupe-else-if`                                                               | Accepts repeated conditions with calls                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              | A call can return another value the second time                                                                                                                                              |
| `no-cond-assign`                                                                | Accepts `while (item = items.next())`, `while (node = node.parent)`, and `if (a.on = !a.on)`                                                                                                                                                                                                                                                                                                                                                                                                                                                                        | They compute the next value, which nobody writes for a comparison                                                                                                                            |
| `no-func-assign`                                                                | Accepts a function that replaces itself                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             | It does its set-up only once                                                                                                                                                                 |
| `no-self-assign`                                                                | Accepts `x = x as T`, `x = /** @type {T} */ (x)`, and `a[0] = a[0]`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 | The first two narrow the type of the variable; a reactive array can observe the last one, and tests check whether it does                                                                    |
| `no-unassigned-vars`                                                            | Accepts `let x!: T`, `var undefined`, top-level names of scripts in `auto` mode (as for `no-unused-vars`), and the variable of a JSX `ref={x}`                                                                                                                                                                                                                                                                                                                                                                                                                      | Something else assigns it, such as the Solid compiler                                                                                                                                        |
| `no-constant-binary-expression`                                                 | Accepts `(x = new X()) && f(x)` and `0 && (module.exports = { a })`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 | `&&` only puts the assignment first; Node.js reads the export names from the second form                                                                                                     |
| `no-unreachable`                                                                | Reports adjacent statements once and accepts a `break` after a `return`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             | One mistake needs one finding                                                                                                                                                                |
| `no-constant-condition`                                                         | Accepts loops that a boolean or number literal keeps running, such as `while (true)`, or runs once, such as `do … while (false)`, assertions such as `false as boolean`, and placeholders such as `"_DEV_"`                                                                                                                                                                                                                                                                                                                                                         | They are deliberate; the assertion says that the value may differ; a build replaces the placeholders                                                                                         |
| `no-self-compare`                                                               | Reports only `<` and `>`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            | `x !== x` and `x >= x` are traditional tests for NaN                                                                                                                                         |
| `no-loss-of-precision`                                                          | Reports only integers and overflow                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  | Extra decimals round harmlessly                                                                                                                                                              |
| `no-shadow-restricted-names`                                                    | Accepts `globalThis`, and an `undefined` parameter or a `var undefined` without a value                                                                                                                                                                                                                                                                                                                                                                                                                                                                             | Polyfills define `globalThis`, and the others hold `undefined` anyway                                                                                                                        |
| `no-unsafe-optional-chaining`                                                   | Leaves `(a?.b)!.c` to `typescript/no-non-null-asserted-optional-chain`, and accepts `(a \|\| [])?.b` and `a?.b` after `if (!a) return` if nothing reassigns `a`                                                                                                                                                                                                                                                                                                                                                                                                     | One mistake needs one finding, and `a` always has a value there                                                                                                                              |
| `oxc/bad-comparison-sequence`                                                   | Accepts an equality whose right side is `!c`, `true`, `false`, or another equality or ordering such as `c < d`, and in TypeScript `a < b > c`                                                                                                                                                                                                                                                                                                                                                                                                                       | It compares two boolean results on purpose; `f<T>` before a line break looks the same to the parser                                                                                          |
| `oxc/const-comparisons`                                                         | Also reports `x === 1 && x === 2` and `x !== 1 \|\| x !== 2`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        | The result is as constant as that of a range                                                                                                                                                 |
| `oxc/double-comparisons`                                                        | Accepts `a < b \|\| a > b`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          | It differs from `a !== b` for dates and NaN                                                                                                                                                  |
| `oxc/only-used-in-recursion`                                                    | Skips methods                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       | Another class may fix their parameters                                                                                                                                                       |
| `typescript/no-misused-new`                                                     | Reports only `constructor` in an interface                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          | `new (): T` in the interface `T` describes a constructor variable of the same name                                                                                                           |
| `typescript/no-this-alias`                                                      | Reports an alias only when `this` is available at each use and has the same type, also in JavaScript                                                                                                                                                                                                                                                                                                                                                                                                                                                                | Elsewhere the alias is necessary or walks a chain of objects                                                                                                                                 |
| `typescript/prefer-as-const`                                                    | Accepts annotations such as `const a: 'x' = 'x'`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    | Isolated declarations need them                                                                                                                                                              |
| `unicorn/no-empty-file`                                                         | Accepts a file with a comment                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       | The comment says why the file exists                                                                                                                                                         |
| `unicorn/no-invalid-fetch-options`                                              | Without a `method`, reports only when the first argument is certainly a URL                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         | A `Request` brings its own method                                                                                                                                                            |
| `unicorn/no-useless-spread`                                                     | Accepts `for (const x of [...xs])`, `[...x.map(f)]` unless `x` is known to be an array, and `...['-f', file]` beside other items                                                                                                                                                                                                                                                                                                                                                                                                                                    | The copy protects the loop from changes to `xs`, `map` of an iterator returns no array, and the inner array groups items                                                                     |
| `unicorn/no-unnecessary-await`                                                  | Accepts `await null`, `await undefined`, and `await 0;` as a statement, which wait for one microtask on purpose                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `unicorn/no-useless-length-check`                                               | Reports only checks beside the call that repeats them                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               | A check around a whole loop can make its intent clearer                                                                                                                                      |

These default rules of oxlint are missing on purpose:

- `no-ex-assign`: code that assigns to a caught error wraps or replaces it on purpose.
- `no-iterator`: no current code uses `__iterator__`.
- `oxc/erasing-op`: `x * 0` keeps the sign of `x` and gives `NaN` for infinite values, and `stride * 0` spells out an offset.
- `require-yield`: a library that takes a generator, such as Effect, also takes one that needs no `yield`.
- `typescript/no-duplicate-enum-values`: equal values are usually aliases, such as a new name beside a deprecated one.
- `typescript/no-useless-empty-export`: a redundant `export {}` does no harm, and in a declaration file it keeps the other declarations private.
- `typescript/no-unsafe-declaration-merging`: merging an interface into a class is how TypeScript code declares the members of mixins.
- `typescript/triple-slash-reference`: some type packages can be loaded only this way.
- `unicorn/no-new-array`: `new Array(size)` is the usual way to allocate an array; `oxc/uninvoked-array-callback` reports the mistake that it causes.
- `unicorn/no-thenable`: objects with a `then` method are thenables on purpose, such as a promise that never settles.

#### Opt-in rules

Enable any of these rules with `warning` or `error` in `rules`. They use syntax alone. For example, a method called `sort` can belong to a user-defined class, so review suggestions that assume a built-in method.

- The ESLint rule `eqeqeq` checks for strict comparisons. A severity alone requires strict equality. Use `["error", "smart"]` to permit loose comparisons with `null`, with a `typeof` expression, or between literals of the same kind. Use `["warning", "always", {"null": "ignore"}]` to exempt only `null` checks. The `null` option also accepts `"always"` for strict checks and `"never"` for loose checks. With an options array, changing a comparison operator requires unsafe fixes. Switching a strict check to a loose check can include `undefined` in the match.
- The React rules are `react/jsx-key`, `react/jsx-no-comment-textnodes`, `react/jsx-no-undef`, `react/no-children-prop`, `react/no-danger-with-children` and `react/no-string-refs`. Key checks cover array elements and items returned from inline mapping callbacks.
- The accessibility rules are `jsx-a11y/alt-text`, `jsx-a11y/anchor-has-content`, `jsx-a11y/heading-has-content`, `jsx-a11y/html-has-lang`, `jsx-a11y/iframe-has-title`, `jsx-a11y/img-redundant-alt`, `jsx-a11y/media-has-caption`, `jsx-a11y/mouse-events-have-key-events`, `jsx-a11y/no-access-key`, `jsx-a11y/no-autofocus`, `jsx-a11y/no-distracting-elements`, `jsx-a11y/scope` and `jsx-a11y/tabindex-no-positive`. Missing attribute checks account for spreads that may supply the attribute.
- The rules for types are `typescript/no-explicit-any`, which turns off type checks, `typescript/consistent-type-imports`, which keeps modules from loading only for a type, and `typescript/explicit-function-return-type`, which asks for the annotation that lets a type checker report a wrong result in the function instead of at its callers.
- The array rules are `unicorn/no-array-for-each`, whose callback cannot be awaited or left early, `unicorn/no-array-reverse` and `unicorn/no-array-sort`, which change an array that other code can share, `unicorn/no-array-method-this-argument`, which has no effect on arrow functions, and `unicorn/require-array-join-separator`.
- The rules for errors and promises are `promise/param-names`, which finds swapped parameters, `unicorn/prefer-top-level-await`, which finds promise chains and calls of async functions at the top level that the module does not wait for, and `unicorn/throw-new-error`.
- The rules for values that change silently are `unicorn/explicit-length-check`, because `items.length && <List />` renders `0`, `unicorn/no-object-as-default-parameter`, `unicorn/prefer-code-point`, `unicorn/prefer-number-properties`, `unicorn/prefer-string-slice`, `unicorn/prefer-structured-clone` and `unicorn/require-number-to-fixed-digits-argument`.
- The rules for the environment are `unicorn/new-for-builtins`, `unicorn/prefer-global-this` and `unicorn/prefer-node-protocol`.

There are no rules about appearance alone, such as `unicorn/prefer-ternary`, because following them cannot prevent a mistake.

These rules target oxlint's default options, except that `promise/param-names` accepts any names that are not swapped. For example, `typescript/explicit-function-return-type` checks function expressions without a contextual type.

`unicorn/explicit-length-check`, `unicorn/new-for-builtins`, `unicorn/no-array-method-this-argument`, `unicorn/prefer-code-point`, `unicorn/prefer-global-this`, `unicorn/prefer-structured-clone` and `unicorn/prefer-top-level-await` report the operation they find and leave the edit to the caller, because the replacement can change what the program does.

`unicorn/throw-new-error` skips `Data.TaggedError` and calls whose result is itself called, such as `Schema.TaggedError<T>()(...)`. These can be factories for an error class.

#### Suppressions and fixes

An `eslint-disable` comment turns off all or the listed rules for the code after it, and `eslint-enable` turns them on again. `eslint-disable-line` and `eslint-disable-next-line` turn them off for one line. The same comments with `oxlint-` work too. They do not affect `syntax-error`.

`fix` applies the fixes marked `fix: 'safe'`, which keep the behavior of the program. `fix(language, source, { unsafe: true })` also applies the fixes marked `fix: 'unsafe'`, such as removing an unused variable. Review these edits for changes in behavior and runtime requirements. For example, replacing `sort()` with `toSorted()` requires an engine that supports copying array methods. A fix never introduces a syntax error or drops a comment. Source with a syntax error and source in other languages is returned unchanged.

### Formatting

The layout serves AI coding agents, which read code as tokens and edit it by quoting it. Where choices conflict, the first of these criteria decides.

1. **Safe**: the code keeps its meaning and its comments.
2. **Canonical**: the same code gets the same layout, however it was written, so an agent can predict the text it has to quote.
3. **Small, unambiguous edits**: an edit changes only the lines it is about. Text is not padded to line up with other lines, except where `gofmt` or rustfmt does so. A list on several lines normally has one entry per line and, where the language allows it, a comma after the last one.
4. **Familiar**: code looks as the standard tool of its language writes it, because models know that form best. There is no notation of our own.
5. **Few tokens**: code that fits normally stays on one line.

Lines aim for at most 120 columns. Rust has 100 and Python 88, the widths of rustfmt and Black. A long string or comment can be wider. Entries keep their original order unless you request sorting.

`format` trims trailing whitespace and trailing blank lines, normalizes CRLF to LF, and adds a final newline to non-empty code. It preserves whitespace in literals, preformatted HTML and attribute values, Ruby data sections, PHP and JSP template text, and embedded JSP code. In Java text blocks, it can change indentation and remove trailing whitespace that the compiler discards. A protected value that reaches the end of the file keeps its original ending.

Formatting throws on syntax errors. Tree-based formatters reparse layout changes and keep the previous layout when the trees differ after accounting for the language's layout rules. For example, [Rust](#rust) allows optional trailing commas and braces around a single expression in a match arm or closure. The [C and C++](#c-and-c) formatter compares tokens, including comments, because conditional directives can split a statement across branches. Rust macro token trees keep their inline layout.

| Language | Additional formatting                                                                                               |
| -------- | ------------------------------------------------------------------------------------------------------------------- |
| Dart     | Two-space block indentation, statement or declaration breaks, and spacing around supported operators and separators |
| Zig      | Four-space block indentation, statement breaks, and spacing around supported operators and separators               |
| Kotlin   | Inline spacing for operators, parameters, and argument lists                                                        |

For example, `format('javascript', 'function add(a,b){return a+b;}')` returns:

```js
function add(a, b) {
  return a + b;
}
```

#### Optional sorting

- `sortImports: true` or `format --sort-imports` groups standalone JS, JSX, TypeScript and TSX imports by built-in modules, external packages, internal aliases, relative paths and style sheets. It preserves the order of bindings within a declaration. Side-effect-only imports and imports with attached comments separate runs. A blank line separates a header comment from the first import. **Review the result** because even modules with named imports can have side effects when they load.
- `sortPackageJson: true` treats a JSON string passed to `format` or `formatWithDiagnostics` as a package manifest. The CLI flag `format --sort-package-json` and the option in `verifyFiles` apply only to files named `package.json`. They order metadata and alphabetize dependency maps and binaries. Scripts and conditional mappings such as `exports` and `imports` retain their internal order.

#### HTML and Vue

HTML and Vue templates use two spaces per level. Block elements start new lines. A long start tag has one attribute per line, with the closing delimiter indented like the tag. The order and spelling of attributes, including the quoted values, stay intact. Void elements retain their closing style.

- In HTML, closing an ancestor while an ordinary element such as `div` or `span` still needs an end tag reports a syntax error at the ancestor’s closing tag. This extra check applies only to literal markup. Template markers such as `{{`, `{%` or `{#` between the ancestor’s start and end tags make the nesting ambiguous. Check the rendered HTML in that case. The check leaves optional ends, custom tags, literal elements such as `pre`, foreign content and unfinished fragments at end of file to the parser. It does not apply to Vue.
- Spaces around inline elements can change rendered text. Adjacent inline tags therefore sometimes share a long line. Plain prose can wrap at spaces. Interpolations, comments and preformatted contents such as `pre` and `textarea` stay as written. Slot content can supply text to another component, so the formatter preserves the spacing between its children. An inline `white-space` rule protects the contents of its element unless the value is known to collapse whitespace. A local stylesheet with such a rule protects spacing across the markup because a selector can apply to multiple elements.
- Each top-level Vue block stands apart, in its original order. JavaScript, TypeScript and supported style sheets use their own formatter. Component scripts and styles start at the left margin, as in a standalone file. Embedded code in HTML is indented one level inside the tag.
- Unsupported script types and custom Vue blocks keep their bodies. A Content Security Policy in a meta tag can depend on the exact bytes of inline code, so pages with one keep all inline script and style bodies unchanged. The Vue parser treats less-than signs in a recognized interpolation as part of its expression. Other template dialects such as Angular and Jinja can produce syntax errors. When a template directive appears to span several HTML nodes, the file keeps its original layout because a tag there could be part of a string. A comment containing only `prettier-ignore`, `oxfmt-ignore` or `ultra-uni-ignore` preserves the next element.
- Files with more than 96 levels of markup, and WebAssembly inputs with more than 300,000 syntax nodes, keep their original layout to limit stack and memory use.

#### JavaScript, JSX, TypeScript, and TSX

Indentation is two spaces. The formatter chooses line breaks independently of the source in most code. It keeps one blank line between statements and class members, and usually between entries in a multiline list. Comments, code protected by directives and line breaks beside JSX text can also affect the result. A long property access such as `(await import("./module")).value` can break before the dot. Before any import sorting, the formatter reparses changes to the layout to check that the program and its comments are unchanged. If that check fails, the file gets the whitespace cleanup above and, where the syntax tree stays the same, new indentation and spaces around operators.

These are the main choices and their reasons, not every rule. Code can get a different layout where the usual one would change the program.

- An object, an object type or an array stays on one line if it fits. Otherwise it has one member per line, whether or not the source starts its first member on a new line. One exception is an object pattern to the left of the `=` of a variable declaration: if the value of a member is itself an object pattern that is not empty, as in `const { a: { b } } = c`, the outer pattern has one member per line even if it fits. Agents know this form from Prettier. Patterns in the headers of `for…of` and `for…in` follow the usual rule.
- A chain of ternaries, or of conditional types, that does not fit on one line has one line per case: `n < 10 ? "small"`, then `: n < 100 ? "medium"`, then `: "large"`.
- Statements end with semicolons, and most lists on several lines end with a comma, so that adding a line does not change the one before it. Type arguments and the arguments of `import()` have none, because a comma there is an error or unsupported in some engines.
- Parentheses show the order of operators that are often confused, such as `(a && b) || c` and `(a + b) % c`. Other redundant ones are removed. Those of JSDoc casts stay.
- Parentheses that mark code as intended stay as written, and are never added: those around an assignment or a comma expression in other code, such as `if ((a = b))` and `return (a, b)`, and those in `(a < b) < c`, `(!a) in b`, and `(a!) == b`. They tell agents and linters that the code is not a mistake, so adding them to `if (a = 5)` would hide the mistake, and removing them would report intended code.
- Strings have double quotes unless single quotes take fewer escapes, and property names of objects and types that are plain ASCII names have no quotes. Each name is decided by itself, so that adding one does not change the others. Names of class members keep their quotes, and so does `"new"`, which without them can be read as a construct signature.
- Numeric literals use lowercase letters and omit a positive exponent sign and a trailing decimal point. A fraction starts with a digit, as in `0.5`. Zeros at the end of a fraction and exponents stay, so `1.0` does not become `1`.
- Arrays of numbers fit as many entries on each line as possible, because a line for each costs more tokens than the number.
- Parameters of arrow functions always have parentheses, so that adding a type or a second parameter does not add them.
- A decorator is above what it decorates, except in a parameter list, so that an argument or a second decorator does not change the line of the member. Authors differ by framework: Angular code often has short ones beside fields, TypeORM and NestJS code has them above.
- A long chain of members and calls has one line per step, such as `.map(...)`. If it has more than two calls and one takes a function or an operation, it has them even if it fits on one line, so that an edit of one step leaves the others alone. A chain with few steps can break inside its arguments instead.
- A template keeps its text. An expression in it stays on one line unless it is too wide or contains something that needs its own lines, such as a block of statements, a line comment or nested JSX elements. Code of other languages in templates stays as written.
- JSX text fills the lines and breaks only between words, because `{" "}` is a child of its own and is neither added nor removed. No line break is added or removed beside a full-width or no-break space at the edge of a word, because some compilers drop such a space there. In a multiline element, the formatter can keep a break between text and a tag to preserve the author's division of the prose. In that layout, `{" "}` ends a line unless a space or another `{" "}` follows it.
- Imports, members, and class names keep their order, and bodies without braces stay without them, because these are not matters of layout.
- For `@ts-ignore` and `@ts-expect-error`, TypeScript skips blank lines and standalone `//` comments between the directive and the code it protects. `eslint-disable-next-line` and `oxlint-disable-next-line` apply to the very next line. `eslint-disable-line` and `oxlint-disable-line` protect the code on their own line. A break there could bring back a warning or suppress a different one. After printing, the formatter compares the code that each directive covers. If it changed, the formatter tries once more, keeping the enclosing statement, member or JSX element as written. In JSX this protects text as well as tags and expressions. When the protected line ends at an opening brace, a multiline body such as a function or interface can still be laid out. A closing brace on a line of its own stays there even for an empty body. A second mismatch sends the file to whitespace cleanup.
- The npm package uses whitespace cleanup instead of width-based layout above 200,000 syntax nodes. This applies to Node.js, Bun, browsers and Cloudflare Workers alike. Node count tracks layout cost more closely than source length. The limit reduces memory use, but parsing and whitespace cleanup alone can exceed a Worker’s 128 MiB budget on very large files.
- A comment with `ultra-uni-ignore`, `prettier-ignore`, or `oxfmt-ignore` keeps the code after it as written.

#### JSON, JSON with comments, and JSON5

The result does not depend on the layout of the input, except for blank lines, of which one stays between entries on different lines, and the lines that comments are on.

- An object that is a member's value or the whole file has one member per line. Such objects grow, and each edit then changes only its own line.
- An object in an array stays on one line if it fits.
- An array stays on one line if it fits, unless it has several non-empty objects or arrays, which each get a line.
- Numbers fill each line, because a line for each costs more tokens than the number.
- `json` and `jsonc` have no trailing commas, because many parsers that accept comments reject them. `json5` has them where the brackets are on different lines, so that adding an entry changes one line.
- `json5` keys that are plain ASCII names have no quotes, and strings use double quotes unless single quotes take fewer escapes.
- A comment with `ultra-uni-ignore`, `prettier-ignore`, or `oxfmt-ignore` keeps the entry after it as written.

`lint` reports syntax that the language does not have as `syntax-error`: comments, trailing commas, and other JSON5 syntax in `json`, and JSON5 syntax other than comments and trailing commas in `jsonc`. `format` still accepts such files, and files without a value, and removes trailing commas.

#### GraphQL

GraphQL operations, fragments and schema definitions use two spaces per level. A blank line separates definitions, and each selected field, schema field and enum member has its own line. Descriptions stay above the definitions they describe. String contents, including the whitespace inside a block string, stay intact.

- A short list of arguments, variables or input values uses commas. In a long list, each entry gets a line instead. GraphQL treats both line breaks and commas as separators.
- Long directives can start a new line beneath their field. A line protected by `# eslint-disable-next-line` or `# eslint-disable-line` can stay wider to avoid changing the code it covers.
- The parser checks document syntax without loading a schema or resolving imports. Its recursion limit can reject extremely deep nesting. Above 300,000 syntax nodes in WebAssembly the formatter keeps the original document to leave memory for the caller.

#### YAML

`format('yaml', source)` uses two spaces per level for mappings and sequences. A sequence under a key indents its dashes. `detectLanguage` recognizes both `.yaml` and `.yml`.

- A short flow collection stays together, as in `[one, two]` or `{ name: app, port: 80 }`. A long one has one entry per line.
- The formatter keeps key order, quote style, anchors, aliases, tags and document boundaries. This keeps the spelling of values such as `"on"` distinct from plain `on` even when applications use different YAML schemas.
- Block scalar indentation can move with the containing mapping or sequence. Spaces and lines that are part of the value stay intact. Text inside a scalar never counts as a YAML comment.
- The result must parse into the same sequence of YAML events with the same values. When a change cannot preserve those events, the formatter keeps the original text. Syntax checks cover the YAML stream without expanding aliases or validating application schemas.
- The parser supports up to 512 nested collections. The formatter keeps the original text when layout would require more than 200 spaces of indentation.

#### C and C++

Indentation is two spaces, which most clang-format styles use. It never adds or removes braces, reorders `#include` lines, or wraps comments. It changes only whitespace, with two exceptions: a `//` comment after code can move behind an opening brace, comma, `&&`, `||`, `|`, `+`, or `==` that starts the next line, because these end lines, and a backslash that continues a line outside directives, or a directive with an empty line, goes away. Line endings become LF, except in a file whose raw strings span lines that end with CRLF, because these are part of the string. Its places for line breaks do not depend on the input, except where the list says so. At most one blank line stays.

- `*` and `&` stick to the name (`int *p, &r`), because they belong to it and not to the type. C and C++ agree, because headers are shared.
- Opening braces end the line that they belong to. Empty bodies are `{}`.
- A body has lines of its own, even without braces. Only a function in a class or a lambda with one simple statement can stay on one line.
- Arguments and parameters that do not fit get a line each, indented by one level, with the closing parenthesis on its own line. Aligning them with the opening parenthesis would move them all when the name changes. A lambda or braced list in the last position stays beside the parenthesis.
- Binary operators end a line. `<<`, `>>`, `?`, `:`, `.`, and `->` start one.
- When a stream chain does not fit on one line, it fills its lines and starts a new one after `std::endl` or `"\n"`.
- Three or more calls on members that do not fit get a line each.
- Constructor initializers and base classes stay on one line if they fit, and otherwise get a line each after the colon.
- `template <…>` has its own line, so that an edit of its parameters leaves the declaration alone.
- Members of a type and enumerators have a line each. `case` labels are indented in their `switch`, and a jump such as `break` or `return`, or `[[fallthrough]];` in any spelling, after the block of a `case` stays beside its brace. Labels for `goto` and access specifiers are one level left of the code. A blank line precedes an access specifier.
- The contents of namespaces and `extern "C"` are not indented, because they often span the file.
- Numbers and other short values fill the lines, and keep their rows if all rows have the same length and fit. A list of up to 32 rows such as `{1, 2}` has a line for each, and a longer one fills the lines. A trailing comma keeps a list on several lines.
- String literals beside each other have a line each.
- The operand lists of inline assembly that does not fit get a line each, with the colon in front.
- A macro in a braced list that stands for entries with their commas, such as `NAME_METHODDEF`, keeps a line of its own.
- A comment at the end of a line follows one space after the code. Lines that continue it start in its column, because further to the left they would describe the code below.
- A blank line separates definitions that take several lines.

Conditional directives do not stop the layout, even if an arm holds half of a statement or an opening brace. Directives start in the first column. If the file indents nested ones after the `#`, they are indented by their depth. A macro body is laid out if it has statements or braces, or if it is in parentheses and the macro has parameters. It stays as written if it cannot be laid out by itself, such as one that opens a namespace for another macro to close. Any other body, such as `(4 * 1024)`, keeps its spaces, because `#` can turn them into text. The arguments of a macro are laid out like code, so the text that `#` makes of an expression can change its spaces. One space precedes the backslash at the end of each line of a body that is laid out. A statement stays indented below a macro call without a semicolon if every such call in the file has it so, because nothing else tells that the macro controls it.

Code on one line stays on one line, however long it is, if a comment there or before it is for a linter or a coverage tool, such as `// NOLINT`, `// NOLINTNEXTLINE`, `// NOSONAR`, or `// LCOV_EXCL_LINE`, because the tool looks for the comment on that line.

These stay as written: a statement after a comment with `ultra-uni-ignore`, `prettier-ignore`, or `oxfmt-ignore`, code between `// clang-format off` and `// clang-format on`, arms that hold prose or unfinished literals, unbalanced code in `#if 0`, Microsoft assembly blocks, Objective-C classes, the arguments of a macro that have a brace without its counterpart, code nested deeper than 150 levels, and a single function or type of several hundred thousand tokens, whose layout would take too much memory for a Worker.

A macro can make valid code look incomplete to the grammar, so `format` throws only on a missing bracket or operand, or where adding a missing semicolon or comma resolves a suspected syntax error. A call alone on a line without a semicolon can be a macro. The formatter checks the macro names in the file and the spelling of the name, but a macro defined elsewhere can still look like an incomplete statement. Files of more than 2 MiB are checked for brackets only, because of the memory limit of a Worker.

#### CSS, SCSS, and LESS

The layout does not depend on the layout of the input, except for blank lines, of which one stays, and the lines that comments are on. Declarations are never reordered or merged.

- Each selector and each declaration has its own line, even in a short rule, and every declaration ends with a semicolon. Adding one then changes one line.
- A list with an item of several words, such as transitions, shadows, and backgrounds, has one item per line, so that an edit of one leaves the others alone. A list of single words, such as a font stack, stays on one line if it fits, and otherwise has one word per line, so that adding one changes one line.
- `grid-template` and `grid-template-areas` have one row of areas per line, as in most style sheets. Where track lists do not fit on one line, each line name starts a line.
- A long value breaks before the operators that bind most loosely.
- A SCSS map that is a value has one entry per line and a trailing comma. Such maps grow. A map that is an argument stays on one line if it fits.
- A map that is the last argument of a call opens and closes on the lines of the parentheses, because lines with only a parenthesis cost tokens.
- An empty block is `{}`.
- Most text whose letter case has no meaning is in lower case, for example `#FFF`, `COLOR: red`, `@MEDIA print`, and `!IMPORTANT`. Names whose case can matter keep it, such as classes, custom properties, keywords, and, because they can be the keys of a map, the properties of LESS.
- Units have their usual spelling, such as `px` and `kHz`, and numbers have a digit before the point and no zeros at the end of the fraction: `.50EM` becomes `0.5em`. The same value then always looks the same. A number without a unit keeps one zero, as in `20.0`, because browsers ignore `z-index: 20.0` but not `z-index: 20`.
- Strings and attribute values have double quotes unless single quotes take fewer escapes. A value such as `[size=1]` gets none, because browsers ignore the rule and quotes would make it apply.
- A detached ruleset of LESS ends with `};`, because LESS before 3.5 needs the semicolon.
- A slash has spaces around it, as in `grid-area: 1 / 2`, except in `font: 12px/1.5 serif`, where it joins two parts of one item.
- The value of a custom property keeps its numbers, colors, and quotes, because scripts can read them. A value with a block, `expression()`, and JavaScript in LESS keep their text too, because they are not CSS.
- A comment at the end of the line of an opening brace can be a directive of a linter for that line, so it stays there if it is the only comment next to the brace. Other comments next to the brace can move into the block.
- A comment with `ultra-uni-ignore`, `prettier-ignore`, or `oxfmt-ignore` keeps the statement after it as written.

`lint` also reports code that parses but that browsers do not read as it looks: `//` comments in CSS, a semicolon that makes browsers ignore the next rule, a declaration outside a rule, a missing value, a selector list that ends with a comma, punctuation that has no meaning in its place, and a no-break or ideographic space (U+00A0 or U+3000) where it looks like an ordinary one, for example in a class name or in an unquoted value. `format` accepts and keeps all of it.

#### Go

The Go formatter targets output that `gofmt` leaves unchanged, including tabs, aligned columns, spacing by operator precedence, and documentation comments. A misplaced `//go:build` directive after the package clause can still produce a `gofmt` diff. To keep build selection intact, the formatter leaves the directive in place. Within the layouts that `gofmt` accepts, these rules make the result less dependent on the input.

- Lines over 120 columns break from the outside in where Go allows it. Tabs count as four columns. A wrapped list usually has one item per line. Operands of `&&` and `||` and calls in a chain also get their own lines. A 100-column limit would change half the files in well-kept projects, compared with a third at 120. Block comments count towards the width. When a trailing `//` comment prints unchanged, it takes no space in this count and a linter instruction such as `//nolint:lll` keeps the line together. Trimming spaces off the end of the comment can undo both effects. A linter instruction on a line of its own, such as `//lint:ignore`, keeps the next line together because it applies to that line.
- Lines that are already broken stay so, because `gofmt` keeps them and nothing marks which of them are deliberate.
- A long condition of an `if`, `for`, or `switch` does not break between its operands, because they would line up with the body. A long string does not break either.
- A last argument that is a function or a composite literal opens and closes on the lines of the parentheses, as Go programmers write it.
- When a list breaks and has more than six items, each at most 12 columns wide, several can share a line.
- A function body with several statements has one per line, because `gofmt` would keep `{ a(); b() }` on one line. After a short header, ultra-uni joins empty braces into `{}` because there is no statement to put on a separate line.
- Blank lines at the start and end of blocks and lists disappear, because they group nothing. One stays after a function header of several lines, where it sets the body apart.
- Blank lines separate multiline functions from neighboring declarations. Consecutive one-line functions can stay together.
- Imports are sorted only between blank lines and only as `gofmt` does. The comments of an import move with it.
- There is no comment that keeps code as written, because `gofmt` has none.
- In WebAssembly, files with more than 380,000 syntax nodes get whitespace cleanup alone to limit memory use. They can still need `gofmt`.

#### Java

Indentation is four spaces, which most Java code uses. It never adds or removes braces or parentheses, reorders imports or modifiers, or wraps comments. Its places for line breaks do not depend on the input, except where the list says so. At most one blank line stays.

- What does not fit is indented by one level on lines of its own, and the closing parenthesis goes back to the level of the line that opened it. Aligning code with a parenthesis would move it all when a name changes.
- Arguments and parameters that do not fit usually get a line each. When the opening line fits, a final block lambda, long expression lambda, anonymous class, or array can start on the same line as the opening parenthesis. A long lambda can break after `->` to keep its parameters with the call. A text block can also share the opening line with up to two short arguments. Other lists containing a text block put each element on its own line.
- In a wrapped binary or conditional expression, the operator starts the next line. An assignment operator stays with its left-hand side.
- A method or constructor call that fits only below the assignment moves there to keep its arguments together. A longer chain can move down for the same reason when its first call fits only there. Otherwise the arguments can wrap in place.
- A lambda can start below the assignment when its parameters do not fit. If even the variable name and assignment operator would overflow, the declaration can break after the type.
- A concatenation of strings that does not fit fills its lines and starts a new one after a literal that ends with a newline and between two literals.
- Conditional operators in the `else` part of each other that do not fit have one line per case.
- A single call keeps its name beside the receiver when the opening parenthesis fits. Its arguments can wrap independently. A chain that wraps puts each call on its own line, so that an edit of one step leaves the others alone. A chain with more than two calls that take arguments also wraps when a lambda expression or method reference appears directly as an argument, even if it fits, for the same reason.
- A body has lines of its own, even without braces, so that an edit of it leaves the header alone. Empty bodies are `{}`.
- A long method header can wrap after its type parameters and before the method name. A continuation starts two levels deeper than the declaration, as does a wrapped `throws` clause. A short prefix such as `void` stays beside the name.
- Annotations of types, methods, and fields have a line each, so that adding one leaves the declaration alone. Parameter annotations stay beside their parameters if they fit. Field annotations that only tell whether the value can be null stay beside the declaration when no other kind of annotation follows them.
- A blank line surrounds each member with a body, but not the first and the last one. After a type header of several lines, such as the components of a record, one follows, because the members have the same indentation as the header.
- Each enum constant has its own line, and a comma follows the last one unless members do, so that adding one changes one line. The rows of a two-dimensional array have a line each, unless one is empty. More than 32 rows of short values and other short values fill the lines, and keep their rows if all rows have the same length and fit.
- Array initializers have no spaces inside their braces, as in `{1, 2}`, because most Java projects write them so.
- The lines of a text block are aligned with its opening quotes if those start a line, and indented one level deeper than that line otherwise, but only by the whitespace that the compiler removes, so the value stays the same. A text block whose value could change stays as written.
- A `//` comment at the end of a line that the layout joins with the next one moves to the end of the joined line. A `/* */` comment there stays near the code before it, but can change places with an operator, a comma, a semicolon, or an opening brace next to it.

A statement or member after a comment with `ultra-uni-ignore`, `prettier-ignore`, or `oxfmt-ignore` stays as written. So does every statement or member touched by a region between `// @formatter:off` and `// @formatter:on`. Without a second marker the region extends to the end of the file. The comments and blank lines around these regions get the usual indentation.

If formatting requires more than 500 nested formatter calls, the entire file gets basic indentation and spacing. A method invocation and its argument list each use a level. A long sequence of additions can still wrap because the formatter walks the sequence in a loop.

#### C#

Like Java, C# uses four spaces per level. It keeps the return type beside the method name even when that line exceeds the target. A long parameter list wraps inside the parentheses. The formatter preserves braces, parentheses, and the order of usings and modifiers.

- Braces have lines of their own, and so do `else`, `catch`, `finally`, and the `while` of a `do` loop, because the conventions of Microsoft ask for it. An empty body is `{ }` behind its header.
- The accessors `{ get; set; }` stay on one line. In a property in which every accessor has one short statement, each accessor has one line. Otherwise all accessors have their braces on lines of their own.
- Attributes of types and members have a line each, so that adding one leaves the declaration alone. Those of parameters stay beside them if the parameter fits.
- A single `where` clause stays on the last line of the header if it fits. Multiple `where` clauses get a line each, with the constraints of each clause together. Long lists of base types get one line per type.
- A constructor's `base` or `this` call starts on its own line, as in most C# code, so that an edit of the parameters leaves it alone. After wrapped parameters it follows the closing parenthesis, which already starts a new line.
- An object initializer that does not fit has a line for each member. Braces on one line have spaces inside, as in `{ 1, 2 }`, which is common in C#.
- A comma follows the last element of an initializer, an enum, or a `switch` expression on several lines, so that adding one changes one line. Files with `#if` and other conditional directives keep their commas, because an arm can end the list.
- A query that does not fit has a line for each clause.
- `using` and `fixed` statements directly inside each other have the same indentation.
- A call chain that fits stays beside `=>`. A longer chain starts below the header.
- The lines of a raw string move with its closing quotes, which keeps its value. All other strings, and the text between the braces of an interpolated string, stay as written.
- `#region` and `#endregion` have the indentation of the code around them. Conditional directive lines stay as written. Other directives start at the first column. A blank line before a directive stays, except after an opening bracket.
- Each active arm of `#if` gets the same layout as code outside. An arm that can never be active stays as written. When the configurations disagree on the layout between two directives, that segment stays as written.

The comments that keep code as written are the same as for Java.

#### Rust

Rust follows the four-space indentation and 100-column target of rustfmt's 2024 style. The formatter measures the room left after a prefix, including a function's return type when it lays out the parameters.

- Long signatures put each parameter on its own line. A trailing comma keeps an added parameter on a line of its own. A variadic `...` stays last without a comma.
- Calls, arrays and method chains normally use at most 60 columns on one line, as in rustfmt. Short array elements can share a line. A long chain generally puts each method on its own line.
- Match guards stay with their patterns. A long arm body can use a block.
- Imports stay in the order written to keep groups, attributes and comments together. Macro arguments keep their inline layout because the macro defines their syntax. Indentation can change around a multiline string, but the string's contents stay the same.
- `#[rustfmt::skip]` keeps the following item or statement as written, apart from indentation and trailing whitespace. `#![rustfmt::skip]` at the top level skips the file.
- A construct with no safe layout can keep its original spacing. To bound work on deeply nested input, each statement has a budget for alternative layouts, and a file whose syntax tree exceeds 500 levels keeps its layout.
- Above 320,000 syntax nodes, the WebAssembly build uses whitespace cleanup to leave memory for the caller in a Worker. Parsing alone can still exceed a Worker's memory limit on very large files.

#### Markdown

Use `markdown` for `.md`, `.markdown`, `.mdown`, `.mdwn`, `.mkd`, `.mkdn`, `.mkdown` and `.ronn`. Markdown accepts any text. Its syntax tree describes blocks and inline elements, without interpreting syntax in examples. Each `link_definition` node represents the first definition of a label, the one that resolves links. Formatting preserves repeated definitions in the source.

- One blank line separates blocks. Single-line headings use leading hashes, so that the level is in the heading's own line. Prose keeps its line breaks for small diffs, including hard breaks made with a backslash or two spaces.
- Bullets use a dash, alternating with a star where adjacent lists would merge. In tight lists, nested markers align with the parent item text. Loose lists keep their indentation so paragraphs stay with their items. Explicit numbers keep the author’s sequence. Underscores distinguish emphasis from bold where the delimiters are interchangeable.
- The cells of GitHub-style tables have one space on each side and no padding, so that an edit of a cell leaves the other rows alone. A very sparse table keeps its layout when the cells missing from its rows would multiply its size.
- Front matter, raw HTML, indented code and link definitions carry meaning for other tools and keep their content.
- To protect the next top-level block, use `<!-- prettier-ignore -->`, `<!-- oxfmt-ignore -->` or `<!-- ultra-uni-ignore -->`. To protect a region, surround it with `<!-- prettier-ignore-start -->` and `<!-- prettier-ignore-end -->`. Each directive must be a top-level HTML comment in a block of its own. Put any explanation in a separate comment before the directive.
- Top-level fences marked with just a JavaScript, TypeScript, JSON or CSS language identifier use the corresponding formatter. A label can also be a property copied from an object. Examples with a top-level label, a syntax error or extra fence options keep their layout.
- Markdown reparses the document and checks that the same blocks, links, text and comments remain, accounting for the formatted examples. If the structure changes or another pass would make further changes, the document stays as written.

After raw HTML such as a `div`, leave a blank line before the directive. Otherwise Markdown can read it as part of the same HTML block.

```markdown
<div>Introduction</div>

<!-- prettier-ignore -->
#    Heading as written
```

#### PHP

PHP uses four spaces per level. A protected statement can be wider than 120 columns.

- A class or named function opens its body on a new line, as PSR-12 asks for. When the parameters take several lines, the opening brace follows the closing parenthesis and return type. Control structures and closures keep the brace on their header line.
- Long argument lists and arrays put one entry on each line. A trailing comma also selects that layout, so adding another entry changes only one line. A sequence of calls can break before each `->` or `?->`. Spaces around operators and array arrows stay single so renaming a key leaves other lines alone.
- Visibility, braces around statements, quotes and trailing commas stay as written. Adding these could change behavior or require a different PHP version. The formatter leaves template output, heredoc bodies and everything from `__halt_compiler` onward intact.
- A line directive such as `@phpstan-ignore-next-line` or `phpcs:ignore` must keep covering the same code. When wrapping would move that code, the formatter retries with the affected statement as written.
- A relative source position such as `__LINE__ - 17` can point to a different statement after wrapping. PHP files using such offsets get whitespace cleanup only. Plain logging with `__LINE__` still follows the location of the log call.
- In WebAssembly, above 240,000 syntax nodes PHP uses the simpler spacing and indentation pass to leave memory for the caller. File size alone tells little about the memory used by nested expressions.

#### Python

The layout is close to the one that Black and Ruff made common, and lines aim for at most 88 columns like theirs, because most Python code is written for that width. A comment at the end of a line does not count, and a long string, a long name, or a statement that stays as written can be longer. The result does not depend on the layout of the input, except for blank lines and the lines that comments are on.

- Brackets decide where lines break: a call breaks inside its last brackets, and an expression with operators gets parentheses, with an operator at the start of each line. Operators that bind more tightly are indented further.
- Elements of a list, tuple, dictionary, set, or `from` import that do not fit on one line have a line each and a trailing comma. Arguments and parameters first try one indented line together. A trailing comma in the input does not keep brackets apart, so two people who write the same code get the same layout. There is no comma after a last `*args` or `**kwargs`, or at the end of a call with `*args`, because Python 2 rejects it.
- Several items of a `with` that do not fit get parentheses. They need Python 3.9, but the alternative is a backslash at the end of each line, which breaks with a space after it. A file with syntax that only Python 2 has gets none of these parentheses.
- Collections of numbers fill each line.
- A list, dictionary, set, or comprehension that is the only argument of a call opens on the line of the call.
- Parentheses that change nothing go away, except around operands that contain operators, because they show how the operands group. Parentheses with a comment stay, so that the comment keeps its place.
- A statement, a header, a dictionary entry, or a named argument on one line stays there, however long it is, if a comment such as `# noqa`, `# type: ignore`, or `# pylint: disable=…` follows it, because the checker looks for the comment on that line. So does a header with its only statement, as in `def f(self): ...  # type: ignore[override]`.
- Strings use double quotes unless single quotes take fewer escapes. Adjacent strings become one if it fits on a line. Strings that need different quotes stay apart, and so do those with triple quotes, a `u`, or an escape that would take in the next digit. Prefixes are lowercase except for `R` and `U`, and in an order that Python 2 also accepts, such as `br`.
- A docstring in triple quotes uses `"""` unless it contains them. Only its shared indentation, the blank lines around its text, and the whitespace at the ends of its lines change. `inspect.cleandoc` ignores all of these except for the ends of lines, which no reader sees. If it has several lines, the closing quotes are on their own line. A docstring is treated like any other string, and keeps its whitespace, if it has a tab inside a line, or if it has several lines and an escape for whitespace such as `\n` or a backslash at the end of a line, because its text would change.
- A definition has two blank lines around it at the top level and one inside a class or a function. Definitions whose body is only `...` can stay together, because overloads and stubs read as one group. Elsewhere, one blank line stays, or two at the top level.
- `# fmt: off`, `# fmt: on`, and `# fmt: skip`, their `yapf` equivalents, and `ultra-uni-ignore` keep statements as written.
- A statement with a comment in an unusual place, such as between the parameters of a `lambda`, stays as written.
- A tab after spaces advances to the next multiple of eight columns. Python 3 can reject mixed indentation that Python 2 accepts.

The formatter also handles some Python 2 syntax, including `print "a"`. The underlying Python grammar targets Python 3, so `syntaxTree` and `lint` can report errors on Python 2 code.

#### Ruby

Lines aim for at most 120 columns, the default of RuboCop. A comment at the end of a line does not count, and a long string or a statement that stays as written can be longer. Layout depends on width, with exceptions for blank lines, block delimiters, final commas in calls, and the lines that comments are on.

- Above 240,000 syntax nodes, the npm package limits formatting to whitespace cleanup. This leaves room for the parser on large files such as generated tables.
- Indentation is two spaces, one statement per line. An empty definition such as `class Failure < StandardError; end` and a short group of statements in parentheses use semicolons to fit on one line.
- Blocks keep their delimiters because changing them can change which call owns the block or which class RDoc associates with a method. `do…end` always takes several lines, and a block in braces fits on one line only if it is short.
- A chain of calls stays on one line if it fits, or if only its last block needs more. Otherwise each call with arguments or a block starts a line with its period. Names before the first such call stay with it.
- A long expectation such as `expect(value).to eq(other)` breaks before `.to` if the matcher fits on the next line. Otherwise the break can come inside the matcher.
- Elements, arguments, and parameters that do not fit have a line each. Collections get a trailing comma where Ruby allows one so adding an entry changes one line. Calls keep the original choice of final comma because adding one can hide the next method from RDoc. A final array, hash, or lambda can open on the line of the call if the opening fits. A comma after that argument keeps the regular argument layout. Numbers and the words of `%w[…]` fill each line.
- Calls keep or omit their parentheses as written, because a DSL such as `validates :name, presence: true` omits them by convention. Method parameters use parentheses unless a directive protects their layout. Adding parentheses around a `:nodoc:` modifier can make RDoc publish the method.
- The arguments of a call without parentheses start on its line, and the rest are indented by one level, so that a new name for the method leaves them alone.
- An `if` or `unless` modifier stays if its statement fits on one line. Otherwise the condition moves to the front of a block. The modifier stays where a move could change which local variables exist or separate a definition from its documentation.
- Redundant parentheses go away around conditions, assigned and returned values, and whole statements. A condition can lose its outer parentheses even with `and`, `or`, or `not`. Around an assigned or returned value with these operators, parentheses stay to show the grouping. Parentheses around an assignment in a condition stay to signal intent.
- An operator ends its line, because a line that starts with one would be a new statement. In a condition, the following lines are indented twice.
- `if`, `case`, and similar values of an assignment start on the next line, so that a new name for the variable leaves `else` and `end` alone.
- A `case` can keep compact rows such as `when 1 then "one"` only if every row fits on one line, each clause has one short statement and each clause except `else` uses an explicit `then`. A comment after `then` or a multiline statement such as a `do…end` call can expand all the rows.
- Strings use double quotes unless single quotes take fewer escapes, and only if the value stays the same: `'\d'` and `'#{x}'` keep their quotes. The same quote rule applies to hash keys. Label and rocket notation stay distinct because `:a => 1` and `a: 1` can be a deliberate choice.
- A `<<~` heredoc body is indented one level from the line that names it unless it contains a tab, an escaped newline or an interpolation spanning several lines. In those cases the body keeps its indentation to preserve the value. `<<-` and `<<` heredocs keep their text.
- A definition with a body has a blank line around it, and so does `private` on its own line, because it changes the meaning of everything after it. Elsewhere, one blank line stays.
- Code on the line of a comment such as `# rubocop:disable`, `# standard:disable`, or `# steep:ignore` stays on that line, however long it is, because the checker looks for the comment there.
- `ultra-uni-ignore` keeps the statement after it as written. A statement with a comment in an unusual place stays as written too.

## Development

Tools are pinned in `mise.toml` (including zig and wasm-bindgen) and the Rust toolchain in `rust-toolchain.toml`, which mise also reads; run `mise install`, then `bun install` and `bun run test`.

The module documentation of `crates/ultra-uni/src/formatter/mod.rs` explains how to write a formatter.
