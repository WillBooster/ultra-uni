import { readFileSync } from 'node:fs';
import path from 'node:path';

import { describe, expect, test } from 'vitest';
import { z } from 'zod';

import { call, supportedLanguages, withFreshWorker } from '../helpers/worker';

async function complexities(
  language: string,
  source: string
): Promise<{ cyclomaticComplexity: number; cognitiveComplexity: number }> {
  const { body } = await call('measure', language, source);
  const { cyclomaticComplexity, cognitiveComplexity } = (
    body as { result: { cyclomaticComplexity: number; cognitiveComplexity: number } }
  ).result;
  return { cyclomaticComplexity, cognitiveComplexity };
}

// The same program in each language: a function whose `if (x > 0 && x < 10)` holds a loop and is
// followed by `else if` and `else`.
const equivalentPrograms = {
  c: `// comment
int f(int x) {
  if (x > 0 && x < 10) {
    for (int i = 0; i < x; i++) {}
  } else if (x < 0) {
    return 1;
  } else {
    return 2;
  }
  return 0;
}
`,
  cpp: `// comment
int f(int x) {
  if (x > 0 && x < 10) {
    for (int i : v) {}
  } else if (x < 0) {
    return 1;
  } else {
    return 2;
  }
  return 0;
}
`,
  csharp: `// comment
class A {
  int F(int x) {
    if (x > 0 && x < 10) {
      foreach (var i in v) {}
    } else if (x < 0) {
      return 1;
    } else {
      return 2;
    }
    return 0;
  }
}
`,
  dart: `// comment
int f(int x) {
  if (x > 0 && x < 10) {
    for (var i in v) {}
  } else if (x < 0) {
    return 1;
  } else {
    return 2;
  }
  return 0;
}
`,
  go: `// comment
func f(x int) int {
	if x > 0 && x < 10 {
		for range v {
		}
	} else if x < 0 {
		return 1
	} else {
		return 2
	}
	return 0
}
`,
  java: `// comment
class A {
  int f(int x) {
    if (x > 0 && x < 10) {
      for (int i : v) {}
    } else if (x < 0) {
      return 1;
    } else {
      return 2;
    }
    return 0;
  }
}
`,
  javascript: `// comment
function f(x) {
  if (x > 0 && x < 10) {
    for (const i of v) {}
  } else if (x < 0) {
    return 1;
  } else {
    return 2;
  }
  return 0;
}
`,
  kotlin: `// comment
fun f(x: Int): Int {
  if (x > 0 && x < 10) {
    for (i in v) {}
  } else if (x < 0) {
    return 1
  } else {
    return 2
  }
  return 0
}
`,
  php: `<?php
// comment
function f($x) {
  if ($x > 0 && $x < 10) {
    foreach ($v as $i) {}
  } elseif ($x < 0) {
    return 1;
  } else {
    return 2;
  }
  return 0;
}
`,
  python: `# comment
def f(x):
    if x > 0 and x < 10:
        for i in v:
            pass
    elif x < 0:
        return 1
    else:
        return 2
    return 0
`,
  ruby: `# comment
def f(x)
  if x > 0 && x < 10
    for i in v
    end
  elsif x < 0
    return 1
  else
    return 2
  end
  0
end
`,
  rust: `// comment
fn f(x: i32) -> i32 {
    if x > 0 && x < 10 {
        for i in v {}
    } else if x < 0 {
        return 1;
    } else {
        return 2;
    }
    0
}
`,
  tsx: `// comment
function f(x: number) {
  if (x > 0 && x < 10) {
    for (const i of v) {}
  } else if (x < 0) {
    return <a />;
  } else {
    return 2;
  }
  return 0;
}
`,
  typescript: `// comment
function f(x: number): number {
  if (x > 0 && x < 10) {
    for (const i of v) {}
  } else if (x < 0) {
    return 1;
  } else {
    return 2;
  }
  return 0;
}
`,
  zig: `// comment
fn f(x: i32) i32 {
    if (x > 0 and x < 10) {
        for (v) |i| {}
    } else if (x < 0) {
        return 1;
    } else {
        return 2;
    }
    return 0;
}
`,
};

test('lists the supported languages in identifier order', async () => {
  expect(await supportedLanguages()).toEqual({
    languages: [
      'c',
      'cpp',
      'csharp',
      'css',
      'dart',
      'dunlin',
      'go',
      'graphql',
      'haskell',
      'html',
      'java',
      'javascript',
      'json',
      'json5',
      'jsonc',
      'jsp',
      'kotlin',
      'less',
      'markdown',
      'php',
      'python',
      'ruby',
      'rust',
      'scss',
      'text',
      'tsx',
      'typescript',
      'vue',
      'yaml',
      'zig',
    ],
  });
});

test.each(Object.entries(equivalentPrograms))(
  'measures %s consistently with other languages',
  async (language, source) => {
    const lineCount = source.split('\n').length - 1;
    const isInClass = ['csharp', 'java'].includes(language);
    // Counts `elif`, while `else if` is an `else` and an `if`.
    const hasElif = ['php', 'ruby'].includes(language);
    const isScript = ['javascript', 'python', 'ruby', 'tsx', 'typescript'].includes(language);
    const summary = {
      functionCount: 1,
      cyclomaticComplexity: isScript ? 6 : 5,
      cognitiveComplexity: 6,
      ncss: 9 + (isInClass ? 1 : 0) - (hasElif ? 1 : 0),
      maxNestingDepth: 2,
    };
    expect(await call('measureSummary', language, source)).toEqual({ status: 200, body: { result: summary } });
    expect(await call('measure', language, source)).toMatchObject({
      status: 200,
      body: {
        result: {
          lines: { total: lineCount, code: lineCount - 1, comment: 1, blank: 0 },
          ...summary,
          functions: [
            {
              // The function, `if`, `&&`, the loop, and `else if`.
              cyclomaticComplexity: 5,
              cognitiveComplexity: 6,
              maxNestingDepth: 2,
            },
          ],
        },
      },
    });
  }
);

test('detailed measurement names a function after its variable and leaves its result anonymous', async () => {
  const source = '// α\nconst outer = x => y => x && y;\n';
  const detailed = await call('measureDetailed', 'javascript', source);
  expect(detailed).toMatchObject({
    status: 200,
    body: {
      result: {
        bytes: Buffer.byteLength(source),
        codeLineNumbers: [2],
        functions: [
          {
            name: 'outer',
            nodeType: 'arrow_function',
            parameterCount: 1,
            cognitiveComplexity: 1,
            cyclomaticComplexity: 1,
          },
          { nodeType: 'arrow_function', parameterCount: 1, cognitiveComplexity: 1, cyclomaticComplexity: 2 },
        ],
      },
    },
  });
  expect(detailed.body).not.toHaveProperty('result.functions.1.name');
});

test('a language without complexity contributes zero to a summary', async () => {
  expect(await call('measureSummary', 'json', '{"ok":true}')).toEqual({
    status: 200,
    body: {
      result: { functionCount: 0, cyclomaticComplexity: 0, cognitiveComplexity: 0, ncss: 0, maxNestingDepth: 0 },
    },
  });
});

test.each([
  {
    construct: 'a guarded C# discard case',
    language: 'csharp',
    source: 'class A { int F(int x) { return x switch { _ when x > 0 => 1, _ => 2 }; } }\n',
    cyclomaticComplexity: 2,
  },
  {
    construct: 'a guarded Python wildcard case',
    language: 'python',
    source: 'def f(x):\n    match x:\n        case _ if x:\n            pass\n',
    cyclomaticComplexity: 3,
  },
  {
    construct: 'a guarded Rust wildcard arm',
    language: 'rust',
    source: 'fn f(x: i32) -> i32 { match x { _ if x > 0 => 1, _ => 0 } }\n',
    cyclomaticComplexity: 2,
  },
  {
    construct: 'a guarded Dart wildcard case',
    language: 'dart',
    source: 'int f(int x) { switch (x) { case _ when x > 0: return 1; default: return 2; } }\n',
    cyclomaticComplexity: 2,
  },
  {
    construct: 'a guarded Haskell wildcard alternative',
    language: 'haskell',
    source: 'f x = case x of\n  _ | x > 0 -> 1\n  _ -> 0\n',
    cyclomaticComplexity: 2,
  },
  {
    construct: 'a Dart if-case guard',
    language: 'dart',
    source: 'int f(int x) { if (x case int n when n > 0) { return 1; } return 0; }\n',
    cyclomaticComplexity: 3,
  },
  {
    construct: 'a C# exception filter',
    language: 'csharp',
    source: 'class A { int F(int x) { try { return 1; } catch (System.Exception e) when (x > 0) { return 2; } } }\n',
    cyclomaticComplexity: 3,
  },
])('scores the guard of $construct as a path', async ({ language, source, cyclomaticComplexity }) => {
  const { body } = await call('measure', language, source);
  expect(body).toMatchObject({ result: { cyclomaticComplexity } });
});

test.each([
  { guard: '', cyclomaticComplexity: 2, cognitiveComplexity: 1 },
  { guard: ' if x > 0', cyclomaticComplexity: 3, cognitiveComplexity: 2 },
])('scores a Kotlin when entry with guard "$guard"', async ({ guard, cyclomaticComplexity, cognitiveComplexity }) => {
  const source = `fun f(x: Any) = when (x) { is Int${guard} -> 1 else -> 0 }\n`;
  const { body } = await call('measure', 'kotlin', source);
  expect(body).toMatchObject({ result: { cyclomaticComplexity, cognitiveComplexity, maxNestingDepth: 1 } });
});

test.each([
  { construct: 'a Rust let-else', language: 'rust', source: 'fn f() { let Some(x) = opt else { return }; }\n' },
  { construct: "Kotlin's elvis operator", language: 'kotlin', source: 'fun f(a: Int?, b: Int): Int = a ?: b\n' },
  {
    construct: "Zig's orelse with an unreachable operand",
    language: 'zig',
    source: 'fn f(a: ?u32) u32 {\n    return a orelse unreachable;\n}\n',
  },
  { construct: "Zig's orelse", language: 'zig', source: 'fn f(a: ?i32) i32 {\n    return a orelse 0;\n}\n' },
])('scores $construct as one decision path', async ({ language, source }) => {
  const { body } = await call('measure', language, source);
  expect(body).toMatchObject({ result: { cyclomaticComplexity: 2 } });
});

test('measures the contracts and members of a Dunlin machine', async () => {
  const source = `pub struct Item { count: Nat }
fn half(n: Nat) -> Nat
  requires n > 0 && n < 9;
  ensures result <= n;
{ if n < 3 { 1 } else if n < 6 { 2 } else { 4 } }
machine Shelf {
  state { stock: Nat = 3, last: Option<Nat> = None }
  action take(n: Nat) {
    requires n <= stock;
    let left = stock - n;
    next { stock: left, last: Some(n) }
  }
  view latest() -> Nat { match last { Some(n) => n, _ => 0 } }
  invariant bounded { stock <= 3 }
  terminal { stock == 0 }
}
`;
  expect(await call('lint', 'dunlin', source)).toMatchObject({ body: { result: [] } });
  const { body } = await call('measure', 'dunlin', source);
  const metrics = (body as { result: { functions: Record<string, unknown>[] } }).result;
  const scores = metrics.functions.map(({ cognitiveComplexity, cyclomaticComplexity, ncss }) => ({
    cognitiveComplexity,
    cyclomaticComplexity,
    ncss,
  }));
  expect(metrics).toMatchObject({ functionCount: 5, ncss: 28 });
  expect(scores).toEqual([
    // The conjunction in the precondition scores like one in the body.
    { cognitiveComplexity: 4, cyclomaticComplexity: 4, ncss: 9 },
    { cognitiveComplexity: 0, cyclomaticComplexity: 1, ncss: 4 },
    { cognitiveComplexity: 1, cyclomaticComplexity: 2, ncss: 6 },
    { cognitiveComplexity: 0, cyclomaticComplexity: 1, ncss: 2 },
    { cognitiveComplexity: 0, cyclomaticComplexity: 1, ncss: 2 },
  ]);
});

test('counts a Haskell lambda-cases expression as a function with two alternatives', async () => {
  const { body } = await call('measure', 'haskell', 'f = \\cases\n  1 -> 1\n  2 -> 2\n');
  expect(body).toMatchObject({ result: { functionCount: 1, cyclomaticComplexity: 3 } });
});

test.each([
  { construct: 'destructor', source: 'class A { ~A() { } }\n' },
  { construct: 'expression-bodied property', source: 'class A { int P => 1; }\n' },
  { construct: 'expression-bodied indexer', source: 'class A { int this[int i] => i; }\n' },
])('counts a C# $construct as a function', async ({ source }) => {
  const { body } = await call('measure', 'csharp', source);
  expect(body).toMatchObject({ result: { functionCount: 1, cyclomaticComplexity: 1 } });
});

test.each([
  { construct: 'case expression', source: 'f x = case x of\n  1 -> if a then b else c\n  _ -> d\n' },
  { construct: 'lambda-case expression', source: 'f = \\case\n  1 -> if a then b else c\n  _ -> d\n' },
])('scores a Haskell $construct as a switch', async ({ source }) => {
  const { body } = await call('measure', 'haskell', source);
  expect(body).toMatchObject({ result: { cognitiveComplexity: 4, maxNestingDepth: 2 } });
});

