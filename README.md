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
import { detectLanguage, format, lint, measure, supportedLanguages, syntaxTree } from 'ultra-uni';

measure('python', 'def f(x):\n    return 1 if x else 2\n');
// => { lines: { total: 2, code: 2, comment: 0, blank: 0 }, functionCount: 1,
//      cyclomaticComplexity: 3, cognitiveComplexity: 1, maxNestingDepth: 1 }

lint('javascript', 'const x = 1; \n');
// => [{ rule: 'trailing-whitespace', message: 'Trailing whitespace',
//       start: { line: 1, column: 13 }, end: { line: 1, column: 14 } }]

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

| Rule                  | What it reports                                                                                                                                 |
| --------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------- |
| `syntax-error`        | Unexpected or missing syntax that the grammar of a parsed language detects                                                                      |
| `trailing-whitespace` | Spaces or tabs at the end of a line outside protected values                                                                                    |
| `unreachable-code`    | The first unreachable statement after a direct return, throw, raise, break, or continue in a JavaScript, TypeScript, TSX, Java, or Python block |
| `empty-conditional`   | A semicolon serving as the entire body of an `if`                                                                                               |
| `duplicate-case`      | A repeated literal with the same spelling among the direct cases of a C, C++, JavaScript, TypeScript, TSX, or PHP switch                        |
| `duplicate-key`       | Overwritten named properties in JavaScript, TypeScript, and TSX objects, or repeated simple quoted keys in Python dictionaries                  |
| `duplicate-attribute` | Repeated HTML attributes (case-insensitive) or JSX attributes (case-sensitive)                                                                  |
| `debugger`            | A JavaScript, TypeScript, or TSX debugger statement                                                                                             |
| `sparse-array`        | An empty slot in a JavaScript, TypeScript, or TSX array literal                                                                                 |
| `with-statement`      | A JavaScript, TypeScript, or TSX `with` statement                                                                                               |
| `bare-except`         | A Python exception handler with no exception type                                                                                               |

For JavaScript object properties and methods, `duplicate-key` compares unescaped identifiers, unescaped quoted names, and plain decimal integers from 0 through `Number.MAX_SAFE_INTEGER`. A getter and setter may share a name.

`format` trims trailing whitespace and trailing blank lines, normalizes CRLF to LF, and adds a final newline to non-empty code. It preserves whitespace in literals, JSX text, CSS custom properties, preformatted HTML and attribute values, Ruby data sections, PHP and JSP template text, and embedded JSP code. A protected value that reaches the end of the file keeps its original ending.

Formatting throws on syntax errors. It reparses layout changes and keeps the previous layout when the syntax tree would change. Rust macro token trees keep their inline layout.

| Language                               | Additional formatting                                                                                               |
| -------------------------------------- | ------------------------------------------------------------------------------------------------------------------- |
| CSS, Dart, JavaScript, TypeScript, TSX | Two-space block indentation, statement or declaration breaks, and spacing around supported operators and separators |
| C#, Java, PHP, Rust, Zig               | Four-space block indentation, statement breaks, and spacing around supported operators and separators               |
| Kotlin                                 | Inline spacing for operators, parameters, and argument lists                                                        |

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

#### Python

The layout is close to the one that Black and Ruff made common, and lines aim for at most 88 columns like theirs, because most Python code is written for that width. A comment at the end of a line does not count, and a long string, a long name, or a statement that stays as written can be longer. The result does not depend on the layout of the input, except for blank lines and the lines that comments are on.

- Brackets decide where lines break: a call breaks inside its last brackets, and an expression with operators gets parentheses, with an operator at the start of each line. Operators that bind more tightly are indented further.
- Elements of a list, tuple, dictionary, set, or `from` import that do not fit on one line have a line each and a trailing comma. Arguments and parameters first try one indented line together. A trailing comma in the input does not keep brackets apart, so two people who write the same code get the same layout. There is no comma after a last `*args` or `**kwargs`, or at the end of a call with `*args`, because Python 2 rejects it.
- Several items of a `with` that do not fit get parentheses. They need Python 3.9, but the alternative is a backslash at the end of each line, which breaks with a space after it.
- Collections of numbers fill each line.
- A list, dictionary, set, or comprehension that is the only argument of a call opens on the line of the call.
- Parentheses that change nothing go away, except around operands that contain operators, because they show how the operands group.
- Strings use double quotes unless single quotes take fewer escapes. Adjacent strings become one if it fits on a line. Strings that need different quotes stay apart, and so do those with triple quotes, a `u`, or an escape that would take in the next digit. Prefixes are lowercase except for `R` and `U`, and in an order that Python 2 also accepts, such as `br`.
- A docstring in triple quotes uses `"""` unless it contains them. Only its shared indentation, the blank lines around its text, and the whitespace at the ends of its lines change. `inspect.cleandoc` ignores all of these except for the ends of lines, which no reader sees. If it has several lines, the closing quotes are on their own line. A docstring is treated like any other string, and keeps its whitespace, if it has a tab inside a line, or if it has several lines and an escape for whitespace such as `\n` or a backslash at the end of a line, because its text would change.
- A definition has two blank lines around it at the top level and one inside a class or a function. Definitions whose body is only `...` can stay together, because overloads and stubs read as one group. Elsewhere, one blank line stays, or two at the top level.
- `# fmt: off`, `# fmt: on`, and `# fmt: skip`, their `yapf` equivalents, and `ultra-uni-ignore` keep statements as written.
- A statement with a comment in an unusual place, such as between the parameters of a `lambda`, stays as written.

Python 2 code such as `print "a"` also works.

## Development

Tools are pinned in `mise.toml` (including zig and wasm-bindgen) and the Rust toolchain in `rust-toolchain.toml`, which mise also reads; run `mise install`, then `bun install` and `bun run test`.

The module documentation of `crates/ultra-uni/src/formatter/mod.rs` explains how to write a formatter.
