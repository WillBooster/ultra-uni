import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import path from 'node:path';

import { expect, test } from 'vitest';

import { call, format } from '../helpers/worker';

const script = `"use strict";
var a = 1,
  b = [1, 2];
[a, b].forEach(function (x) {
  if (x) return;
  else log(x);
});
(function () {
  for (var i = ("a" in b) ? 1 : 2; i; i--);
})();
const size =
  a < 10 ? "small or at least not large"
  : a < 100 ? "medium or at least not small"
  : "large or at least not medium";
const { rows, total } = await loadRows({ table: "users", limit: 100 });
const names = rows
  .filter((row) => row.isActive && row.name !== "")
  .map((row) => \`\${row.name}: \${row.count + 1}\`)
  .join("/");
useEffect(() => {
  setTitle((names && total > 0) || fallback);
}, [names, total]);
`;

const typed = `import type { Row } from "./rows";

type Kind =
  | "an-alternative-that-is-long"
  | "another-alternative-that-is-long"
  | "a-third-alternative-that-is-long";

export abstract class Table<T extends Row = Row> extends Base implements Iterable<T> {
  @Input({ required: true })
  rows!: readonly T[];

  constructor(
    private readonly kind: Kind,
    protected size = 0,
  ) {
    super();
  }

  abstract find<K extends keyof T>(key: K, value: T[K]): T | undefined;

  load = (keys: string[]) =>
    keys.map((key) =>
      service
        .fetch!(key, this.kind)
        .then((row) => this.add(row))
        .catch(handleError),
    );
}
`;

const element = `const page = (
  <Layout title="Users" onClose={() => close()}>
    {isReady ? (
      <Table rows={rows} columns={columns} emptyText="There is nothing to show" onSelect={select} />
    ) : (
      <Spinner />
    )}
    Showing {rows.length} of <b>{total}</b> users, which is a text that is longer than a line{" "}
    <i>code</i>.
  </Layout>
);
`;