test.each([
  {
    construct: 'Java method overloads',
    language: 'java',
    source: 'class A { int f(int x) { return 1; } int f(double y) { return 2; } }\n',
  },
  {
    construct: 'JavaScript getter and setter',
    language: 'javascript',
    source: 'class A { get x() { return 1; } set x(v) {} }\n',
  },
])('counts $construct as separate functions', async ({ language, source }) => {
  const { body } = await call('measure', language, source);
  expect(body).toMatchObject({ result: { functionCount: 2 } });
});

test('counts conditional C# method signatures sharing a body as one function', async () => {
  const source = `class A {
#if FEATURE
  int F(int x)
#else
  int F(double x)
#endif
  { if (x > 0) return 1; return 0; }
}
`;
  const { body } = await call('measure', 'csharp', source);
  expect(body).toMatchObject({ result: { functionCount: 1, cyclomaticComplexity: 2, cognitiveComplexity: 1 } });
});

// One function in two versions: the heavy one nests two conditionals, the light one has one.
const heavyFunction = 'int f(int a, int b) {\n  if (a) {\n    if (b) {\n      return 1;\n    }\n  }\n  return 0;\n}\n';
const lightFunction = 'int f(int a, int b) {\n  if (a) {\n    return 1;\n  }\n  return 0;\n}\n';
const bothVersionsMetrics = {
  functionCount: 2,
  cyclomaticComplexity: 5,
  cognitiveComplexity: 4,
  maxNestingDepth: 2,
  functions: [
    { cyclomaticComplexity: 3, cognitiveComplexity: 3, maxNestingDepth: 2 },
    { cyclomaticComplexity: 2, cognitiveComplexity: 1, maxNestingDepth: 1 },
  ],
};

function toCSharp(fn: string): string {
  const method = fn.replace('int f(int a, int b)', 'int F(bool a, bool b)').replaceAll(/^/gm, '  ');
  return `class C {\n${method.trimEnd()}\n}\n`;
}

describe.each(['c', 'cpp'])('every feasible configuration of a %s file', (language) => {
  test('measures every arm as written', async () => {
    expect(await call('measure', language, `#ifdef A\n${heavyFunction}#else\n${lightFunction}#endif\n`)).toMatchObject({
      status: 200,
      body: { result: { lines: { total: 17, code: 17, comment: 0, blank: 0 }, ...bothVersionsMetrics } },
    });
  });

  test('scores conditional directives inside a function body like the control flow they express', async () => {
    // Each directive scores like an `if` (cognitive 1 + 0), and each `if` inside an arm nests one level deeper (1 + 1).
    const source = `int f(int x) {
#ifdef _WIN32
  if (x) return 1;
#endif
#ifdef __APPLE__
  if (x > 1) return 2;
#endif
#ifdef __linux__
  if (x > 2) return 3;
#endif
  return 0;
}
`;
    const summary = { functionCount: 1, cyclomaticComplexity: 7, cognitiveComplexity: 9, maxNestingDepth: 2 };
    for (const operation of ['measure', 'measureSummary']) {
      expect(await call(operation, language, source)).toMatchObject({ status: 200, body: { result: summary } });
    }
  });

  test('scores #elif and #else like a chained branch and an else, with the logical operators of their conditions', async () => {
    // #if: 1 path and 1 point, plus 2 operators in 2 sequences; #elif: 1 and 1, plus 1 and 1; #else: 1 point.
    const source =
      'int f(int x) {\n#if defined(A) && defined(B) || C\n  x++;\n#elif D || E\n  x--;\n#else\n  x = 0;\n#endif\n  return x;\n}\n';
    expect(await call('measure', language, source)).toMatchObject({
      status: 200,
      body: { result: { functionCount: 1, cyclomaticComplexity: 6, cognitiveComplexity: 6, maxNestingDepth: 1 } },
    });
  });

  test('scores no branch for a group of which configurations activate only one arm', async () => {
    // `#if 0` never compiles its arm, and `#if 1` always does; only the two `if` statements count.
    const source =
      'int f(int x) {\n#if 0\n  if (x) return 1;\n#endif\n#if 1\n  if (x) return 2;\n#endif\n  if (x > 2) return 3;\n  return 0;\n}\n';
    expect(await call('measure', language, source)).toMatchObject({
      status: 200,
      body: { result: { functionCount: 1, cyclomaticComplexity: 3, cognitiveComplexity: 2, maxNestingDepth: 1 } },
    });
  });

  test('adds no complexity for conditional directives outside function bodies', async () => {
    const source = '#ifndef H\n#define H\n#if defined(A) && B\nint f(void) { return 0; }\n#endif\n#endif\n';
    expect(await call('measure', language, source)).toMatchObject({
      status: 200,
      body: { result: { functionCount: 1, cyclomaticComplexity: 1, cognitiveComplexity: 0, maxNestingDepth: 0 } },
    });
  });

  test('reports the diagnostics of every arm once at original positions', async () => {
    const source = '#if LEVEL > 1\nint x = ;\n#elif defined(TRACE)\nint y;  \n#endif \nint z; \n';
    expect(await call('lint', language, source)).toMatchObject({
      status: 200,
      body: {
        result: [
          { rule: 'syntax-error', start: { line: 2 } },
          { rule: 'trailing-whitespace', start: { line: 4, column: 7 }, end: { line: 4, column: 9 } },
          { rule: 'trailing-whitespace', start: { line: 5, column: 7 }, end: { line: 5, column: 8 } },
          { rule: 'trailing-whitespace', start: { line: 6, column: 7 }, end: { line: 6, column: 8 } },
        ],
      },
    });
  });

  test('skips an arm that no configuration activates', async () => {
    const source = '#if defined(A) && !defined(A)\nint x = ;\n#endif\nint y;\n';
    expect(await call('lint', language, source)).toEqual({ status: 200, body: { result: [] } });
  });

  test('format throws on a missing #endif', async () => {
    expect(await call('format', language, '#ifdef A\nint x;\n')).toEqual({
      status: 400,
      body: { error: 'Missing #endif' },
    });
  });

  test('measures the repaired structure of malformed conditional directives', async () => {
    const source = `#else\n${heavyFunction}#ifdef A\nint g(void) { return 0; }\n`;
    expect(await call('measure', language, source)).toMatchObject({
      status: 200,
      body: { result: { functionCount: 2 } },
    });
  });

  test.each(['#endif\n', '#else\nint f(void) { return 0; }\n', 'int f(void) { return 0; }\n#elif A\n'])(
    'measures a file whose only conditional directive is stray: %j',
    async (source) => {
      expect(await call('measure', language, source)).toMatchObject({ status: 200 });
    }
  );

  test.each(['measure', 'lint', 'format'])(
    '%s analyzes a file that only an unconditional #error makes infeasible',
    async (operation) => {
      const source = '#error unsupported\nint f(void) { return 0; }\n#ifdef A\nint g(void) { return 1; }\n#endif\n';
      expect(await call(operation, language, source)).toMatchObject({ status: 200 });
    }
  );

  test('lints an arm that holds an #error in a file that only #error makes infeasible', async () => {
    const source = '#error unsupported\n#ifdef A\n#error A\nint g(void) { return 1 }\n#endif\n';
    expect(await call('lint', language, source)).toMatchObject({
      status: 200,
      body: { result: [{ rule: 'syntax-error', start: { line: 4 } }] },
    });
  });

  test('reports malformed conditional structure at its directives and lints the repaired arms', async () => {
    const source = '#else\nint x;\n#ifdef A\nint y = ;\n#else\n#elif C\n#endif\n#endif\n#if B\nint z; \n';
    expect(await call('lint', language, source)).toMatchObject({
      status: 200,
      body: {
        result: [
          { rule: 'syntax-error', message: 'Unexpected #else without #if', start: { line: 1, column: 1 } },
          { rule: 'syntax-error', start: { line: 4 } },
          { rule: 'syntax-error', message: 'Unexpected #elif after #else', start: { line: 6, column: 1 } },
          { rule: 'syntax-error', message: 'Unexpected #endif without #if', start: { line: 8, column: 1 } },
          { rule: 'syntax-error', message: 'Missing #endif', start: { line: 9, column: 1 } },
          { rule: 'trailing-whitespace', start: { line: 10, column: 7 } },
        ],
      },
    });
  });

  test('throws instead of exhausting the stack on a deeply nested condition', async () => {
    const source = `#if ${'('.repeat(5000)}1${')'.repeat(5000)}\nint x;\n#endif\n`;
    expect(await call('lint', language, source)).toEqual({
      status: 400,
      body: { error: 'A preprocessor condition nests deeper than 1000 levels' },
    });
  });
});

describe('every feasible configuration of a C# file', () => {
  test('measures every arm as written', async () => {
    const source = `#if A\n${toCSharp(heavyFunction)}#else\n${toCSharp(lightFunction)}#endif\n`;
    expect(await call('measure', 'csharp', source)).toMatchObject({
      status: 200,
      body: { result: { lines: { total: 21, code: 21, comment: 0, blank: 0 }, ...bothVersionsMetrics } },
    });
  });

  test('scores a conditional directive inside a method like an if', async () => {
    const source =
      'class C {\n  int F(int x) {\n#if DEBUG && TRACE\n    if (x > 0) return 1;\n#endif\n    return 0;\n  }\n}\n';
    expect(await call('measure', 'csharp', source)).toMatchObject({
      status: 200,
      body: { result: { functionCount: 1, cyclomaticComplexity: 4, cognitiveComplexity: 4, maxNestingDepth: 2 } },
    });
  });

  test.each([
    ['NEL', '\u0085'],
    ['LS', '\u2028'],
    ['PS', '\u2029'],
  ])('formats a file whose directive lines end with %s', async (_, terminator) => {
    const response = await call(
      'format',
      'csharp',
      `#if A${terminator}class C{int x;}${terminator}#endif${terminator}`
    );
    expect(response.status).toBe(200);
  });

  const source = `class A {
#if DEBUG
  void F(int x) { int z = ; }
#else
    void   G( )  {  }   
#endif
void H(){return;}
}
`;

  test('reports the diagnostics of every arm at original positions', async () => {
    expect(await call('lint', 'csharp', source)).toMatchObject({
      status: 200,
      body: {
        result: [
          { rule: 'syntax-error', start: { line: 3 } },
          { rule: 'trailing-whitespace', start: { line: 5, column: 22 }, end: { line: 5, column: 25 } },
        ],
      },
    });
  });

  test('formats every arm and keeps directive lines and CRLF line endings', async () => {
    const valid = source.replace('int z = ;', 'if (x > 0) { }');
    const formatted = `class A
{
#if DEBUG
    void F(int x)
    {
        if (x > 0) { }
    }
#else
    void G() { }
#endif

    void H()
    {
        return;
    }
}
`;
    expect(await call('format', 'csharp', valid.replaceAll('\n', '\r\n'))).toEqual({
      status: 200,
      body: { result: formatted.replaceAll('\n', '\r\n') },
    });
    expect(await call('format', 'csharp', formatted)).toEqual({ status: 200, body: { result: formatted } });
  });

  test.each(['\n\n', ''])('ends a file whose last line is a directive with one newline after %j', async (ending) => {
    expect(await call('format', 'csharp', `#if X\nclass A{int x;}\n#endif${ending}`)).toEqual({
      status: 200,
      body: { result: '#if X\nclass A\n{\n    int x;\n}\n#endif\n' },
    });
  });
});

test('lints each configuration of zstd cover.c without the syntax errors of its written text', async () => {
  const source = readFileSync(path.resolve(import.meta.dirname, '..', 'fixtures', 'oss', 'zstd-cover.c'), 'utf8');
  // As written, the grammar cannot parse the conditional signatures of COVER_strict_cmp at line 291.
  expect(await call('lint', 'c', source)).toEqual({ status: 200, body: { result: [] } });
});

test('lints curl_setup.h, whose arms that hold an #error no feasible configuration activates', async () => {
  const source = readFileSync(path.resolve(import.meta.dirname, '..', 'fixtures', 'oss', 'curl-curl_setup.h'), 'utf8');
  expect(await call('lint', 'c', source)).toMatchObject({ status: 200 });
}, 120_000);

test('spans every conditional signature and body of a function', async () => {
  const source =
    'class A {\n#if B\n  int F(int x)\n#else\n  int F()\n#endif\n  { return 1; }\n  int G() =>\n#if !B\n    1;\n#else\n    2;\n#endif\n}\n';
  expect(await call('measure', 'csharp', source)).toMatchObject({
    body: {
      result: {
        functions: [
          { start: { line: 3 }, end: { line: 7 } },
          { start: { line: 8 }, end: { line: 12 } },
        ],
      },
    },
  });
});

test('counts a C# method whose expression body differs per #if arm as one function', async () => {
  const source = readFileSync(path.resolve(import.meta.dirname, '..', 'fixtures', 'oss', 'polly-KeyHelper.cs'), 'utf8');
  const { body } = await call('measure', 'csharp', source);
  expect(body).toMatchObject({ result: { functionCount: 1 } });
});

