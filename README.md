# ultra-uni

[![Test](https://github.com/WillBooster/ultra-uni/actions/workflows/test.yml/badge.svg)](https://github.com/WillBooster/ultra-uni/actions/workflows/test.yml)
[![Test rust](https://github.com/WillBooster/ultra-uni/actions/workflows/test-rust.yml/badge.svg)](https://github.com/WillBooster/ultra-uni/actions/workflows/test-rust.yml)
[![wbfy](https://img.shields.io/badge/wbfy-22.10.1-1e90ff.svg)](https://github.com/WillBooster/shared/tree/main/packages/wbfy)

All-in-one metrics, linter, and formatter for multiple languages, built for WebAssembly and Cloudflare Workers.

## Usage

Import the package in Node.js, Bun, Cloudflare Workers (bundled by Wrangler), and Next.js or vinext apps, both in server code and in client components. It loads its WebAssembly binary on import, so the functions need no setup call.

On Node.js, the package reads its WebAssembly binary from beside its own module, so a framework server build must keep the package external:

- Next.js: set `serverExternalPackages: ['ultra-uni']` in `next.config`.
- vinext without the Cloudflare Vite plugin, including static export: set `ssr: { external: ['ultra-uni'] }` in `vite.config`. vinext with the Cloudflare Vite plugin needs nothing.

The Next.js Edge runtime is not supported. vinext with the Cloudflare Vite plugin fails build-time prerendering (`vinext({ prerender: true })`) whenever the prerender step loads server code that imports the package, because it runs the Worker bundle on Node.js, which cannot load the package's WebAssembly import. `export const dynamic = 'force-dynamic'` skips only that page's render, so it helps only when nothing but pages without dynamic segments, directly or through their components, imports the package; otherwise (e.g., a layout or `not-found` imports it) leave build-time prerendering off.

```ts
import { format, lint, measure, supportedLanguages, syntaxTree } from 'ultra-uni';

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

Supported languages (`supportedLanguages()`): `c`, `cpp`, `csharp`, `css`, `dart`, `haskell`, `html`, `java`, `javascript`, `jsp`, `kotlin`, `php`, `python`, `ruby`, `rust`, `text`, `tsx`, `typescript`, and `zig`.

Haskell coverage follows the bundled grammar. GHC unboxed sums produce syntax diagnostics, and formatting requires a successful parse.

### Build configurations

`measure`, `lint`, and `format` accept the configuration of a C, C++, or C# build as an optional third argument. Without it, they analyze the file as written. An empty array selects the build without supplied symbols; `#define` and `#undef` lines in the file still apply to a selected build. Other languages throw when given symbols.

- C#: each symbol is a name the project defines.
- C and C++: each symbol is the argument of a compiler `-D` option: `NAME` defines `NAME` as `1`, `NAME=` defines it as empty, and `NAME=value` or `NAME(params)=body` define it as written. No macro is predefined, so supply the ones the build relies on, such as `__STDC_VERSION__`, `__cplusplus`, compiler and target macros, and macros from included files, which are not read. A `__has_include` or other `__has_*` query yields `0` unless a symbol such as `__has_include(x)=1` defines it.

```ts
measure('csharp', source); // as written
measure('csharp', source, []); // the build without project symbols
lint('csharp', source, ['DEBUG']); // the build that defines DEBUG
format('cpp', source, ['__cplusplus=201703L', 'LEVEL=2', 'MAX(a,b)=((a)>(b)?(a):(b))']);
```

For a selected build, function counts, complexity, and diagnostics cover the code that build compiles, at their positions in the original file. Line counts always cover the whole file, including directives and disabled branches. Formatting keeps conditional directive lines (`#if`, `#ifdef`, `#elif`, `#else`, `#endif`, and the like) and disabled branches byte for byte, including their line endings, and still adds a final newline when the file ends without one; it also keeps C# `#define` and `#undef` lines, while C and C++ format them as code. When that kept text retains CRLF in a uniformly CRLF file, the formatted file keeps that convention. Between code separated by kept lines, layout edits change only the indentation of the next line of code, and trailing whitespace on active lines is still removed. Each call throws when the selected build cannot be determined, such as on a missing `#endif`, an invalid condition that the build evaluates, or a C or C++ condition that calls an undefined function-like macro; conditions it skips are not checked.

As written, C# analysis follows the branch selected by the grammar in each conditional compilation group. Function counts, complexity, and syntax diagnostics cover the parsed branch. Line counts cover the whole file, including comments recognized in inactive code fragments. The formatter preserves conditional directive indentation and the layout of inactive branches. For whitespace cleanup it protects literal values in a branch that parses independently, and preserves the entire body when it cannot identify those values. When protected text retains CRLF, formatting keeps a uniformly CRLF C# file in that convention.

### Metrics

- `lines`: a line is `blank` if it holds only whitespace, `comment` if all its tokens belong to comments, and `code` otherwise.
- `functionCount`: functions, methods, constructors, property accessors, and lambdas that have a body; every Ruby block counts as a lambda.
- `cyclomaticComplexity`: McCabe complexity of the whole file: 1, plus 1 per function, plus 1 per conditional (including Rust's `let ... else`), loop, exception handler, chained branch (`elif`, `elsif`, `elseif`), guard (e.g., `case ... when`), case other than a default or an unguarded `_` wildcard (or Haskell's `otherwise` guard), and logical or coalescing operator (`&&`, `||`, `and`, `or`, `xor`, `??`, `?:`, `orelse`, and the short-circuit assignments `&&=`, `||=`, `??=`).
- `cognitiveComplexity`: a simplified SonarSource cognitive complexity: 1 plus the nesting level per conditional, loop, handler, and switch (Rust's `let ... else` scores only through its `else`); 1 per `else` branch of a conditional, loop, or handler (not the `else` of a ternary expression or of a switch), chained branch (`elif`, `elsif`, `elseif`), or guard (e.g., `case ... when`); and 1 per sequence of the same logical operator (grouping parentheses start a new sequence). A function nested inside another function also raises the nesting level by 1. The `if` of an `else if` scores only through its `else`, without a point or nesting level of its own.
- `maxNestingDepth`: the deepest nesting of conditionals, loops, handlers, and switches.

CSS, HTML, JSP, and text have no functions or control flow, so their complexity metrics are omitted (`undefined`).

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

Formatting throws on syntax errors. It reparses layout changes and keeps the previous layout when the syntax tree would change. Rust macro token trees keep their inline layout.

## Development

Tools are pinned in `mise.toml` (including zig and wasm-bindgen) and the Rust toolchain in `rust-toolchain.toml`, which mise also reads; run `mise install`, then `bun install` and `bun run test`.