test.each([
  { language: 'javascript', formatted: script },
  { language: 'typescript', formatted: typed },
  { language: 'tsx', formatted: element },
])('formats $language the same however it was laid out', async ({ language, formatted }) => {
  expect(await format(language, formatted)).toBe(formatted);
  if (language !== 'tsx') {
    const spread = formatted.replaceAll(/([,{]|=>) /g, '$1\n\t');
    expect(await format(language, spread)).toBe(formatted);
  }
  const indented = formatted.replaceAll(/^ +/gm, '\t').replaceAll('\n', '\r\n');
  expect(await format(language, indented)).toBe(formatted);
});

test('keeps the meaning of code without semicolons, of parentheses, and of directives', async () => {
  const source = `'use strict'
const a = b
;[1].map(f)
;(a = b, c)
x = (a?.b).c + (-1) ** 2 + (function() {})()
y = new (f()).A(), z = (a && b) || (c)
w = /** @type {A} */ (v), ({ u } = t)
for (const k of (p, q)) ;
if ((m = n)) throw new E
// @ts-expect-error
call(wrong)
`;
  const formatted = `"use strict";
const a = b;
[1].map(f);
(a = b, c);
x = (a?.b).c + (-1) ** 2 + (function () {})();
y = new (f()).A(), z = (a && b) || c;
w = /** @type {A} */ (v), ({ u } = t);
for (const k of (p, q));
if ((m = n)) throw new E();
// @ts-expect-error
call(wrong);
`;
  expect(await format('javascript', source)).toBe(formatted);
});

test('neither adds nor removes the parentheses that mark code as intended', async () => {
  const intended = `if ((a = b)) f();
while ((a = b)) f();
do {
  f();
} while ((a = b));
for (; (a = b);) f();
x = (a = b) ? 1 : 2;
g = () => (a = b);
h = () => ((a, b));
if ((a, b)) f((a = b));
x = [(a < b) < c, (a == b) == c, (!a) in b, (a!) == b];
`;
  const mistaken = `if (a = b) f();
while (a = b) f();
do {
  f();
} while (a = b);
for (; a = b;) f();
g = () => a = b;
h = () => (a, b);
if (a, b) f(a = b);
x = [a < b < c, a == b == c, !a in b, a! == b];
`;
  expect(await format('typescript', intended)).toBe(intended);
  expect(await format('typescript', mistaken)).toBe(mistaken);
});

test('keeps long code on the line that a lint comment covers', async () => {
  const numbers = Array.from({ length: 40 }, () => '1000').join(', ');
  const source = `// eslint-disable-next-line some-rule
const table = [${numbers}];

// eslint-disable-next-line some-rule
const refresh = async (refreshFunction: () => any, appSlug: string, userId: number | null, id: string) => {
  refreshFunction();
};

// eslint-disable-next-line some-rule
test.skip("can update the email of a user (verification enabled)", async ({ page, users, prisma, features }) => {
  await page.goto("/");
});
`;
  expect(await format('typescript', source)).toBe(source);
});

test('keeps the start of code that goes on below the line that a comment covers', async () => {
  const source = `// eslint-disable-next-line eqeqeq
while (a == firstOperandOfTheCondition &&
  secondOperandOfTheCondition &&
  thirdOperandOfTheCondition
) {
  f();
}
/* eslint-disable-next-line eqeqeq */
(a == b ? f : g)(() => {
  c();
});
// @ts-expect-error
register([{
  f: () => {
    g();
  },
}]);
`;
  expect(await format('typescript', source)).toBe(source);
});

test('keeps all statements together on the line a directive covers', async () => {
  const source = `{
  // @ts-expect-error
  f(input); const { a,b } = input } if (a) { g({ a,b }) }
`;
  expect(await format('typescript', source)).toBe(source);
});

test('starts no line of a chain with a bracket', async () => {
  const source = `fromValues(1, 2, 3)[count]().subscribe({
  next: (value) => many.push(value),
  complete: () => many.push("complete"),
});
`;
  expect(await format('typescript', source)).toBe(source);
});

test('keeps the children of JSX elements and the code that a comment protects', async () => {
  const source = `const a = <p>a{' '}b <i>c</i> </p>
const b = <svg>
  {/* prettier-ignore */}
  <g  a={1+2} />
  <g  a={1+2} />
</svg>
`;
  expect(await format('javascript', source)).toBe(`const a = (
  <p>
    a{" "}
    b <i>c</i> </p>
);
const b = (
  <svg>
    {/* prettier-ignore */}
    <g  a={1+2} />
    <g a={1 + 2} />
  </svg>
);
`);
});

test.each([
  {
    file: 'tanstack-router-matches.test-d.tsx',
    kept: /\.toEqualTypeOf ?< ?'search\.page' \| 'search\.search' ?>\n\n +expectTypeOf\(/,
    isInSource: true,
  },
  {
    file: 'kysely-readonly.test-d.ts',
    kept: /'not allowed with a read-only Kysely instance\.' ?>>\n +expectDeprecated\(/,
    isInSource: true,
  },
  {
    file: 'angular-components-dialog-harness.ts',
    kept: /from "@angular\/cdk\/testing";\n[^]+class MatDialogHarness\n {2}\/\/ @breaking-change .+\n {2}extends ContentContainerComponentHarness</,
  },
  {
    // TypeScript drops a full-width space at the start of a line.
    file: 'blog-project-FutureSelfCard.tsx',
    kept: /from "[^]+<p>\u3000\u3000当你读到/,
  },
  {
    file: 'solidified-source-LanguageSwitcher.tsx',
    kept: /aria-expanded=\{open\(\) [^]+<Portal mount=\{\(void open\(\), topLayer\(\)\)\}>/,
  },
  {
    file: 'eagle-markdown-App.tsx',
    kept: /useState<"editor"[^]+\{\/\* @ts-expect-error \*\/\}\n +\{theme === "light" \? .+'Dark Mode'\) : .+'Light Mode'\)\}\n/,
  },
  {
    // TypeScript drops a zero-width space at the start of a line too.
    file: 'synerunify-CustomizedNumberInput.tsx',
    kept: /from "lucide-react"[^]+aria-hidden="true">\u200B<\/span>/,
  },
  {
    file: 'ip-address-tracker-Header.tsx',
    kept: /from "[^]+\{\/\* @ts-ignore \*\/\}\n +<form className='.+' onSubmit=\{handleSubmit\}>\n/,
  },
  {
    file: 'chartjs-helpers.segment.ts',
    kept: /from "[^]+\/\/ eslint-disable-next-line .+\nexport type Segment = \{start: number, .+style\?: any\};\n/,
  },
  {
    file: 'ti-broish-me.controller.ts',
    kept: /from "[^]+\n {2}\/\/ @UseGuards\(PoliciesGuard\)\n {2}\/\/ @CheckPolicies\(.*\n {2}async delete\(/,
  },
  {
    file: 'chartjs-scale.time.js',
    kept: /from "[^]+const UNITS = \/\*\* @type Unit\[\] \*\/ \/\* #__PURE__ \*\/ \(Object\.keys\(INTERVALS\)\);[^]+\n {2}parse\(raw, index\) \{ \/\/ eslint-disable-line no-unused-vars\n/,
  },
  {
    file: 'calcom-renderEmail.ts',
    kept: /props: React\.ComponentProps<.+>,\n[^]+\/\/ @ts-expect-error\n +ReactDOMServer\.renderToStaticMarkup\(Component\(props\)\)\n/,
  },
  {
    file: 'base-ui-useSyncedValues.ts',
    kept: /from "react"[^]+-next-line react-hooks\/exhaustive-deps\n {2}\}, \[store, \.\.\.dependencies\]\);\n/,
  },
  {
    file: 'scira-page.tsx',
    kept: /import "katex[^]+-next-line react-hooks\/exhaustive-deps\n +\}\), \[\]\);\n[^]+-next-line react-hooks\/exhaustive-deps\n +\), \[trendingQueries\]\);\n/,
  },
  {
    file: 'endofie-useWindowSize.js',
    kept: /-next-line react-hooks\/exhaustive-deps \*\/\n {2}\}, \[\]\); \/\//,
  },
  {
    file: 'bootstrap-strength.js',
    kept: /from "[^]+new Strength\(strengthEl, \{ \/\/ eslint-disable-line no-new/,
  },
  {
    file: 'leaflet-Path.js',
    kept: /return \(\n[^;]+\+\s+\(\/\*\* @type \{Partial<CanvasOptions>\} \*\/ \(this\._renderer\.options\)\.tolerance \|\| 0\)/,
  },
  {
    file: 'excalidraw-TTDDialog-types.ts',
    kept: /warningType\?:\n +\/\* daily rate limit \*\/\s*(?:\| )?"messageLimitExceeded"\s*\| \/\* general 429 \*\/ "rateLimitExceeded";/,
  },
  {
    file: 'undici-client-errors.js',
    kept: /"use strict";[^]+new Client\(new URL\(.+h2Options: .+initialWindowSize: 0.+\);? \/\/ eslint-disable-line\n/,
  },
  {
    file: 'chartjs-helpers.rtl.ts',
    kept: /textAlign\(align: "center"[^]+setWidth\(_w\) \{ \/\/ eslint-disable-line @typescript-eslint\/no-unused-vars\n +\}/,
  },
  {
    file: 'vue-core-resolveType.ts',
    kept: /let moduleType: \/\*cjs\*\/ "c" \| \/\*mjs\*\/ "m" \| \/\*unknown\*\/ "u" = "u";/,
  },
  {
    file: 'playwright-dependencies.ts',
    kept: /from "[^]+console\.warn\(.+installing dependencies for .+ as a fallback\.\u0060\); \/\/ eslint-disable-line no-console/,
  },
  {
    file: 'playwright-registry.ts',
    kept: /from "[^]+console\.log\(.+warning title=Playwright.+\); +\/\/ eslint-disable-line no-console\n +else/,
  },
  {
    file: 'playwright-teleReceiver.ts',
    kept: /if \(result\.status === "interrupted"\) \{\n +\+\+interrupted; \/\/ eslint-disable-line/,
  },
  {
    file: 'lottie-web-main.js',
    kept: /from "[^]+typeof module !== 'undefined'\)\n +&& !\(typeof define === 'function' && define\.amd\) \/\/ eslint-disable-line no-undef/,
  },
  {
    file: 'vinext-strip-server-exports.ts',
    kept: /return \(\n +exportStatement \|\|\n +statements\.includes\(declaration\) \|\|\n +loopHeadDeclarations\.has\(declaration\)/,
  },
  {
    file: 'corejs-array-includes.js',
    kept: /"use strict";[^]+no-useless-call[^\n]+\n +return !Array\.call\(null, 1\)\.includes\(\)/,
  },
  {
    file: 'etherpad-migrateDirtyDBtoRealDB.ts',
    kept: /"use strict";[^]+new Database\( \/\/ eslint-disable-line new-cap\n/,
  },
  {
    file: 'corejs2-set-proto.js',
    kept: /require\("[^]+'__proto__' in \{\} \? \/\/ eslint-disable-line\n/,
  },
  {
    file: 'typescript-dtsBundler.mjs',
    kept: /\.some\(\(m\) => m\.kind[^]+\.\.\.\/\*\*\s*@type \{ts\.NodeArray<ts\.Modifier> \| undefined\}\s*\*\/ \(updated\.modifiers\) \?\? \[\]/,
  },
  {
    file: 'mathjs-constants.js',
    kept: /from "[^]+createSQRT1_2 = [^\n]+recreateFactory\( \/\/ eslint-disable-line camelcase\n/,
  },
  {
    file: 'pdfjs-api_utils.js',
    kept: /import \{ _isValidExplicitDest,[^]+\n( +)typeof PDFJSDev !== "undefined" &&\n\1PDFJSDev\.test\("GENERIC"\) &&\n\1isNodeJS &&\n\1typeof Buffer !== "undefined" && \/\/ eslint-disable-line no-undef\n\1val instanceof Buffer/,
  },
  {
    file: 'quill-clipboard.ts',
    kept: /from "parchment";[^]+--i[) {]* \/\/ eslint-disable-line no-plusplus\n/,
  },
  {
    file: 'corejs-try.js',
    kept: /"use strict";[^]+-next-line no-unused-vars .+\nmodule\.exports = \{ 'try': function \(callbackfn/,
  },
  {
    file: 'hotshots-originDetection.js',
    kept: /platform !== "linux"[^]+const id = readContainerIDFromCgroup\(d\.readFileSync\) \|\| \/\/ eslint-disable-line no-sync\n {6}readContainerIDFromMountInfo/,
  },
  {
    file: 'jitsi-functions.native.ts',
    kept: /from "react-native"[^]+-next-line max-params\n +refreshToken\?: string \| undefined\): Promise<string \| undefined> => \{/,
  },
  {
    file: 'corejs-math-trunc.js',
    kept: /"use strict";[^]+Math\.trunc \|\| function trunc\(x\) \{\n {2}var n = \+x;\n {2}return .+\n\};/,
  },
  {
    file: 'vitest-when.ts',
    kept: /\n +\(type\) satisfies never;\n/,
  },
  {
    file: 'mathjs-parse.js',
    kept: /while \(true\) \{ \/\/ eslint-disable-line no-unmodified-loop-condition\n +\/\/ .+\n +let optional = false;/,
  },
  {
    file: 'jitsi-functions.web.ts',
    kept: /processExternalDeviceRequest\( \/\/ eslint-disable-line max-params\n {2}dispatch: IStore\["dispatch"\],[^]+if \(request\.type !== "devices"\) \{\n {4}return false;/,
  },
  {
    file: 'supabase-component-props.tsx',
    kept: /from "ui";[^]+\{\/\*\s*\n +\/\/ @ts-ignore \*\/\}\n +<TableCell>\{prop\.required \? "Yes" : "No"\}<\/TableCell>/,
  },
  {
    file: 'babylon-webgpuCacheSampler.ts',
    kept: /\n {6}\/\* case Constants\.TEXTURE_LINEAR_LINEAR_MIPLINEAR: \*\/\s+\/\/ same value as below\n {6}case Constants\.TEXTURE_TRILINEAR_SAMPLINGMODE:/,
  },
  {
    file: 'vscode-edit.ts',
    kept: /export abstract class BaseEdit<.+ \{\n {2}constructor\(/,
  },
  {
    file: 'babylon-flowGraphBlockFactory.ts',
    kept: /export function addToBlockFactory\(.+ \{\n {2}const fullKey =/,
  },
  {
    file: 'postfix-extension.ts',
    kept: /"use strict";[^]+-next-line @typescript-eslint\/no-empty-function\nexport function deactivate\(\): void \{\n\}/,
  },
  {
    file: 'babylon-pathTransform.ts',
    kept: /export const transformPackageLocation = \(.+ => \{\n {2}const directoryParts = location\.split\("\/"\);/,
  },
  {
    file: 'babylon-nodeMaterialBlock.ts',
    kept: /\n {2}public updateUniformsAndSamples\(.+ \{\n {4}\/\/ Do nothing\n {2}\}/,
  },
  {
    file: 'babylon-liteTranscoder.ts',
    kept: /\n {4}this\._modulePromise =\n[^]+\.then\(async \(wasmBinary\) => \{\n {16}return await this\._instantiateWebAssemblyAsync\(wasmBinary\);\n {12}\}\);/,
  },
  {
    file: 'typescript-moduleNameResolver.ts',
    kept: /^import \{\n {2}append,[^]+\n +else if \(typeof target === "object".+ \/\/ eslint-disable-line no-restricted-syntax\n[^]+\n +else if \(target === null\) \{ \/\/ eslint-disable-line no-restricted-syntax\n/,
  },
  {
    file: 'kitten-listCustomItem.component.tsx',
    kept: /from "react";[^]+no-unescaped-entities \*\/\}\n +Lorem Ipsum .+industry's\n/,
  },
  {
    file: 'onedrive-FourOhFour.tsx',
    kept: /from "next\/image";[^]+no-unescaped-entities \*\/\}\n +Oops, that's a <span .+>four-oh-four<\/span>\./,
  },
  {
    file: 'node10-util.js',
    kept: /"use strict";[^]+case 111: \/\/ 'o'\n +\{\n +const opts =/,
  },
  {
    file: 'jquery-selector.js',
    kept: /\n {2}outermostContext,[^]+-next-line eqeqeq\n +if \( isIE && preferredDoc != document &&\n/,
  },
  {
    file: 'gogs-Landing.tsx',
    kept: /align-baseline"> <\/span>\n[^]+>\n {8}→\n/,
  },
])('keeps the program and the comments of $file', async ({ file, isInSource = false, kept }) => {
  const source = readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss', file), 'utf8');
  const language = file.endsWith('.ts') ? 'typescript' : file.endsWith('.tsx') ? 'tsx' : 'javascript';
  expect(await format(language, source)).toMatch(kept);
  // A rejected layout leaves the file as it is, which other patterns must not accept.
  expect(kept.test(source)).toBe(isInSource);
});

test.each([
  [
    'webpack-WebpackOptions.ts',
    /\n {4}\| \/\*\* Enable the built-in async WebAssembly .+ \*\/ "auto"\n {4}\| \/\*\* Enable\/disable the built-in async WebAssembly support\. \*\/ boolean;/,
  ],
  [
    'vscode-textModelResolverService.ts',
    /\n {4}\| \(\n {8}ResourceModelCollection &\n {10}ReferenceCollection<Promise<IResolvedTextEditorModel>> \/\* TS Fail \*\/\n {6}\)\n {4}\| undefined = undefined;/,
  ],
] as const)('keeps the same layout for the commented union in %s', async (file, layout) => {
  const source = readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss', file), 'utf8');
  const output = String(await format('typescript', source));
  expect(source).not.toMatch(layout);
  expect(output).toMatch(layout);
  expect(await format('typescript', output)).toBe(output);
});

test('formats an optional destructured parameter in a TSX function type', async () => {
  const file = path.resolve(import.meta.dirname, '../fixtures/oss/payload-FormsManager.tsx');
  expect(await format('tsx', readFileSync(file, 'utf8'))).toContain('saveAllDocs: ({ overrides }?:');
});

test('gives each parameter of a long generic function argument its own line', async () => {
  const file = path.resolve(import.meta.dirname, '../fixtures/oss/t3code-ProviderCommitBatch.ts');
  const formatted = String(await format('typescript', readFileSync(file, 'utf8')));
  expect(formatted).toContain(`
      function* <A extends { readonly type: string }, E, R, E2, R2>(
        source: Stream.Stream<A, E, R>,
        process: (event: A) => Effect.Effect<void, E2, R2>,
`);
  expect(await format('typescript', formatted)).toBe(formatted);
});

test('keeps every comment next to the code that it describes', async () => {
  const source = `/** doc */ function f(/* a */ a, b /* b */) { // start
  // only
}
const x = { // first
  a: 1, // one

  /* two */ b: 2
  // last
}, y = [ // empty
]
if (x) { g() } // yes
// no
else { h() }
switch (x) {
  // one
  case 1:
    g()
    // falls through
  default: // rest
}
return_(/* nothing */)
const sum = a + // first
  b + // second
  c
`;
  const formatted = `/** doc */ function f(/* a */ a, b /* b */) {
  // start
  // only
}
const x = {
    // first
    a: 1, // one

    /* two */ b: 2,
    // last
  },
  y = [
    // empty
  ];
if (x) {
  g();
}
// yes
// no
else {
  h();
}
switch (x) {
  // one
  case 1:
    g();
    // falls through
  default:
    // rest
}
return_(/* nothing */);
const sum =
  a + // first
  b + // second
  c;
`;
  expect(await format('javascript', source)).toBe(formatted);
  expect(await format('javascript', formatted)).toBe(formatted);

  const types = `type Login = 0 // email
  | 1 // phone
  | 2
type Merged = { a: 1 }
  // Second.
  & { b: 2 }
type Kept = (
  // Why.
  | A
)
type Nested = ((A & B)) | ((() => void))
class Service {
  @Get()
  /** Saves. */
  async save() {}
}
`;
  const formattedTypes = `type Login =
  | 0 // email
  | 1 // phone
  | 2;
type Merged = { a: 1 } &
  // Second.
  { b: 2 };
type Kept =
  // Why.
  A;
type Nested = (A & B) | (() => void);
class Service {
  @Get()
  /** Saves. */
  async save() {}
}
`;
  expect(await format('typescript', types)).toBe(formattedTypes);
  expect(await format('typescript', formattedTypes)).toBe(formattedTypes);
});

test('formats a large TypeScript file within the Worker memory budget', { timeout: 30_000 }, () => {
  const input = readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss/vinext-shims.ts'));
  const script = `
    import { readFileSync } from "node:fs";
    import { format, initSync } from "./dist/ultra_uni.js";
    const { memory } = initSync({ module: readFileSync("./dist/ultra_uni_bg.wasm") });
    format("typescript", readFileSync(0, "utf8"));
    process.stdout.write(String(memory.buffer.byteLength));
  `;
  const bytes = execFileSync('node', ['--input-type=module', '--eval', script], { input, encoding: 'utf8' });
  expect(Number(bytes)).toBeLessThan(128 * 1024 * 1024);
});

test('formats long chains in time and code that is nested too deeply without failing', async () => {
  const chain = `x = ${'a && b || '.repeat(20_000)}c;\n`;
  expect(await format('javascript', chain)).toContain('(a && b) ||\n');
  const parentheses = `x = ${'('.repeat(8000)}1${')'.repeat(8000)};\n`;
  expect(await format('javascript', parentheses)).toBe(parentheses);
  const functions = `x = ${'f(() => { '.repeat(2000)}${'})'.repeat(2000)};\n`;
  expect(await call('format', 'javascript', functions)).toMatchObject({ status: 200 });
  const argument = `a.b().c().d(${'['.repeat(20_000)}${']'.repeat(20_000)});\n`;
  expect(await format('javascript', argument)).toBe(argument);
});