test.each([
  { language: 'c', file: 'mingw-w64-dllargv.c', functionCount: 1 },
  { language: 'cpp', file: 'bullet3-eglRendererPlugin.cpp', functionCount: 7 },
] as const)(
  'counts a $language function whose declarator is split across #if branches before a shared body',
  async ({ language, file, functionCount }) => {
    const source = readFileSync(path.resolve(import.meta.dirname, '..', 'fixtures', 'oss', file), 'utf8');
    const { body } = await call('measure', language, source);
    expect(body).toMatchObject({ result: { functionCount } });
  }
);

test('measures the same whether a #define continues onto the next line', async () => {
  // At lines 54-55, the replacement list holds an identifier with an `R` and string literals, but no raw string literal.
  const source = readFileSync(
    path.resolve(import.meta.dirname, '..', 'fixtures', 'oss', 'curl-upload-pausing.c'),
    'utf8'
  );
  const written = await complexities('c', source);
  const joined = await complexities('c', source.replace('"-%" \\\n                                  ', '"-%"'));
  expect(written).toEqual(joined);
});

test('scores a group in a braceless if body the same whether its arm starts with a #define', async () => {
  // At lines 47-55, the `#if` is the body of `if(protocol == IPPROTO_TCP)`, and its first arm opens with a nested `#ifndef` and `#define`.
  const source = readFileSync(path.resolve(import.meta.dirname, '..', 'fixtures', 'oss', 'curl-tool_cb_soc.c'), 'utf8');
  const written = await complexities('c', source);
  const withoutDefine = await complexities('c', source.replace('#  define IPPROTO_MPTCP 262\n', ''));
  expect(written).toEqual(withoutDefine);
});

test('scores a group in a lambda that a member initializer list holds', async () => {
  // At lines 49-56, the #ifdef group is in the lambda that initializes `m_socket_provider`, outside the constructor's body.
  const source = readFileSync(
    path.resolve(import.meta.dirname, '..', 'fixtures', 'oss', 'realm-core-sync_client.hpp'),
    'utf8'
  );
  const written = await complexities('cpp', source);
  const withoutGroup = await complexities(
    'cpp',
    source
      .replace('#ifdef __EMSCRIPTEN__\n            return std::make_shared<EmscriptenSocketProvider>();\n#else\n', '')
      .replace('#endif\n        }())', '        }())')
  );
  expect(written).toEqual({
    cyclomaticComplexity: withoutGroup.cyclomaticComplexity + 1,
    cognitiveComplexity: withoutGroup.cognitiveComplexity + 3,
  });
});

test('counts a C++ constructor written as a function-try-block and scores directives in its body', async () => {
  // At lines 376-544, PinnedArena::PinnedArena is a constructor function-try-block whose body contains two #if/#ifdef groups.
  const source = readFileSync(
    path.resolve(import.meta.dirname, '..', 'fixtures', 'oss', 'strata-pinned.dp.cpp'),
    'utf8'
  );
  const withoutTry = source
    .replace('uint64_t shared_pack_hash) try\n', 'uint64_t shared_pack_hash)\n')
    .replace(
      'catch (sycl::exception const &exc) {\n  std::cerr << exc.what() << "Exception caught at file:" << __FILE__\n            << ", line:" << __LINE__ << std::endl;\n  std::exit(1);\n}\n',
      ''
    );
  const withoutDirectives = source
    .replace('#if defined(SYCL_EXT_ONEAPI_COPY_OPTIMIZE)\n', '')
    .replace('    }\n#endif\n\n    // Register with CUDA', '    }\n\n    // Register with CUDA')
    .replace('std::string limit_why;\n#ifdef _WIN32\n', 'std::string limit_why;\n')
    .replace(
      'limited = sliced_pin_limit(limit, limit_why);\n#endif\n',
      'limited = sliced_pin_limit(limit, limit_why);\n'
    );
  const metricsResponse = z.object({
    result: z.object({
      functionCount: z.number(),
      cyclomaticComplexity: z.number(),
      cognitiveComplexity: z.number(),
    }),
  });
  const { body: writtenBody } = await call('measure', 'cpp', source);
  const { body: baselineBody } = await call('measure', 'cpp', withoutTry);
  const { body: withoutDirectivesBody } = await call('measure', 'cpp', withoutDirectives);
  const written = metricsResponse.parse(writtenBody).result;
  const baseline = metricsResponse.parse(baselineBody).result;
  const unguarded = metricsResponse.parse(withoutDirectivesBody).result;
  expect(written).toEqual({
    functionCount: baseline.functionCount,
    cyclomaticComplexity: baseline.cyclomaticComplexity + 1,
    cognitiveComplexity: baseline.cognitiveComplexity + 1,
  });
  expect({
    cyclomaticComplexity: written.cyclomaticComplexity,
    cognitiveComplexity: written.cognitiveComplexity,
  }).toEqual({
    cyclomaticComplexity: unguarded.cyclomaticComplexity + 2,
    cognitiveComplexity: unguarded.cognitiveComplexity + 8,
  });
});

test.concurrent.each([
  ['nlohmann-json-hedley.hpp', 'cpp'],
  ['nlohmann-json-json.hpp', 'cpp'],
  ['nlohmann-json-json_v3_10_5.hpp', 'cpp'],
  ['nlohmann-json-doctest.h', 'cpp'],
  ['fmt-base.h', 'cpp'],
  ['fmt-gtest.h', 'cpp'],
  ['sdl-SDL_endian.h', 'c'],
  ['llama-cpp-xxhash.h', 'c'],
  ['glib-gversionmacros.h.in', 'c'],
  ['sqlite-sqliteInt.h', 'c'],
] as const)(
  'analyzes compiler-detection-heavy OSS header %s within the work limit',
  { timeout: 240_000 },
  (fixture, language) =>
    withFreshWorker(async (invoke) => {
      const source = readFileSync(path.resolve(import.meta.dirname, '..', 'fixtures', 'oss', fixture), 'utf8');
      for (const operation of ['measure', 'lint', 'format']) {
        expect(await invoke(operation, language, source), operation).toMatchObject({
          status: 200,
          body: { result: expect.anything() },
        });
      }
    })
);

test('excludes #error-only #else arms when independent components exist', async () => {
  const source = readFileSync(path.resolve(import.meta.dirname, '..', 'fixtures', 'oss', 'curl-nonblock.c'), 'utf8');
  expect(await call('measure', 'c', source)).toMatchObject({
    status: 200,
    body: { result: { cognitiveComplexity: 20 } },
  });
});

test('nests code after #endif by the block it is in, not by the arm that opened the block', async () => {
  // At line 1428, `if(pollrc < 0)` is inside the `if` that each arm of lines 1414-1418 opens, but outside both arms.
  const source = readFileSync(path.resolve(import.meta.dirname, '..', 'fixtures', 'oss', 'curl-multi.c'), 'utf8');
  const withTest = await complexities('c', source);
  const withoutTest = await complexities('c', source.replace('if(pollrc < 0) {', '{'));
  expect(withTest.cognitiveComplexity - withoutTest.cognitiveComplexity).toBe(2);
}, 120_000);

test('scores one sequence for a logical chain with an operand in an #if arm', async () => {
  // At lines 425-429, `|| flush == Z_TREES` is written only in an #if arm of the `||` chain.
  const source = readFileSync(
    path.resolve(import.meta.dirname, '..', 'fixtures', 'oss', 'zstd-zstd_zlibwrapper.c'),
    'utf8'
  );
  const written = await complexities('c', source);
  const withoutOperand = await complexities('c', source.replace('        || flush == Z_TREES\n', ''));
  expect(withoutOperand).toEqual({
    cyclomaticComplexity: written.cyclomaticComplexity - 1,
    cognitiveComplexity: written.cognitiveComplexity,
  });
});

test('scores one sequence for a logical chain whose first operand is in an #if arm', async () => {
  // At lines 722-729, the `||` chain starts with an operand written only in an #ifndef arm.
  const source = readFileSync(path.resolve(import.meta.dirname, '..', 'fixtures', 'oss', 'curl-http.c'), 'utf8');
  const written = await complexities('c', source);
  const withoutOperand = await complexities(
    'c',
    source.replace('    (conn->bits.httpproxy && conn->bits.proxy_user_passwd) ||\n', '')
  );
  expect(withoutOperand).toEqual({
    cyclomaticComplexity: written.cyclomaticComplexity - 2,
    cognitiveComplexity: written.cognitiveComplexity - 1,
  });
}, 120_000);

test.each([
  { construct: 'parameter list', source: `void f(int a${', int a'.repeat(16_000)}) {}\n` },
  { construct: 'logical chain', source: `int x = a${' && a'.repeat(16_000)};\n` },
])('measures a long C $construct within the default timeout', async ({ source }) => {
  const { status } = await call('measure', 'c', source);
  expect(status).toBe(200);
});

test('measures a long chain of alternating logical operators within the default timeout', async () => {
  const chain = Array.from({ length: 1000 }, (_, i) => `a${i} && b${i}`).join(' || ');
  expect(await complexities('haskell', `f = ${chain}\n`)).toEqual({
    cyclomaticComplexity: 2000,
    cognitiveComplexity: 1999,
  });
});

test('scores one sequence for a logical chain whose operators are in separate #ifdef arms', async () => {
  // At lines 2624-2631, `ssl_ver` is followed by two `&&` operands, each in its own #ifdef arm.
  const source = readFileSync(path.resolve(import.meta.dirname, '..', 'fixtures', 'oss', 'curl-openssl.c'), 'utf8');
  const written = await complexities('c', source);
  const withSharedOperator = await complexities(
    'c',
    source.replace('  if(ssl_ver\n#ifdef SSL3_RT_HEADER', '  if(ssl_ver && (1)\n#ifdef SSL3_RT_HEADER')
  );
  expect(withSharedOperator).toEqual({
    cyclomaticComplexity: written.cyclomaticComplexity + 1,
    cognitiveComplexity: written.cognitiveComplexity,
  });
}, 120_000);

test('nests an #if between an if branch and its else at the level of the if', async () => {
  // At lines 140-145, `#if defined(HAVE_GSSAPI) || defined(USE_WINDOWS_SSPI)` wraps the `else` of an `if`.
  const source = readFileSync(path.resolve(import.meta.dirname, '..', 'fixtures', 'oss', 'curl-vauth.c'), 'utf8');
  const written = await complexities('c', source);
  const unconditional = await complexities(
    'c',
    source
      .replace('#if defined(HAVE_GSSAPI) || defined(USE_WINDOWS_SSPI)\n  else', '  else')
      .replace('    valid = TRUE;\n#endif\n', '    valid = TRUE;\n')
  );
  expect(unconditional).toEqual({
    cyclomaticComplexity: written.cyclomaticComplexity - 2,
    cognitiveComplexity: written.cognitiveComplexity - 2,
  });
});

test('nests an #if that guards an else-if link after its else at the level of the chain', async () => {
  // At lines 244-249, `#if !defined(CURL_DISABLE_DIGEST_AUTH)` guards a link of an else-if chain
  // whose preceding `else` is written before the directive.
  const source = readFileSync(path.resolve(import.meta.dirname, '..', 'fixtures', 'oss', 'curl-ldap.c'), 'utf8');
  const written = await complexities('c', source);
  const unconditional = await complexities(
    'c',
    source
      .replace('  else\n#endif\n#if !defined(CURL_DISABLE_DIGEST_AUTH)\n', '  else\n#endif\n')
      .replace('    method = LDAP_AUTH_DIGEST;\n  }\n  else\n#endif\n', '    method = LDAP_AUTH_DIGEST;\n  }\n  else\n')
  );
  // The #if scores 1 at the chain's level, and the `if` in its arm, which starts the chain where
  // no earlier link is compiled, nests one level deeper.
  expect(unconditional).toEqual({
    cyclomaticComplexity: written.cyclomaticComplexity - 1,
    cognitiveComplexity: written.cognitiveComplexity - 2,
  });
});

test('scores the logical operator in a C# #elif condition inside a method', async () => {
  const source = readFileSync(
    path.resolve(import.meta.dirname, '..', 'fixtures', 'oss', 'newtonsoft-json-DefaultSerializationBinder.cs'),
    'utf8'
  );
  const written = await complexities('csharp', source);
  const withoutOperator = await complexities('csharp', source.replace('#elif DOTNET || PORTABLE', '#elif DOTNET'));
  expect(withoutOperator).toEqual({
    cyclomaticComplexity: written.cyclomaticComplexity - 1,
    cognitiveComplexity: written.cognitiveComplexity - 1,
  });
});

test('keeps the same C++ conditional configurations when grouped definitions need separate views', async () => {
  const file = path.join(import.meta.dirname, '..', 'fixtures', 'oss', 'opencv-registry.impl.hpp');
  const { status, body } = await call('lint', 'cpp', readFileSync(file, 'utf8'));
  expect(status).toBe(200);
  expect(body).toMatchObject({
    result: expect.not.arrayContaining([
      expect.objectContaining({
        rule: 'syntax-error',
        start: { line: 42, column: 9 },
        end: { line: 43, column: 40 },
      }),
    ]),
  });
});

