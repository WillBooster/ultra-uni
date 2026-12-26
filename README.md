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
//      cyclomaticComplexity: 3, cognitiveComplexity: 1, ncss: 2, maxNestingDepth: 1,
//      functions: [{ start: { line: 1, column: 1 }, end: { line: 2, column: 25 },
//                    cyclomaticComplexity: 2, cognitiveComplexity: 1, ncss: 2, maxNestingDepth: 1 }] }

lint('javascript', 'const x = 1; \n');
// => [{ rule: 'trailing-whitespace', message: 'Trailing whitespace',
//       start: { line: 1, column: 13 }, end: { line: 1, column: 14 } }]

format('javascript', 'const x = 1; \n\n');
// => 'const x = 1;\n'

syntaxTree('typescript', 'const x = 1;');
// => '(program (lexical_declaration (variable_declarator name: (identifier) value: (number))))'
```

Every function throws on an unsupported language, and `syntaxTree` also throws for `text`, which has no grammar.

Supported languages (`supportedLanguages()`): `c`, `cpp`, `csharp`, `css`, `dart`, `go`, `haskell`, `html`, `java`, `javascript`, `json`, `json5`, `jsonc`, `jsp`, `kotlin`, `less`, `php`, `python`, `ruby`, `rust`, `scss`, `text`, `tsx`, `typescript`, and `zig`.

`detectLanguage(path)` returns the language of a file, or `undefined`, without reading the file. Pass the path with its directories, because some of them decide too, such as `.vscode`. A `.h` file is `cpp`, which covers most C headers too. A `.json` file is `jsonc` if its path is well known for a tool that accepts comments, such as `tsconfig.json`, and `json` otherwise.

Haskell coverage follows the bundled grammar. GHC unboxed sums produce syntax diagnostics, and formatting requires a successful parse.

### Preprocessor configurations

C, C++, and C# files hold every build that their conditional directives (`#if`, `#ifdef`, `#ifndef`, `#elif`, `#elifdef`, `#elifndef`, `#else`, and `#endif`) can select, so `measure`, `lint`, and `format` analyze all of them instead of one configuration. A configuration is feasible when some definitions of the names its conditions read select it, after the file's own `#define` and `#undef` lines and without reaching an `#error`. When only `#error` leaves no configuration feasible, `#error` does not rule configurations out. The search treats every name that the file does not define, including `__has_include` and similar queries, as free. Included files are not read.

- `measure`: describes the source as written, because that is what a reader has to understand. The code of every arm that some feasible configuration activates counts once, wherever several configurations show it; an arm that no feasible configuration activates counts like a comment. The code is parsed through a set of feasible configurations in which every arm that holds code, directly or in a nested group, and that some feasible configuration activates is active at least once, so code that does not parse as written, such as a signature split across arms, is still measured. Arms that hold only directives and comments, such as `#define` lines that detect a compiler, are searched only inside function bodies, where whether they can be active decides whether their group scores; elsewhere their `#include` and `#define` lines count in `ncss` unless the condition is `0`. A function is identified by its position in the file, so two complete definitions in different arms are two functions, while signatures in different arms that share one body are one function. `lines` covers the whole file as written. Conditional directives that do not pair up are repaired as `lint` repairs them. Where `lint` would throw because the directives cannot be analyzed, `measure` still measures the text as written, scores no directive as a branch, and sets `directivesIgnored: true`.
  - A conditional group inside a function body scores like the control flow it expresses when at least two of its arms can be active, counting the empty `#else` of a group without one: the first such arm's directive like an `if`, each later `#elif`, `#elifdef`, or `#elifndef` like a chained branch (`elif`), and `#else` like an `else`, with the code inside the arms one nesting level deeper for `cognitiveComplexity` and `maxNestingDepth`. The logical operators in the conditions of those directives count as in the condition of an `if`, spelled as written. Groups outside function bodies, such as include guards, add no complexity; their code counts as usual.