test('measures a file as written and flags it when its conditional directives cannot be analyzed', async () => {
  const source = '#if 1 / 0\nint f(int x) { if (x) return 1; return 0; }\n#endif\n';
  const summary = { functionCount: 1, cyclomaticComplexity: 2, cognitiveComplexity: 1, directivesIgnored: true };
  for (const operation of ['measure', 'measureSummary']) {
    expect(await call(operation, 'c', source)).toMatchObject({ status: 200, body: { result: summary } });
  }
  expect(await call('lint', 'c', source)).toMatchObject({ status: 400 });
});

test('gives no path to declarations around functions, and one to code that runs outside them', async () => {
  expect(await complexities('java', 'class A { int f(int x) { if (x > 0) return 1; return 0; } }\n')).toEqual({
    cyclomaticComplexity: 2,
    cognitiveComplexity: 1,
  });
  expect(await complexities('csharp', 'if (args.Length > 0) F();\nvoid F() { }\n')).toEqual({
    cyclomaticComplexity: 3,
    cognitiveComplexity: 1,
  });
});

test.each([
  { construct: 'declarations alone', source: '<?php\nnamespace A { class B { } }\n', cyclomaticComplexity: 0 },
  { construct: 'code in the unnamed one', source: '<?php\nnamespace { f(); g(); }\n', cyclomaticComplexity: 1 },
  { construct: 'code in two', source: '<?php\nnamespace A { f(); }\nnamespace B { g(); }\n', cyclomaticComplexity: 1 },
])('scores braced PHP namespaces with $construct', async ({ source, cyclomaticComplexity }) => {
  expect(await complexities('php', source)).toEqual({ cyclomaticComplexity, cognitiveComplexity: 0 });
});

test.each([
  {
    language: 'java',
    source:
      'class A { int f(int x) { switch (x) { case 1: case 2: return 1; case 3: return 2; default: return 0; } } }\n',
  },
  {
    language: 'c',
    source: 'int f(int x) { switch (x) { case 1: case 2: return 1; case 3: return 2; default: return 0; } }\n',
  },
  {
    language: 'php',
    source:
      '<?php\nfunction f($x) { switch ($x) { case 1: case 2: return 1; case 3: return 2; default: return 0; } }\n',
  },
])('counts stacked case labels in $language as one path', async ({ language, source }) => {
  expect(await complexities(language, source)).toEqual({ cyclomaticComplexity: 3, cognitiveComplexity: 1 });
});

test('counts a point-free Haskell method as a function, but not a local variable', async () => {
  const source = 'instance Semigroup T where\n  (<>) = union\n\nf x = y\n  where\n    y = x\n';
  const { body } = await call('measure', 'haskell', source);
  expect(body).toMatchObject({ result: { functionCount: 2, cyclomaticComplexity: 2 } });
});

test('counts a switch expression arm whose value is a keyword as a path', async () => {
  const source = 'class A { A F(int x) => x switch { 1 => this, 2 => this, _ => new A() }; }\n';
  const { body } = await call('measure', 'csharp', source);
  expect(body).toMatchObject({ result: { cyclomaticComplexity: 3 } });
});

test('keeps nested Haskell functions of several equations apart when they end together', async () => {
  const source =
    'k xs = go xs\n  where\n    go 0 = 1\n    go n = h n\n      where\n        h 1 = 1\n        h 2 = 2\n        h m = m\n';
  expect(await call('measure', 'haskell', source)).toMatchObject({
    body: {
      result: {
        cyclomaticComplexity: 6,
        functions: [{ cyclomaticComplexity: 1 }, { cyclomaticComplexity: 2 }, { cyclomaticComplexity: 3 }],
      },
    },
  });
});

test('counts the equations of one infix Haskell definition as one function', async () => {
  const { body } = await call('measure', 'haskell', 'None <+> b = b\na <+> _ = a\nx `or` y = y\n');
  expect(body).toMatchObject({ result: { functionCount: 2, cyclomaticComplexity: 3 } });
});

test('counts a Haskell type signature, but not a type annotation, as a statement', async () => {
  const source = 'f :: Int -> Int\nf = \\(x :: Int) -> x\nforeign import ccall "sin" c_sin :: Double -> Double\n';
  const { body } = await call('measure', 'haskell', source);
  expect(body).toMatchObject({ result: { ncss: 3 } });
});

test('counts a case that names whatever is left as a path', async () => {
  const source = 'fn f(x: u8) -> u8 { match x { 1 => 1, other => other } }\n';
  const { body } = await call('measure', 'rust', source);
  expect(body).toMatchObject({ result: { cyclomaticComplexity: 3 } });
});

test('continues the chain of a C++ `else if` with an attribute', async () => {
  const source =
    'void f() {\n  if (a) {}\n  else [[likely]] if (b) {}\n  else [[unlikely]] if (c) {}\n  else [[likely]] while (d) {}\n}\n';
  // Each `else` scores 1, and the loop nests in its branch.
  expect(await call('measure', 'cpp', source)).toMatchObject({
    body: { result: { cognitiveComplexity: 6, maxNestingDepth: 2 } },
  });
});

test('scores each jump of a Zig state machine to its labeled switch', async () => {
  const source = 'fn f() void {\n    s: switch (x) {\n        0 => continue :s 1,\n        else => {},\n    }\n}\n';
  expect(await call('measure', 'zig', source)).toMatchObject({ body: { result: { cognitiveComplexity: 2 } } });
});

test('counts declarations and directives that take effect as statements', async () => {
  // The forward declaration, the variable, and the two live directives.
  const source =
    'struct s;\nstruct s *p;\n#include <a.h>\n#if 0\n#define A 1\nint x;\n#endif\n#if 0\n#define B 1\n#endif\n#ifdef C\n#define D 1\n#endif\n';
  expect(await call('measure', 'c', source)).toMatchObject({ body: { result: { ncss: 4 } } });
});

test.each([
  {
    construct: 'a TypeScript import alias',
    language: 'typescript',
    source: 'import A = B.C;\nexport import D = B.D;\n',
    ncss: 2,
  },
  {
    construct: 'each case of a Go select and its communication',
    language: 'go',
    source: 'package p\n\nfunc f() {\n\tselect {\n\tcase v := <-a:\n\tcase b <- 1:\n\t}\n}\n',
    ncss: 7,
  },
  {
    construct: 'an augmented global scope and its members',
    language: 'typescript',
    source: 'declare global {\n  const x: number;\n}\n',
    ncss: 2,
  },
  {
    construct: 'a TypeScript type alias and its members',
    language: 'typescript',
    source: 'type A = B & C & ({ x: number } | { f(): void });\nlet a: B & { y: number };\n',
    ncss: 4,
  },
  {
    construct: 'the C# symbol definition of each arm and a class',
    language: 'csharp',
    source: '#if A\n#define B\n#else\n#define C\n#endif\nclass D {}\n',
    ncss: 3,
  },
  { construct: 'a Haskell fixity', language: 'haskell', source: 'infixr 5 +++\n', ncss: 1 },
  { construct: 'a C# symbol definition', language: 'csharp', source: '#define A\n#undef B\n', ncss: 1 },
  { construct: 'a C++ module and its import', language: 'cpp', source: 'module m;\nimport std;\n', ncss: 2 },
  {
    construct: 'the C++ `#include` and `#define` lines among enumerators and their enumeration',
    language: 'cpp',
    source: 'enum A {\n#define B(x) x,\n#include "b.inc"\n#undef B\n};\n',
    ncss: 3,
  },
  {
    construct: 'the live C++ directives among enumerators and their enumeration',
    language: 'cpp',
    source: '#ifndef H\nenum A {\n#include "b.inc"\n#undef B\n};\n#endif\n',
    ncss: 2,
  },
  {
    construct: 'each type of a C++ class and its named members',
    language: 'cpp',
    source: 'class A {\n  enum { Q };\n  struct B { int x; };\n  struct { int y; } z;\n};\n',
    ncss: 7,
  },
  {
    construct: 'each of two conditional functions after a shared macro',
    language: 'cpp',
    source: 'BEGIN\n#ifdef A\nint f() { return 1; }\n#else\nint g() { return 2; }\n#endif\n',
    ncss: 4,
  },
  {
    construct: 'a prototype that the parser cannot read and its definition',
    language: 'c',
    source: 'static void f(int a) CHECK(2, 0);\n\nstatic void f(int a) { g(); }\n',
    ncss: 3,
  },
  {
    construct: 'once a C# method that has a body or an attribute in one arm only',
    language: 'csharp',
    source:
      'interface A {\n  int F()\n#if B\n    => 1\n#endif\n  ;\n#if B\n  [C]\n#endif\n  [D]\n  int G() { return 2; }\n}\n',
    ncss: 5,
  },
  { construct: 'a C loop without a body', language: 'c', source: 'void f(void) { while (g()) ; }\n', ncss: 2 },
  {
    construct: 'a Zig block that runs at compile time, a deferred statement, and their contents',
    language: 'zig',
    source: 'fn f() void {\n    comptime {\n        g();\n    }\n    defer h();\n}\n',
    ncss: 4,
  },
  {
    construct: 'each conditional body of a C# method',
    language: 'csharp',
    source: 'class A {\n  int F() =>\n#if B\n    1;\n#else\n    2;\n#endif\n}\n',
    ncss: 4,
  },
  { construct: 'a deferred Go call', language: 'go', source: 'package p\n\nfunc f() { defer g() }\n', ncss: 3 },
  {
    construct: 'a Ruby modifier and the code it controls',
    language: 'ruby',
    source: 'a if (b)\nbegin\n  a\nend while b\n(a) unless b\n',
    ncss: 6,
  },
  {
    construct: 'the code in a bare Rust block',
    language: 'rust',
    source: "fn f() { { a(); } #[cfg(x)] #[cfg(y)] 'b: { c(); } #[cfg(x)] d(); #[cfg(y)] { e() } }\n",
    ncss: 5,
  },
  { construct: 'code before Ruby data', language: 'ruby', source: 'puts DATA.read\n__END__\nx\n', ncss: 1 },
])('counts only $construct as statements', async ({ language, source, ncss }) => {
  const { body } = await call('measure', language, source);
  expect(body).toMatchObject({ result: { ncss } });
});

test('measures the functions and conditions inside JSX in a JavaScript file', async () => {
  const source = `const List = ({ items, open }) => (
  <ul>
    {open && items.map((item) => (item.ok ? <li key={item.id}>{item.name}</li> : null))}
  </ul>
);
`;
  expect(await call('measure', 'javascript', source)).toMatchObject({
    body: {
      result: {
        functions: [
          // `&&`, and the conditional of the callback nested once.
          { cyclomaticComplexity: 2, cognitiveComplexity: 3 },
          { cyclomaticComplexity: 2, cognitiveComplexity: 1 },
        ],
      },
    },
  });
});

test.each(['c', 'cpp'])('scores a structured exception handler in %s like a catch clause', async (language) => {
  const source = `void f(void) {
  __try { __leave; } __except (a) { if (b) g(); }
  __try { g(); } __finally { h(); }
}
`;
  expect(await call('measure', language, source)).toMatchObject({
    body: { result: { cyclomaticComplexity: 3, cognitiveComplexity: 3, ncss: 8, maxNestingDepth: 2 } },
  });
});

test('counts a Kotlin secondary constructor with a block body as a function', async () => {
  const { body } = await call('measure', 'kotlin', 'class A {\n  constructor(x: Int) : super(x) { }\n}\n');
  expect(body).toMatchObject({ result: { functionCount: 1, cyclomaticComplexity: 1 } });
});

test('counts the equations of one Haskell definition as one function', async () => {
  const { body } = await call('measure', 'haskell', 'f 0 = 1\n-- | second clause\nf n = n\n\ng x = x\n');
  expect(body).toMatchObject({ result: { functionCount: 2, cyclomaticComplexity: 3 } });
});

test('scores each non-default Haskell guard clause as a guard', async () => {
  const { body } = await call('measure', 'haskell', 'f x\n  | x > 0 = 1\n  | x > 1 = 2\n  | otherwise = 3\n');
  expect(body).toMatchObject({ result: { cyclomaticComplexity: 3, cognitiveComplexity: 2 } });
});

test.each([
  { construct: 'a C++ rvalue reference', language: 'cpp', source: 'void f(int&& x) {}\n' },
  { construct: 'a Haskell operator section', language: 'haskell', source: 'f = foldr (&&) True\n' },
])('does not score $construct as a logical operator', async ({ language, source }) => {
  const { body } = await call('measure', language, source);
  expect(body).toMatchObject({ result: { cyclomaticComplexity: 1, cognitiveComplexity: 0 } });
});

test.each([
  { construct: 'on clause', source: 'void f() { try { g(); } on FormatException { h(); } }\n' },
  { construct: 'on clause with catch', source: 'void f() { try { g(); } on FormatException catch (e) { h(); } }\n' },
  { construct: 'catch clause', source: 'void f() { try { g(); } catch (e) { h(); } }\n' },
])('scores a Dart $construct as one exception handler', async ({ source }) => {
  const { body } = await call('measure', 'dart', source);
  expect(body).toMatchObject({ result: { cyclomaticComplexity: 2, cognitiveComplexity: 1, maxNestingDepth: 1 } });
});

test.each([
  { construct: 'catch clause', source: 'void f() { try { g(); } catch (e) { if (a) h(); } }\n' },
  { construct: 'on clause', source: 'void f() { try { g(); } on FormatException { if (a) h(); } }\n' },
])('nests the body of a Dart $construct like other handlers', async ({ source }) => {
  const { body } = await call('measure', 'dart', source);
  expect(body).toMatchObject({ result: { cognitiveComplexity: 3, maxNestingDepth: 2 } });
});

test.each([
  { language: 'haskell', source: 'f x = a > 0 && b > 0 && c > 0\n' },
  { language: 'javascript', source: 'function f() {\n  return a > 0 && b > 0 && c > 0;\n}\n' },
])(
  'scores a chain of the same logical operator between comparisons as one sequence in $language',
  async ({ language, source }) => {
    const { body } = await call('measure', language, source);
    expect(body).toMatchObject({ result: { cognitiveComplexity: 1 } });
  }
);

test.each([
  {
    construct: 'braced',
    source: 'function f() {\n  if (c) a();\n  else {\n    for (;;) {\n      if (d) b();\n    }\n  }\n}\n',
  },
  {
    construct: 'unbraced',
    source: 'function f() {\n  if (c) a();\n  else\n    for (;;) {\n      if (d) b();\n    }\n}\n',
  },
])('nests a loop in a $construct JavaScript else body', async ({ source }) => {
  const { body } = await call('measure', 'javascript', source);
  expect(body).toMatchObject({ result: { cognitiveComplexity: 7, maxNestingDepth: 3 } });
});

test.each([
  { language: 'haskell', source: 'f x = a && (b && c)\n' },
  { language: 'javascript', source: 'function f() {\n  return a && (b && c);\n}\n' },
])('continues a logical-operator sequence inside grouping parentheses in $language', async ({ language, source }) => {
  const { body } = await call('measure', language, source);
  expect(body).toMatchObject({ result: { cognitiveComplexity: 1 } });
});

test.each([
  { language: 'haskell', source: 'f = a || b && c || d\n' },
  { language: 'javascript', source: 'const f = () => a || b && c || d;\n' },
  { language: 'python', source: 'x = a or (b and c) or d\n' },
])('starts a sequence at each change of the logical operator in $language', async ({ language, source }) => {
  const { body } = await call('measure', language, source);
  expect(body).toMatchObject({ result: { cognitiveComplexity: 3 } });
});

test.each([
  {
    construct: 'an elsif',
    source: 'if a then 1 elsif b then 2 else 3 end\n',
    cognitiveComplexity: 3,
    maxNestingDepth: 1,
  },
  {
    construct: 'an if with its own end in an else',
    source: 'if a then 1 else if b then 2 else 3 end end\n',
    cognitiveComplexity: 5,
    maxNestingDepth: 2,
  },
])('nests $construct in Ruby as it is written', async ({ source, cognitiveComplexity, maxNestingDepth }) => {
  const { body } = await call('measure', 'ruby', source);
  expect(body).toMatchObject({ result: { cyclomaticComplexity: 3, cognitiveComplexity, maxNestingDepth } });
});

test.each([
  { language: 'python', source: 'v = a if b else c if d else e\n' },
  { language: 'javascript', source: 'const v = a ? b : c ? d : e;\n' },
])('nests a chained conditional expression in $language', async ({ language, source }) => {
  const { body } = await call('measure', language, source);
  expect(body).toMatchObject({ result: { cyclomaticComplexity: 3, cognitiveComplexity: 3, maxNestingDepth: 2 } });
});

test('formats whitespace between Dart concatenated strings with a comment between them', async () => {
  const { body } = await call('format', 'dart', 'var s = "a"   \n    // c\n    "b";\n');
  expect(body).toEqual({ result: 'var s = "a"\n    // c\n    "b";\n' });
});

test.each([
  { language: 'javascript', source: 'const f = (a, b) => (a ??= b);\n' },
  { language: 'kotlin', source: 'fun f(a: Int?, b: Int): Int = a ?: b\n' },
  { language: 'ruby', source: 'def f(a, b)\n  a ||= b\nend\n' },
  { language: 'csharp', source: 'class A { int F(int? a, int b) => a ?? b; }\n' },
  { language: 'php', source: '<?php\nfunction f($a, $b) { $a ??= $b; }\n' },
  { language: 'php', source: '<?php\nfunction f($a, $b) { return $a ?: $b; }\n' },
  { language: 'c', source: 'int f(int a, int b) { return a ?: b; }\n' },
  { language: 'dart', source: 'void f(int? a, int b) {\n  a ??= b;\n}\n' },
])('scores a fallback value in $language as a path that reads straight through', async ({ language, source }) => {
  const { body } = await call('measure', language, source);
  expect(body).toMatchObject({ result: { functions: [{ cyclomaticComplexity: 2, cognitiveComplexity: 0 }] } });
});

test.each([
  { language: 'python', source: 'def f(xs):\n    return [x for x in xs if x]\n' },
  { language: 'haskell', source: 'f xs = [x | x <- xs, x > 0]\n' },
  {
    language: 'csharp',
    source: 'class A { int[] F(int[] xs) => (from x in xs where x > 0 select x).ToArray(); }\n',
  },
])('scores no branch for the declarative clauses of a $language comprehension', async ({ language, source }) => {
  const { body } = await call('measure', language, source);
  expect(body).toMatchObject({
    result: { functions: [{ cyclomaticComplexity: 1, cognitiveComplexity: 0, maxNestingDepth: 0 }] },
  });
});

test('counts a PHP property hook with a body as a function', async () => {
  const { body } = await call('measure', 'php', '<?php class A { public int $x { get => 1; } }\n');
  expect(body).toMatchObject({ result: { functionCount: 1, cyclomaticComplexity: 1 } });
});

test('does not score the fallback of a Ruby case as an else branch', async () => {
  const { body } = await call('measure', 'ruby', 'def f(x)\n  case x\n  when 1\n    1\n  else\n    2\n  end\nend\n');
  expect(body).toMatchObject({ result: { cyclomaticComplexity: 3, cognitiveComplexity: 1 } });
});

test('measures Haskell', async () => {
  const source = `-- comment
f :: Int -> Int
f x = if x > 0 && x < 10 then 1 else if x < 0 then 2 else 3
`;
  const { body } = await call('measure', 'haskell', source);
  expect(body).toMatchObject({
    result: {
      lines: { total: 3, code: 2, comment: 1, blank: 0 },
      functionCount: 1,
      cyclomaticComplexity: 4,
      cognitiveComplexity: 4,
      maxNestingDepth: 1,
    },
  });
});

// Only the non-wildcard arm adds a path besides the function.
test.each([
  { language: 'rust', source: 'fn f(x: i32) -> i32 { match x { 1 => 1, _ => 0 } }\n' },
  {
    language: 'python',
    source: 'def f(x):\n    match x:\n        case 1:\n            pass\n        case _:\n            pass\n',
  },
  { language: 'haskell', source: 'f x = case x of\n  1 -> 1\n  _ -> 0\n' },
])('does not count a wildcard case as a path in $language', async ({ language, source }) => {
  const { body } = await call('measure', language, source);
  expect(body).toMatchObject({ result: { functions: [{ cyclomaticComplexity: 2 }] } });
});

test.each([
  { construct: 'switch case', source: 'int f(int x) { switch (x) { case 1 || 2: return 1; } return 0; }\n' },
  { construct: 'if-case', source: 'int f(int x) { if (x case 1 || 2) { return 1; } return 0; }\n' },
  {
    construct: 'record pattern',
    source: 'int f((int, int) x) { switch (x) { case (1 || 2, 3): return 1; } return 0; }\n',
  },
  { construct: 'list pattern', source: 'int f(List<int> x) { switch (x) { case [1 || 2]: return 1; } return 0; }\n' },
])('does not score a Dart or-pattern in a $construct as a logical operator', async ({ source }) => {
  const { body } = await call('measure', 'dart', source);
  expect(body).toMatchObject({ result: { cyclomaticComplexity: 2, cognitiveComplexity: 1 } });
});

test('does not score a Dart or-pattern in a declaration pattern as a logical operator', async () => {
  const { body } = await call('measure', 'dart', 'void f(int x) {\n  var (int y || int y) = x;\n}\n');
  expect(body).toMatchObject({ result: { cyclomaticComplexity: 1, cognitiveComplexity: 0 } });
});

test('does not count a C# discard case as a path when a comment precedes its pattern', async () => {
  const { body } = await call(
    'measure',
    'csharp',
    'class A { int F(int x) { return x switch { 1 => 1, /*c*/ _ => 2 }; } }\n'
  );
  expect(body).toMatchObject({ result: { cyclomaticComplexity: 2 } });
});

test.each([
  { construct: 'parenthesized', label: '(_)' },
  { construct: 'commented and parenthesized', label: '(\n            # anything else\n            _\n        )' },
])('does not count a $construct Python wildcard case as a path', async ({ label }) => {
  const source = `def f(x):\n    match x:\n        case 1:\n            pass\n        case ${label}:\n            pass\n`;
  const { body } = await call('measure', 'python', source);
  expect(body).toMatchObject({ result: { cyclomaticComplexity: 3 } });
});

test.each([
  { construct: 'one-element sequence', pattern: '_,' },
  { construct: 'class', pattern: 'A()' },
])('counts a Python $construct case as a path', async ({ pattern }) => {
  const source = `def f(x):\n    match x:\n        case 1:\n            pass\n        case ${pattern}:\n            pass\n`;
  const { body } = await call('measure', 'python', source);
  expect(body).toMatchObject({ result: { cyclomaticComplexity: 4 } });
});

test('counts a Java case labeled with a constant named otherwise as a path', async () => {
  const { body } = await call(
    'measure',
    'java',
    'class A { int f(int x) { switch (x) { case otherwise: return 1; default: return 2; } } }\n'
  );
  expect(body).toMatchObject({ result: { cyclomaticComplexity: 2 } });
});

test('counts a JavaScript case labeled with the identifier _ as a path', async () => {
  const { body } = await call('measure', 'javascript', 'switch (x) {\n  case _:\n    f();\n}\n');
  expect(body).toMatchObject({ result: { cyclomaticComplexity: 2 } });
});

test('counts a Ruby lambda once through its block', async () => {
  const { body } = await call('measure', 'ruby', 'f = ->(x) { x }\n');
  expect(body).toMatchObject({ result: { functionCount: 1, cyclomaticComplexity: 2 } });
});

test.each([
  {
    construct: 'C# conditional method signature',
    language: 'csharp',
    source:
      'abstract class A {\n#if FEATURE\n  abstract int F(int x)\n#else\n  abstract int F(double x)\n#endif\n;\n}\n',
  },
  {
    construct: 'C# auto-property and abstract method',
    language: 'csharp',
    source: 'abstract class A { public int X { get; set; } abstract int G(); }\n',
  },
  {
    construct: 'C# auto-property with an initializer',
    language: 'csharp',
    source: 'class A { int Q { get; set; } = 2; }\n',
  },
  {
    construct: 'PHP interface property hook',
    language: 'php',
    source: '<?php interface I { public int $x { get; } }\n',
  },
  {
    construct: 'Kotlin delegating secondary constructor',
    language: 'kotlin',
    source: 'class A(val x: Int) { constructor() : this(1) }\n',
  },
  { construct: 'Kotlin interface function', language: 'kotlin', source: 'interface A {\n  fun g(): Int\n}\n' },
])('does not count a bodiless $construct as a function', async ({ language, source }) => {
  const { body } = await call('measure', language, source);
  expect(body).toMatchObject({ result: { functionCount: 0, cyclomaticComplexity: 0 } });
});

// Complexity metrics are omitted.
test.each([
  {
    language: 'css',
    source: '/* comment */\na {\n  color: red;\n}\n',
    lines: { total: 4, code: 3, comment: 1, blank: 0 },
  },
  {
    language: 'scss',
    source: '// comment\n$a: "//";\n\n@include b($a) {\n  /* c */ color: red;\n}\n',
    lines: { total: 6, code: 4, comment: 1, blank: 1 },
  },
  {
    language: 'less',
    source: '// comment\n.a() when (@b) {\n  .c(~"//");\n}\n',
    lines: { total: 4, code: 3, comment: 1, blank: 0 },
  },
  {
    language: 'html',
    source: '<!-- comment -->\n<p>\n  hi\n</p>\n',
    lines: { total: 4, code: 3, comment: 1, blank: 0 },
  },
  {
    language: 'jsp',
    source: '<%-- comment --%>\n<p>\n  <%= x %>\n</p>\n',
    lines: { total: 4, code: 3, comment: 1, blank: 0 },
  },
  { language: 'text', source: 'hello\n\nworld\n', lines: { total: 3, code: 2, comment: 0, blank: 1 } },
])('measures only lines of $language', async ({ language, lines, source }) => {
  const { body } = await call('measure', language, source);
  expect(body).toEqual({ result: { lines } });
});