- `lint`: reports the diagnostics of a set of feasible configurations in which every arm that any feasible configuration activates is active at least once. Positions refer to the original file, and a diagnostic found in several configurations is reported once. Conditional directives that do not pair up are reported as `syntax-error` diagnostics, and the rest of the file is linted as a compiler reads it after those errors: a stray `#elif`, `#else`, or `#endif`, and an `#elif` or `#else` after `#else`, is skipped, and a group without `#endif` ends at the end of the file.
- `format` of C and C++ lays out the code of every arm, [as described below](#c-and-c).
- `format` of C#: formats the code of every arm through the same set of configurations, throwing when any of them has a syntax error, and keeps a whitespace edit only when every configuration that shows that whitespace makes it, then checks that each configuration still parses to the same tree, and otherwise returns the file unchanged. Conditional directive lines, including their indentation and line endings, never change. When kept text retains CRLF in a uniformly CRLF file, the formatted file keeps that convention.

The search for configurations has a fixed limit on the total work of each call, the same in every environment. `lint` and `format` of C# throw when they reach the limit, when the solver cannot decide which configurations are feasible, or when no configuration is feasible even though `#error` does not rule configurations out, as when every configuration evaluates an invalid condition such as `#if 1 / 0`. `format` of C and C++ needs the search, and throws in the same cases, only if the brackets of the file do not match without it or the code looks incomplete. `format` also throws when the conditional directives do not pair up, such as on a missing `#endif`.

### Metrics

- `lines`: a line is `blank` if it holds only whitespace, `comment` if all its tokens belong to comments, and `code` otherwise.
- `functions`: one entry per function in source order: its half-open range and the metrics below. Functions, methods, constructors, property accessors, and lambdas count when they have a body, as do every Ruby block, every Haskell binding at the top level or in a class or instance (one written directly as a lambda, without parentheses or a type annotation, is only that lambda, with its range), and every Zig test. `cognitiveComplexity` and `ncss` include the functions nested inside, with their code one nesting level deeper, while `cyclomaticComplexity` and `maxNestingDepth` describe the function's own control flow.
- `functionCount`: the length of `functions`.
- `cyclomaticComplexity`: the sum of the McCabe complexities of the functions and of the code that runs outside them. A function, an initializer block, or top-level code starts at 1, and each conditional, loop, exception handler, guard (`case … when`), case, and short-circuit operator adds 1. Top-level code counts in JavaScript, TypeScript, Python, and Ruby, and elsewhere only when a file has statements outside every declaration (C#, Kotlin, and PHP).
- `cognitiveComplexity`: [SonarSource cognitive complexity](https://www.sonarsource.com/resources/cognitive-complexity/): 1 plus the nesting level per conditional, loop, handler, and switch; 1 per `else` (except in Python's `a if b else c` and a switch), chained branch (`elif`), guard, `goto`, or jump to a label; and 1 per sequence of the same logical operator, AND (`&&`, `and`) or OR (`||`, `or`), however it is spelled. The `if` of an `else if` scores and nests only as its `else`. It has no point for recursion, which needs to know what a call refers to.
- `ncss`: non-commenting source statements: 1 per import, declaration, statement, case label, and `else`, `catch`, or `finally` clause, and per `#include` and `#define`. Braces, `try` itself, annotations, and the parts of a `for` header count nothing of their own. A block with another keyword, such as Rust's `unsafe { … }`, `async { … }`, and `const { … }` or C#'s `checked { … }`, counts where it stands as a statement. A label counts where the language makes it a statement (C, C++, C#, Dart, Go, Java, JavaScript, PHP, and TypeScript), but not where it is a part of the loop or block it names (Kotlin, Rust, and Zig). A statement in another header counts, such as the `v := f()` of Go's `if v := f(); v > 0` and the communication of a `select` case. The members of a type count where the type is defined: in its named declaration, which in TypeScript includes an object type that is a part of the union or intersection an alias names, and in C, C++, and Zig also in a `struct { … }` written inside another declaration, which defines a type there. The members of an object or struct type that only annotates another declaration in TypeScript or Go do not count. The cases of an `enum` do not count, because together they are one list of names. Nor does a parameter, even one that also declares a property, such as Kotlin's `class A(val x: Int)` or the components of a Java record: it is part of the declaration it belongs to.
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

`measure` reads no functions or control flow in CSS, SCSS, LESS, HTML, JSON, JSP, and text, so their complexity metrics are omitted (`undefined`).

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

`format` trims trailing whitespace and trailing blank lines, normalizes CRLF to LF, and adds a final newline to non-empty code. It preserves whitespace in literals, JSX text, preformatted HTML and attribute values, Ruby data sections, PHP and JSP template text, and embedded JSP code. A protected value that reaches the end of the file keeps its original ending.

| Language                          | Additional formatting                                                                                               |
| --------------------------------- | ------------------------------------------------------------------------------------------------------------------- |
| Dart, JavaScript, TypeScript, TSX | Two-space block indentation, statement or declaration breaks, and spacing around supported operators and separators |
| C#, Java, PHP, Rust, Zig          | Four-space block indentation, statement breaks, and spacing around supported operators and separators               |
| Kotlin, Python                    | Inline spacing for operators, parameters, and argument lists                                                        |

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

#### C and C++

The layout aims for lines of at most 100 columns with an indentation of two spaces, which most clang-format styles use. It never adds or removes braces, reorders `#include` lines, or wraps comments. It changes only whitespace, with two exceptions: a `//` comment after code can move behind an opening brace, comma, `&&`, `||`, `|`, `+`, or `==` that starts the next line, because these end lines, and a backslash that continues a line outside directives goes away. Line endings become LF, except in a file whose raw strings span lines that end with CRLF, because these are part of the string. Its places for line breaks do not depend on the input, except where the list says so. At most one blank line stays.

- `*` and `&` stick to the name (`int *p, &r`), because they belong to it and not to the type. C and C++ agree, because headers are shared.
- Opening braces end the line that they belong to. Empty bodies are `{}`.
- A body has lines of its own, even without braces. Only a function in a class or a lambda with one simple statement can stay on one line.
- Arguments and parameters that do not fit get a line each, indented by one level, with the closing parenthesis on its own line. Aligning them with the opening parenthesis would move them all when the name changes. A lambda or braced list in the last position stays beside the parenthesis.
- Binary operators end a line. `<<`, `>>`, `?`, `:`, `.`, and `->` start one, because they say what the line is for.
- A stream chain fills its lines and starts a new one after `std::endl` or `"\n"`, so that it looks like its output.
- Three or more calls on members that do not fit get a line each.
- Constructor initializers and base classes stay on one line if they fit, and otherwise get a line each after the colon.
- `template <…>` has its own line, so that the name of what it declares starts the next one.
- Members of a type and enumerators have a line each. `case` labels are indented in their `switch`, and a jump such as `break` or `return`, or `[[fallthrough]];`, after the block of a `case` stays beside its brace. Labels for `goto` and access specifiers are one level left of the code. A blank line precedes an access specifier.
- The contents of namespaces and `extern "C"` are not indented, because they often span the file.
- Numbers and other short values fill the lines, and keep their rows if all rows have the same length and fit. A list of up to 32 rows such as `{1, 2}` has a line for each, and a longer one fills the lines. A trailing comma keeps a list on several lines.
- String literals beside each other have a line each.
- Comments that end consecutive lines share a column.
- A blank line separates definitions that take several lines.

Conditional directives do not stop the layout, even if an arm holds half of a statement or an opening brace. Directives start in the first column. If the file indents nested ones after the `#`, they are indented by their depth. A macro body is laid out if it has statements or braces, or if it is in parentheses and the macro has parameters. Any other body, such as `(4 * 1024)`, keeps its spaces, because `#` can turn them into text. The arguments of a macro are laid out like code, so the text that `#` makes of an expression can change its spaces. The backslashes of a macro share a column. A statement stays indented below a macro call without a semicolon if every such call in the file has it so, because nothing else tells that the macro controls it.

These stay as written: a statement after a comment with `ultra-uni-ignore`, `prettier-ignore`, or `oxfmt-ignore`, code between `// clang-format off` and `// clang-format on`, arms that hold prose or unfinished literals, Microsoft assembly blocks, Objective-C classes, code nested deeper than 150 levels, and a single function or type of several hundred thousand tokens, whose layout would take too much memory for a Worker.

A macro can make valid code look incomplete to the grammar, so `format` throws only if the code also looks incomplete to its own parser, for example without a semicolon or a bracket.

#### CSS, SCSS, and LESS

The layout aims for lines of at most 100 columns and does not depend on the layout of the input, except for blank lines, of which one stays, and the lines that comments are on. Declarations are never reordered or merged.

- Each selector and each declaration has its own line, even in a short rule, and every declaration ends with a semicolon. Adding one then changes one line.
- A list with an item of several words, such as transitions, shadows, and backgrounds, has one item per line, like the rows of a table. A list of single words, such as a font stack, stays on one line if it fits, and otherwise has one word per line, so that adding one changes one line.
- `grid-template` and `grid-template-areas` have one row of areas per line, so that the code shows the grid. Where track lists do not fit on one line, each line name starts a line.
- A long value breaks before the operators that bind most loosely, because these show its structure.
- A SCSS map that is a value has one entry per line and a trailing comma. Such maps grow. A map that is an argument stays on one line if it fits.
- A map that is the last argument of a call opens and closes on the lines of the parentheses, because lines with only a parenthesis show nothing.
- An empty block is `{}`, because a second line would show nothing.
- Most text whose letter case has no meaning is in lower case, for example `#FFF`, `COLOR: red`, `@MEDIA print`, and `!IMPORTANT`. Names whose case can matter keep it, such as classes, custom properties, keywords, and, because they can be the keys of a map, the properties of LESS.
- Units have their usual spelling, such as `px` and `kHz`, and numbers have a digit before the point and no zeros at the end of the fraction: `.50EM` becomes `0.5em`. The same value then always looks the same. A number without a unit keeps one zero, as in `20.0`, because browsers ignore `z-index: 20.0` but not `z-index: 20`.
- Strings and attribute values have double quotes, as in the other languages, unless single quotes take fewer escapes. A value such as `[size=1]` gets none, because browsers ignore the rule and quotes would make it apply.
- A detached ruleset of LESS ends with `};`, because LESS before 3.5 needs the semicolon.
- A slash has spaces around it, as in `grid-area: 1 / 2`, except in `font: 12px/1.5 serif`, where it joins two parts of one item.
- The value of a custom property keeps its numbers, colors, and quotes, because scripts can read them. A value with a block, `expression()`, and JavaScript in LESS keep their text too, because they are not CSS.
- A comment at the end of the line of an opening brace can be a directive of a linter for that line, so it stays there if it is the only comment next to the brace. Other comments next to the brace can move into the block.
- A comment with `ultra-uni-ignore`, `prettier-ignore`, or `oxfmt-ignore` keeps the statement after it as written.

`lint` also reports code that parses but that browsers do not read as it looks: `//` comments in CSS, a semicolon that makes browsers ignore the next rule, a declaration outside a rule, a missing value, a selector list that ends with a comma, punctuation that has no meaning in its place, and a no-break or ideographic space (U+00A0 or U+3000) where it looks like an ordinary one, for example in a class name or in an unquoted value. `format` accepts and keeps all of it.

Formatting of the other languages throws on syntax errors. It reparses layout changes and keeps the previous layout when the syntax tree would change. Rust macro token trees keep their inline layout.

## Development

Tools are pinned in `mise.toml` (including zig and wasm-bindgen) and the Rust toolchain in `rust-toolchain.toml`, which mise also reads; run `mise install`, then `bun install` and `bun run test`.

The module documentation of `crates/ultra-uni/src/formatter/mod.rs` explains how to write a formatter.