test('reports syntax errors and trailing whitespace outside literals', async () => {
  const source = 'const a = `x  \ny`;  \nconst b = ;\n';
  const { body } = await call('lint', 'javascript', source);
  expect(body).toEqual({
    result: [
      {
        rule: 'trailing-whitespace',
        severity: 'warning',
        message: 'Trailing whitespace',
        start: { line: 2, column: 4 },
        end: { line: 2, column: 6 },
      },
      {
        rule: 'syntax-error',
        severity: 'error',
        message: 'Missing identifier',
        start: { line: 3, column: 10 },
        end: { line: 3, column: 10 },
      },
    ],
  });
});

test('does not report CRLF line endings as trailing whitespace', async () => {
  const { body } = await call('lint', 'text', 'a\r\nb \r\n');
  expect(body).toEqual({
    result: [
      {
        rule: 'trailing-whitespace',
        severity: 'warning',
        message: 'Trailing whitespace',
        start: { line: 2, column: 2 },
        end: { line: 2, column: 3 },
      },
    ],
  });
});

test('counts columns in UTF-16 code units', async () => {
  const { body } = await call('lint', 'text', 'é😀 \n');
  expect(body).toEqual({
    result: [
      {
        rule: 'trailing-whitespace',
        severity: 'warning',
        message: 'Trailing whitespace',
        start: { line: 1, column: 4 },
        end: { line: 1, column: 5 },
      },
    ],
  });
});

test('trims whitespace after a self-closing HTML pre', async () => {
  const { body } = await call('format', 'html', '<pre/>  \n\n');
  expect(body).toEqual({ result: '<pre/>\n' });
});

test('trims line-end whitespace inside multi-line HTML text', async () => {
  const { body } = await call('format', 'html', '<p>\nHello   \nworld\n</p>\n');
  expect(body).toEqual({ result: '<p>\n  Hello\n  world\n</p>\n' });
});

test("keeps an unclosed HTML pre's trailing whitespace but trims the whitespace after its closed parent", async () => {
  const { body } = await call('format', 'html', '<div><pre>x  \n</div>  \n\n');
  expect(body).toEqual({ result: '<div><pre>x  \n</div>\n' });
});

test.each([
  { construct: 'HTML script body', language: 'html', source: '<script>\nvar s = "a  \nb";\n</script>\n' },
  { construct: 'HTML pre text', language: 'html', source: '<pre>\nhello   \n</pre>\n' },
  { construct: 'HTML pre element without an end tag', language: 'html', source: '<pre>x  \n' },
  {
    construct: 'HTML textarea element without an end tag or a final newline',
    language: 'html',
    source: '<textarea>x  ',
  },
  { construct: 'HTML attribute value', language: 'html', source: '<a title="a  \nb">x</a>\n' },
  { construct: 'JSP scriptlet', language: 'jsp', source: '<%\nString s = "a  \nb";\n%>\n' },
  { construct: 'PHP template text', language: 'php', source: '<p>\nhello   \n</p>\n' },
  { construct: 'PHP template text at the end of the file', language: 'php', source: '<?php echo 1; ?>\n<pre>x  ' },
  { construct: 'PHP template whitespace after a closing tag', language: 'php', source: '<?php echo 1; ?>\t\ny\n' },
  { construct: 'PHP template whitespace before the opening tag', language: 'php', source: '  \n<?php echo 1; ?>\n' },
  { construct: 'PHP file of template text only', language: 'php', source: '   \n<p>x  \n' },
  { construct: 'JSP template text at the end of the file', language: 'jsp', source: '<% int a = 1; %>\n<pre>x  ' },
])('keeps whitespace inside a $construct', async ({ language, source }) => {
  expect(await call('lint', language, source)).toEqual({ status: 200, body: { result: [] } });
  expect(await call('format', language, source)).toEqual({ status: 200, body: { result: source } });
});

test('accepts a negative integer constant in Rust type arguments', async () => {
  const source = readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss/time-utc_offset.rs'), 'utf8');
  expect(await call('format', 'rust', source)).toMatchObject({
    body: { result: expect.stringContaining('ri8<-25, 25>') },
  });
});

test('keeps the two stars of Zig array repetition together', async () => {
  const source = readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss/zig-encoder.zig'), 'utf8');
  expect(await call('format', 'zig', source)).toMatchObject({
    body: { result: expect.stringContaining('.{.none} ** 3') },
  });
});

test('formats trailing whitespace between the parts of a Dart string concatenation', async () => {
  const { body } = await call('format', 'dart', 'var s = "a"   \n    "b";\n');
  expect(body).toEqual({ result: 'var s = "a"\n    "b";\n' });
});

test.each([
  { language: 'haskell', source: 's = [r|\nhello   \nworld|]\n' },
  { language: 'kotlin', source: 'val s = """a  \nb"""\n' },
  { language: 'php', source: '<?php\n$s = <<<EOT\n  a  \nEOT;\n' },
  { language: 'ruby', source: 'x = <<~EOS\n  a  \nEOS\n' },
  {
    language: 'csharp',
    source: '#if DEBUG\nvar s = "debug";\n#else\nvar s = @"release  \ntext";\n#endif\n',
  },
  { language: 'csharp', source: 'var s = """\n    a  \n    """;\n' },
  { language: 'rust', source: 'fn f() {\n    let s = r"a  \nb";\n}\n' },
])('keeps trailing whitespace inside a $language multi-line literal', async ({ language, source }) => {
  const { body } = await call('format', language, source);
  expect(body).toEqual({ result: source });
});

test.each(['s = <<~EOS\n  abc   \n', 's = <<~EOS\n  abc'])('rejects an unterminated Ruby heredoc', async (source) => {
  expect(await call('lint', 'ruby', source)).toMatchObject({
    status: 200,
    body: { result: [{ rule: 'syntax-error' }] },
  });
  expect(await call('format', 'ruby', source)).toEqual({
    status: 400,
    body: { error: 'Cannot format code with syntax errors' },
  });
});

test('preserves Ruby __END__ data through the end of the file', async () => {
  const source = 'puts DATA.read\n__END__\ndata line  \r\nmore\n\n';
  expect(await call('lint', 'ruby', source)).toEqual({ status: 200, body: { result: [] } });
  expect(await call('format', 'ruby', source)).toEqual({ status: 200, body: { result: source } });
});

test.each([
  { construct: 'string', source: 'x = "a\\  \nb"\n' },
  { construct: 'heredoc', source: 'x = <<~EOS\n  a\\  \nEOS\n' },
  { construct: 'regex', source: 's = /a\\ \nb/\n' },
  { construct: 'subshell', source: 's = `a\\ \nb`\n' },
])('keeps an escaped space at a line end in a Ruby $construct', async ({ source }) => {
  expect(await call('lint', 'ruby', source)).toEqual({ status: 200, body: { result: [] } });
  expect(await call('format', 'ruby', source)).toEqual({ status: 200, body: { result: source } });
});

test.each([
  {
    construct: 'Rust raw string with leading whitespace',
    language: 'rust',
    source: 'fn f() {\n    let s = r#"  \r\nbb"#;\n}\n',
  },
  { construct: 'whitespace-only PHP heredoc body', language: 'php', source: '<?php\n$s = <<<EOT\n  \nEOT;\n' },
])('keeps the value bytes of a $construct that no child node covers', async ({ language, source }) => {
  expect(await call('lint', language, source)).toEqual({ status: 200, body: { result: [] } });
  expect(await call('format', language, source)).toEqual({ status: 200, body: { result: source } });
});

test('keeps trailing whitespace that ends a multi-line literal', async () => {
  const source = 'const a =\n    \\\\hello  \n    \\\\world  \n;\n';
  const { body } = await call('format', 'zig', source);
  expect(body).toEqual({ result: source });
});

test('formats trailing whitespace and blank lines, keeping them inside literals', async () => {
  const source = 's = """a  \nb"""  \r\nt = 1\t\n\n\n';
  const { body } = await call('format', 'python', source);
  expect(body).toEqual({ result: 's = """a  \nb"""\nt = 1\n' });
});

test.each([
  { construct: 'property with a type', source: 'class A { val a: Int = 1 }\n' },
  { construct: 'property without a type', source: 'class A { val x = 1 }\n' },
  { construct: 'initializer', source: 'class A { init { } }\n' },
  { construct: 'companion object with a member', source: 'class A { companion object { fun f() = 1 } }\n' },
  { construct: 'nested object with a member', source: 'class A { object B { val x = 1 } }\n' },
])('formats a Kotlin one-line class body with a $construct that lint reports as clean', async ({ source }) => {
  expect(await call('lint', 'kotlin', source)).toEqual({ status: 200, body: { result: [] } });
  expect(await call('format', 'kotlin', source)).toEqual({ status: 200, body: { result: source } });
});

test('trims trailing whitespace inside Haskell comments', async () => {
  expect(await call('format', 'haskell', '-- comment   \nf = 1\n')).toEqual({
    status: 200,
    body: { result: '-- comment\nf = 1\n' },
  });
});

test('keeps code unchanged when formatting would introduce a syntax error', async () => {
  expect(await call('lint', 'ruby', 'f &')).toEqual({ status: 200, body: { result: [] } });
  expect(await call('format', 'ruby', 'f &')).toEqual({ status: 200, body: { result: 'f &' } });
});

test('refuses to format code with syntax errors', async () => {
  expect(await call('format', 'python', 'def f(:\n')).toEqual({
    status: 400,
    body: { error: 'Cannot format code with syntax errors' },
  });
});

test.each([
  {
    language: 'typescript',
    source: 'const x: number = 1;',
    tree: '(program (lexical_declaration (variable_declarator name: (identifier) type: (type_annotation (predefined_type)) value: (number))))',
  },
  {
    language: 'python',
    source: 'def f():\n    return 1\n',
    tree: '(module (function_definition name: (identifier) parameters: (parameters) body: (block (return_statement (integer)))))',
  },
  {
    language: 'tsx',
    source: 'const x = <div />;',
    tree: '(program (lexical_declaration (variable_declarator name: (identifier) value: (jsx_self_closing_element name: (identifier)))))',
  },
])('parses $language inside workerd', async ({ language, source, tree }) => {
  const { body } = await call('syntaxTree', language, source);
  expect(body).toEqual({ result: tree });
});

test('handles deeply nested code without breaking later calls', async () => {
  const source = `let x = ${'['.repeat(20_000)}${']'.repeat(20_000)};\n`;
  for (const operation of ['measure', 'lint', 'format']) {
    const { status } = await call(operation, 'javascript', source);
    expect(status).toBe(200);
  }
  const { body } = await call('measure', 'text', 'ok\n');
  expect(body).toEqual({ result: { lines: { total: 1, code: 1, comment: 0, blank: 0 } } });
});

test('measures deeply chained conditional macro expressions', { timeout: 30_000 }, async () => {
  const terms = '1+'.repeat(899) + '1';
  const deepLines = ['#ifdef C0', `#define M0 (${terms})`, '#endif'];
  for (let i = 1; i < 10; i += 1) {
    deepLines.push(`#ifdef C${i}`, `#define M${i} (M${i - 1}+${terms})`, '#endif');
  }
  deepLines.push('#if M9 > 0', 'int f() { return 1; }', '#endif');
  expect(await call('measure', 'c', `${deepLines.join('\n')}\n`)).toMatchObject({
    status: 200,
    body: { result: { functionCount: 1 } },
  });
});

test('measures exponential conditional macro expansion', { timeout: 30_000 }, async () => {
  const dagLines = ['#ifdef C0', '#define M0 1', '#endif'];
  for (let i = 1; i <= 25; i += 1) {
    dagLines.push(`#ifdef C${i}`, `#define M${i} (M${i - 1}+M${i - 1})`, '#endif');
  }
  dagLines.push('#if M25 > 0', 'int f() { return 1; }', '#endif');
  expect(await call('measure', 'c', `${dagLines.join('\n')}\n`)).toMatchObject({
    status: 200,
    body: { result: { functionCount: 1 } },
  });
});

test('handles 8000 #elif arms', { timeout: 30_000 }, async () => {
  await checkMacroRecovery([
    '#if defined(X0)',
    ...Array.from({ length: 8000 }, (_, i) => `#elif defined(X${i + 1})`),
    'int x;',
    '#endif\n',
  ]);
});

test('handles 8000 conditional definitions of one macro', { timeout: 30_000 }, async () => {
  await checkMacroRecovery([
    ...Array.from({ length: 8000 }, (_, i) => `#if defined(X${i})\n#define M 1\n#endif`),
    '#if M',
    'int x;',
    '#endif\n',
  ]);
});

test('handles 10000 nested conditions around #error', { timeout: 30_000 }, async () => {
  await checkMacroRecovery([
    ...Array.from({ length: 10_000 }, (_, i) => `#if defined(X${i})`),
    '#error boom',
    '#endif\n'.repeat(10_000),
  ]);
});

test.each(['value', 'defined'])('handles a chain of 8000 macro %s tests', { timeout: 30_000 }, async (mode) => {
  const condition = (i: number): string => (mode === 'defined' ? `defined(M${i})` : `M${i}`);
  await checkMacroRecovery([
    '#ifdef X0\n#define M0 1\n#endif',
    ...Array.from({ length: 8000 }, (_, i) => `#if ${condition(i)}\n#define M${i + 1} 1\n#endif`),
    `#if ${condition(8000)}\nint x;\n#endif\n`,
  ]);
});

async function checkMacroRecovery(lines: string[]): Promise<void> {
  expect(await call('measure', 'c', lines.join('\n'))).toMatchObject({ status: 200 });
  expect(await call('measure', 'c', '#ifdef A\nint f() { return 0; }\n#endif\n')).toMatchObject({
    status: 200,
    body: { result: { functionCount: 1 } },
  });
}

test('rejects an unsupported language', async () => {
  expect(await call('measure', 'cobol', '')).toEqual({
    status: 400,
    body: { error: 'Unsupported language: cobol' },
  });
});

test.each([
  {
    language: 'typescript',
    source: 'import{a as b,c}from "m";export{b,c};const{x:y}=c?b:a;',
    formatted: 'import { a as b, c } from "m";\nexport { b, c };\nconst { x: y } = c ? b : a;\n',
  },
  {
    language: 'php',
    source: '<?php\n$x=1; /* Legacy input --@phpstan-ignore-next-line */ $y=2;\necho $missing;\n',
    formatted: '<?php\n$x = 1; /* Legacy input --@phpstan-ignore-next-line */ $y = 2;\necho $missing;\n',
  },
  {
    language: 'javascript',
    source: 'function f(){prepare(); /* PHP emits @phpstan-ignore-next-line */ finish();}',
    formatted: 'function f() {\n  prepare();\n  /* PHP emits @phpstan-ignore-next-line */ finish();\n}\n',
  },
  {
    language: 'typescript',
    source: '/*\n * @ts-expect-error */\n// Deliberately ill-typed fixture.\n\nfunction f(){const x:number="bad";}\n',
    formatted:
      '/*\n * @ts-expect-error */\n// Deliberately ill-typed fixture.\n\nfunction f(){const x:number="bad";}\n',
  },
  {
    language: 'tsx',
    source: 'function f(x:number,y:number){if(x>y){return <b>😀  \r\n text</b>;}return x+y;}',
    formatted:
      'function f(x: number, y: number) {\n  if (x > y) {\n    return <b>😀 text</b>;\n  }\n  return x + y;\n}\n',
  },
  {
    language: 'csharp',
    source: '#define DEBUG\nclass C{void Run(){Log();}}',
    formatted: '#define DEBUG\nclass C\n{\n    void Run()\n    {\n        Log();\n    }\n}\n',
  },
  {
    language: 'rust',
    source: 'fn f(x:i32){if x>0{emit!(a+b, "x  ");}}',
    formatted: 'fn f(x: i32) {\n    if x > 0 {\n        emit!(a+b, "x  ");\n    }\n}\n',
  },
  {
    language: 'python',
    source: 'def f(x=1,y=2):\n    return f"{x+y = }",x+y\n',
    formatted: 'def f(x=1, y=2):\n    return f"{x+y = }", x + y\n',
  },
])(
  'formats $language idempotently while preserving embedded values and syntax',
  async ({ language, source, formatted }) => {
    expect(await call('format', language, source)).toEqual({ status: 200, body: { result: formatted } });
    expect(await call('format', language, formatted)).toEqual({ status: 200, body: { result: formatted } });
    expect(await call('syntaxTree', language, formatted)).toEqual(await call('syntaxTree', language, source));
  }
);

test('locates JavaScript problems in source order with their severity and kind of fix', async () => {
  const source =
    'const o = { emoji: "😀", id: 1, "id": 2 };\nfunction f(ok) {\n  if (!!ok) return;\n  return new Set([...o]);\n  f();\n}\nif (!o in f) f();\n';
  expect(await call('lint', 'javascript', source, { rules: { 'no-unreachable': 'error' } })).toEqual({
    status: 200,
    body: {
      result: [
        {
          rule: 'no-dupe-keys',
          severity: 'warning',
          message: expect.any(String),
          start: { line: 1, column: 33 },
          end: { line: 1, column: 37 },
        },
        {
          rule: 'no-extra-boolean-cast',
          severity: 'warning',
          message: expect.any(String),
          start: { line: 3, column: 7 },
          end: { line: 3, column: 11 },
          fix: 'safe',
        },
        {
          rule: 'unicorn/no-useless-spread',
          severity: 'warning',
          message: expect.any(String),
          start: { line: 4, column: 18 },
          end: { line: 4, column: 24 },
          fix: 'safe',
        },
        {
          rule: 'no-unreachable',
          severity: 'error',
          message: expect.any(String),
          start: { line: 5, column: 3 },
          end: { line: 5, column: 7 },
        },
        {
          rule: 'no-unsafe-negation',
          severity: 'warning',
          message: expect.any(String),
          start: { line: 7, column: 5 },
          end: { line: 7, column: 7 },
          fix: 'unsafe',
        },
      ],
    },
  });
});

test('reports a missing quote after a multibyte property name', async () => {
  expect(await call('lint', 'javascript', "x['é\n]")).toMatchObject({
    status: 200,
    body: { result: [{ rule: 'syntax-error' }] },
  });
});

test.each(['javascript', 'typescript', 'tsx'])(
  'checks top-level bindings in %s when the caller selects module mode',
  async (language) => {
    const shared = 'let value;\nconsume(value);\n';
    const source = 'const unused = 1;\n' + shared;
    const options = { sourceType: 'module' };
    expect(await call('lint', language, source)).toMatchObject({ body: { result: [] } });
    expect(await call('lint', language, source, options)).toMatchObject({
      body: {
        result: [
          { rule: 'no-unused-vars', severity: 'warning', start: { line: 1, column: 7 }, fix: 'unsafe' },
          { rule: 'no-unassigned-vars', start: { line: 2, column: 5 } },
        ],
      },
    });
    expect(await call('fix', language, source, options)).toMatchObject({ body: { result: source } });
    expect(await call('fix', language, source, { ...options, unsafe: true })).toMatchObject({
      body: { result: shared },
    });
  }
);

test('rejects an object as the source type before an unsafe fix can remove a shared name', async () => {
  // oxlint-disable-next-line unicorn/no-null -- JSON null is the payload Serde accepts for a tagged unit variant.
  const options = { sourceType: { module: null }, unsafe: true };
  expect(await call('fix', 'javascript', 'const shared = 1;', options)).toMatchObject({ status: 400 });
});

test('applies safe fixes, and unsafe ones only on request', async () => {
  const source = `import { a, b } from 'x';
let text = \`\${a}\`;
if (!!(!!text)) f({ ...{ a }, ...(text || {}) });
if (!text in a) f(/^x/.test(text)); // eslint-disable-line no-unsafe-negation
try { f(); } catch (e) {}
try { f(); } catch ({ message, code }) { f(code); }
`;
  const safe = `import { a, b } from 'x';
let text = \`\${a}\`;
if (text) f({ a, ...text });
if (!text in a) f(/^x/.test(text)); // eslint-disable-line no-unsafe-negation
try { f(); } catch (e) {}
try { f(); } catch ({ message, code }) { f(code); }
`;
  expect(await call('fix', 'javascript', source)).toEqual({ status: 200, body: { result: safe } });
  const unsafe = safe
    .replace('{ a, b }', '{ a }')
    .replace('/^x/.test(text)', "text.startsWith('x')")
    .replace('catch (e)', 'catch');
  expect(await call('fix', 'javascript', source, { unsafe: true })).toEqual({ status: 200, body: { result: unsafe } });
  const options = { rules: { 'no-extra-boolean-cast': 'off', 'unicorn/no-useless-fallback-in-spread': 'off' } };
  expect(await call('fix', 'javascript', source, options)).toEqual({
    status: 200,
    body: { result: source.replace('...{ a }', 'a') },
  });
});

test('honors disable comments for their lines, ranges, and rules', async () => {
  const source = `eval(1); // eslint-disable-line no-eval
// oxlint-disable-next-line no-debugger -- wanted
debugger; eval(2);
/* eslint-disable @typescript-eslint/no-this-alias, no-eval */
eval(3); debugger;
/* eslint-enable no-eval */
eval(4);
/* eslint-disable */
eval(5); debugger;
/* eslint-enable no-eval */
eval(6); debugger;
/* eslint-disable */
eval(7);
`;
  const { body } = await call('lint', 'javascript', source);
  expect(body).toMatchObject({
    result: [
      { rule: 'no-eval', start: { line: 3 } },
      { rule: 'no-debugger', start: { line: 5, column: 10 }, end: { line: 5, column: 19 } },
      { rule: 'no-eval', start: { line: 7 } },
      { rule: 'no-eval', start: { line: 11 } },
    ],
  });
});

// Scanning the whole line for each comment would take minutes.
test('honors disable comments that share one long line in linear time', async () => {
  const source = `${'/* eslint-disable-next-line */ '.repeat(80_000)}\ndebugger;\ndebugger;\n`;
  const { body } = await call('lint', 'javascript', source);
  expect(body).toMatchObject({
    result: [{ rule: 'trailing-whitespace' }, { rule: 'no-debugger', start: { line: 3 } }],
  });
}, 60_000);

test('rejects an unknown rule', async () => {
  expect(await call('lint', 'javascript', '', { rules: { 'no-such-rule': 'off' } })).toEqual({
    status: 400,
    body: { error: 'Unknown rule: no-such-rule' },
  });
});

// Idioms that other linters report although they are written on purpose.
test.each([
  ['javascript', 'ok && run(); ok ? run() : undefined; expect(ok).to.be.true;'],
  ['javascript', 'const { password, ...user } = row; send(user); export {};'],
  ['javascript', 'app.use((err, req, res, next) => { res.end(); });'],
  ['javascript', String.raw`const isNaN = (x) => x !== x; isNaN(/[\x00-\x1f\-\/]/);`],
  ['javascript', 'for (const listener of [...listeners]) listener();'],
  ['javascript', 'const rows = new Array(size); fill(rows); schema({ if: a, then: b });'],
  ['javascript', 'function f() { const self = this; g(function () { self.h(); }); } f();'],
  [
    'javascript',
    "import { h } from 'preact'; /** @jsx create */ import { create } from 'x'; export default () => <p />;",
  ],
  ['typescript', 'function f(rows: Row | Row[]) { rows = rows as Row[]; return rows; } f(1);'],
  ['typescript', 'class A extends B { override run(input: string) {} } new A().go();'],
  [
    'typescript',
    'export class C { constructor(private x: number) { on(() => { this.x = x; }); } read() { return this.x; } }',
  ],
  ['typescript', 'export class C { set #v(value: number) { save(value); } f() { this.#v = 1; } }'],
  ['javascript', 'for (const key in style) style[key]; /** @type {string} */ this.name; !function () {}();'],
  ['javascript', 'var undefined; export const f = (x) => { x = /** @type {Row} */ (x); return x === undefined; };'],
  ['javascript', 'export const f = (rows) => g([...new Stream([]).map(h)], [...rows.map(h)]);'],
  ['typescript', 'export declare class Store { #private; get(): string }'],
  [
    'javascript',
    'try { f(); } catch (error) { error = wrap(error); throw error; } const a = b * 0; f({ then() {} }, a);',
  ],
  ['javascript', 'var state; const colors = {}; function paint() { state.draw(); }'],
  ['typescript', 'import type { A } from "a"; interface B { a: A } export type C = B; export {};'],
  [
    'typescript',
    'interface A { a: 1 } export default class B { #private; constructor(a: A); } export function f(): A; export {};',
  ],
  ['typescript', 'export declare enum Target { ESNext = "esnext", Latest = "esnext" }'],
  ['typescript', 'let count!: number; export const total = () => count;'],
  ['typescript', 'export interface Calls { f(...arguments): void } if ("_DEV_") g("_DEV_" === true);'],
  ['javascript', 'export const count = (rows) => f(...(rows || [])?.filter(Boolean));'],
  ['javascript', 'if (next()) f(1); else if (next()) f(2);'],
  ['tsx', 'export const List = () => { let list; f(() => list); return <ul ref={list} />; };'],
])('accepts deliberate %s: %s', async (language, source) => {
  expect(await call('lint', language, source)).toEqual({ status: 200, body: { result: [] } });
});

test.each([
  ['typescript', 'angular-event_emitter.ts', 'typescript/no-misused-new'],
  ['typescript', 'angular-inline-template.ts', 'no-useless-escape'],
  ['typescript', 'angular-location.ts', 'typescript/no-this-alias'],
  ['typescript', 'angular-location.ts', 'no-unused-vars at 64:'],
  ['javascript', 'angularjs-Angular.js', 'no-unused-vars at 1336:'],
  ['typescript', 'babel-asyncIterator.ts', 'no-class-assign'],
  ['typescript', 'eslint-index.d.ts', 'no-unused-vars at 114:'],
  ['typescript', 'supabase-advanced_rpc.ts', 'no-unassigned-vars at 65:'],
  ['typescript', 'supabase-parser.ts', 'no-unused-vars at 40:'],
  ['typescript', 'babel-exponentiation-operator.ts', 'no-unused-vars'],
  ['typescript', 'babel-setPrototypeOf.ts', 'oxc/only-used-in-recursion'],
  ['typescript', 'babel-setPrototypeOf.ts', 'no-func-assign'],
  ['javascript', 'babel-toPrimitive.js', 'oxc/bad-comparison-sequence'],
  ['typescript', 'better-auth-nativewind-env.d.ts', 'unicorn/no-empty-file'],
  ['typescript', 'better-auth-routes.ts', 'no-unsafe-optional-chaining'],
  ['typescript', 'better-auth-vite-env.d.ts', 'no-unused-vars'],
  ['javascript', 'codemirror5-methods.js', 'no-cond-assign'],
  ['javascript', 'core-js-pure-typed-array-from.js', 'unicorn/no-empty-file'],
  ['javascript', 'core-js-replace-all.js', 'oxc/bad-replace-all-arg'],
  ['javascript', 'core-js-replace-all.js', 'no-shadow-restricted-names'],
  ['javascript', 'core-js-to-fixed.js', 'oxc/number-arg-out-of-range at 74:'],
  ['javascript', 'd3-array-sum.js', 'no-cond-assign'],
  ['typescript', 'angular-testing-backend.ts', 'no-unused-private-class-members at 37:'],
  ['typescript', 'vscode-editorWindowAgentFeedback.contribution.ts', 'no-unused-private-class-members at 63:'],
  ['typescript', 'jchat-image-viewer.component.ts', 'no-unused-private-class-members at 40:'],
  ['typescript', 'definitely-typed-clipRectangle.d.ts', 'no-unused-private-class-members'],
  ['typescript', 'drizzle-session.ts', 'no-unused-vars at 37:'],
  ['typescript', 'excalidraw-mermaidAutoFix.ts', 'typescript/no-non-null-asserted-optional-chain'],
  ['typescript', 'fastify-reply.ts', 'no-constant-condition at 167:'],
  ['typescript', 'hono-body-limit.ts', 'unicorn/no-invalid-fetch-options'],
  ['javascript', 'jquery-color.js', 'no-useless-escape'],
  ['javascript', 'jquery-selector.js', 'no-constant-binary-expression'],
  ['tsx', 'material-ui-Step.tsx', 'no-unused-expressions at 5:'],
  ['tsx', 'material-ui-Team.tsx', 'no-unsafe-optional-chaining'],
  ['typescript', 'mermaid-d3-sankey.ts', 'no-self-compare'],
  ['typescript', 'mermaid-pre-push.ts', 'unicorn/no-useless-spread'],
  ['tsx', 'opencode-region.tsx', 'getter-return'],
  ['javascript', 'preact-www-app.js', 'no-unused-vars'],
  ['typescript', 'react-Environment.ts', 'getter-return'],
  ['typescript', 'prisma-enum-type.ts', 'no-constant-condition at 31:'],
  ['typescript', 'react-checkPassiveEvents.js', 'getter-return at 22:'],
  ['javascript', 'react-eslint-plugin-react-hooks.js', 'no-constant-binary-expression'],
  ['typescript', 'redux-toolkit-retry.ts', 'oxc/bad-comparison-sequence at 28:'],
  ['typescript', 'solid-head.ts', 'no-constant-binary-expression'],
  ['javascript', 'sqlime-copy-link.js', 'no-setter-return'],
  ['typescript', 'storybook-jsdoc.ts', 'no-misleading-character-class'],
  ['javascript', 'svelte-process-messages.js', 'no-unused-vars at 117:'],
  ['javascript', 'sveltekit-shared.js', 'unicorn/no-unnecessary-await at 68:'],
  ['typescript', 'sveltekit-types.d.ts', 'no-unused-vars at 3:'],
  ['tsx', 'tanstack-query-VirtualList.tsx', 'no-unassigned-vars'],
  ['typescript', 'tanstack-table-reactivity.svelte.ts', 'no-unused-expressions'],
  ['typescript', 'type-fest-tsconfig-json.d.ts', 'no-unused-vars at 9:'],
  ['typescript', 'vinext-cache.ts', 'no-unused-expressions'],
  ['typescript', 'vue-computed.bench.ts', 'no-unused-expressions'],
  ['typescript', 'vue-watch.ts', 'no-self-assign at 437:'],
  ['javascript', 'webpack-syntax-core.js', 'typescript/no-this-alias'],
])('accepts deliberate %s in %s despite %s', async (language, file, report) => {
  const source = readFileSync(path.resolve(import.meta.dirname, '..', 'fixtures', 'oss', file), 'utf8');
  const { body } = await call('lint', language, source);
  const position = z.object({ line: z.number(), column: z.number() });
  const { result } = z.object({ result: z.array(z.object({ rule: z.string(), start: position })) }).parse(body);
  const reports = result.map(({ rule, start }) => `${rule} at ${start.line}:${start.column}`);
  // The rules do not run on code with a syntax error.
  expect(reports).not.toContainEqual(expect.stringContaining('syntax-error'));
  expect(reports).not.toContainEqual(expect.stringContaining(report));
});

test.each([
  ['angular-server_events.ts', 15],
  ['vscode-chat.contribution.ts', 83],
] as const)('reports an unread private property in %s at line %i', async (filename, line) => {
  const file = path.resolve(import.meta.dirname, '..', 'fixtures', 'oss', filename);
  const { body } = await call('lint', 'typescript', readFileSync(file, 'utf8'));
  expect(body).toEqual({
    result: expect.arrayContaining([
      expect.objectContaining({
        rule: 'no-unused-private-class-members',
        message: expect.stringMatching(/^No runtime read of the private member `.+` was found$/u),
        start: expect.objectContaining({ line }),
      }),
    ]),
  });
});

test('applies safe and unsafe fixes without renaming the parameters that JSDoc describes', async () => {
  const file = path.resolve(import.meta.dirname, '..', 'fixtures', 'oss', 'webpack-syntax-core.js');
  const { body } = await call('fix', 'javascript', readFileSync(file, 'utf8'), { unsafe: true });
  expect(z.object({ result: z.string() }).parse(body).result).toContain('rangeOf(part, n = S._walkNode) {');
});

test('tells to rename an unused parameter in its JSDoc too', async () => {
  const file = path.resolve(import.meta.dirname, '..', 'fixtures', 'oss', 'webpack-syntax-core.js');
  const { body } = await call('lint', 'javascript', readFileSync(file, 'utf8'));
  expect(body).toMatchObject({
    result: expect.arrayContaining([
      expect.objectContaining({
        rule: 'no-unused-vars',
        message: expect.stringContaining('in its `@param` tag'),
        start: expect.objectContaining({ line: 3628 }),
      }),
    ]),
  });
});

test('reports only syntax errors in code that does not parse', async () => {
  const flow = readFileSync(
    path.resolve(import.meta.dirname, '..', 'fixtures', 'oss', 'react-ReactOwnerStackReset.js'),
    'utf8'
  );
  const { body } = await call('lint', 'javascript', flow);
  const { result } = z.object({ result: z.array(z.object({ rule: z.string() })) }).parse(body);
  expect(new Set(result.map(({ rule }) => rule))).toEqual(new Set(['syntax-error']));
});

test.each([';return [1,2];\r\n@binary\0  ', '?><?php invalid(', ';port=8080\nhost=localhost\n'])(
  'preserves PHP compiler halt data %j',
  async (suffix) => {
    const archive = '__HALT_COMPILER /* archive */ ()' + suffix;
    const source = '<?php $x=1; ' + archive;
    const formatted = '<?php $x = 1;\n' + archive;
    expect(await call('format', 'php', source)).toEqual({ status: 200, body: { result: formatted } });
    expect(await call('lint', 'php', source)).toEqual({ status: 200, body: { result: [] } });
  }
);

test.each([
  { language: 'tsx', source: 'f(<C Id="a" id="b" {...rest} Id />)', rule: 'duplicate-attribute', token: 'Id' },
  { language: 'html', source: '<p ID="a" id="b"></p><p id="a"></p>', rule: 'duplicate-attribute', token: 'id' },
  { language: 'html', source: '<img src="a" SRC="b">', rule: 'duplicate-attribute', token: 'SRC' },
  { language: 'kotlin', source: 'fun f(ok: Boolean) { if (ok); else work() }', rule: 'empty-conditional', token: ';' },
  { language: 'c', source: 'void f(int x){switch(x){case 1:break;case 1:break;}}', rule: 'duplicate-case', token: '1' },
  { language: 'java', source: 'class C { void f(boolean ok){if(ok); run();} }', rule: 'empty-conditional', token: ';' },
  {
    language: 'javascript',
    source: 'const xs = [/* omitted */ , y,]; const [,,x] = xs; f(x);',
    rule: 'no-sparse-arrays',
    token: ',',
  },
  {
    language: 'javascript',
    source: 'f({ get status() { return 1; }, set status(v) { g(v); }, 200() {}, "200": 1 });',
    rule: 'no-dupe-keys',
    token: '"200"',
  },
  {
    language: 'javascript',
    source: 'switch (x) { case 1: break; case 2: work(); break; cleanup(); default: notify(); }',
    rule: 'no-unreachable',
    token: 'cleanup();',
  },
  {
    language: 'typescript',
    source:
      'export function read() { return parse("7"); function parse(s: string): number; function parse(s: string) { return +s; } work(); }',
    rule: 'no-unreachable',
    token: 'work();',
  },
  {
    language: 'python',
    source: 'def read():\n    return\n    result: str\n    work()\n',
    rule: 'unreachable-code',
    token: 'work()',
  },
  {
    language: 'css',
    source: 'a {\n  color: red;\n  /* ... existing styles ... */\n}\n',
    rule: 'elided-code',
    token: '/* ... existing styles ... */',
  },
  {
    language: 'java',
    source: 'class A { void f() { try { g(); } catch (Exception e) {} } }\n',
    rule: 'swallowed-error',
    token: 'catch (Exception e) {}',
  },
  {
    language: 'yaml',
    source: 'a: "b\u202E"\n',
    rule: 'bidirectional-unicode',
    token: '\u202E',
  },
  {
    language: 'python',
    source: 'try:\n    f()\nexcept ValueError:\n    pass\nexcept:\n    raise\n',
    rule: 'bare-except',
    token: 'except',
  },
])('reports the offending $language token for $rule', async ({ language, source, rule, token }) => {
  const { body } = await call('lint', language, source);
  const offset =
    rule === 'duplicate-case' || rule === 'bare-except' || language === 'tsx'
      ? source.lastIndexOf(token)
      : source.indexOf(token);
  const lines = source.slice(0, offset).split('\n');
  const column = (lines.at(-1)?.length ?? 0) + 1;
  expect(body).toEqual({
    result: [
      {
        rule,
        severity: 'warning',
        message: expect.any(String),
        start: { line: lines.length, column },
        end: { line: lines.length, column: column + token.length },
      },
    ],
  });
});

test.each(['codewars-katas-sudoku.rb', 'advent-of-code-2023-2.rb'])(
  'formats Ruby ternaries and symbol arguments without syntax errors in %s',
  async (file) => {
    const source = readFileSync(path.resolve(import.meta.dirname, '..', 'fixtures', 'oss', file), 'utf8');
    const { status } = await call('format', 'ruby', source);
    expect(status).toBe(200);
  }
);

test('reports an invalid #ifndef argument as a syntax-error and lints the rest of the file', async () => {
  const source = readFileSync(
    path.resolve(import.meta.dirname, '..', 'fixtures', 'oss', 'simdutf-portability.h'),
    'utf8'
  );
  const { status, body } = await call('lint', 'cpp', source);
  expect(status).toBe(200);
  expect(body).toEqual({
    result: [
      {
        rule: 'syntax-error',
        severity: 'error',
        message: 'Expected an identifier after #ifndef; use #if for an expression',
        start: { line: 64, column: 11 },
        end: { line: 64, column: 72 },
      },
    ],
  });
});

test('distinguishes loose NaN equality advice and keeps use-isnan fixes unsafe', async () => {
  const source = readFileSync(
    path.resolve(import.meta.dirname, '..', 'fixtures', 'oss', 'svlangserver-diagnostics.ts'),
    'utf8'
  );
  const { status, body } = await call('lint', 'typescript', source);
  expect(status).toBe(200);
  const findings = z
    .object({
      result: z.array(
        z.object({
          rule: z.string(),
          message: z.string(),
          fix: z.string().optional(),
          start: z.object({ line: z.number() }),
        })
      ),
    })
    .parse(body).result;
  expect(findings.filter(({ rule }) => rule === 'use-isnan')).toMatchObject([
    {
      rule: 'use-isnan',
      message:
        'NaN equals nothing, so this comparison is always true; use `Number.isNaN(x)` for numbers, or `isNaN(x)` to also coerce non-numbers',
      fix: 'unsafe',
      start: { line: 83 },
    },
    {
      rule: 'use-isnan',
      message:
        'NaN equals nothing, so this comparison is always true; use `Number.isNaN(x)` for numbers, or `isNaN(x)` to also coerce non-numbers',
      fix: 'unsafe',
      start: { line: 83 },
    },
    {
      rule: 'use-isnan',
      message:
        'NaN equals nothing, so this comparison is always true; use `Number.isNaN(x)` for numbers, or `isNaN(x)` to also coerce non-numbers',
      fix: 'unsafe',
      start: { line: 142 },
    },
  ]);
});
