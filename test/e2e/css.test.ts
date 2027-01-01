import { readFileSync } from 'node:fs';
import path from 'node:path';

import { expect, test } from 'vitest';

import { call } from '../helpers/worker';

async function format(language: string, source: string): Promise<unknown> {
  const { body } = await call('format', language, source);
  return (body as { result?: string }).result ?? body;
}

const css = `@import url(base.css) layer(base) screen and (min-width: 100px);

:root {
  --empty: ;
  --Data: {"a":  [1,.50]};
  --shadow: 0 0 .5EM #FFF;
}
.card > .title,
.card:not(.a, .b) [data-x="1"]:nth-child(2n + 1) {
  margin: -0.5em 0 0 calc(100% - (2 * var(--gap) + 10px) / 3);
  color: #abcdef !important;
  font: bold 12px/1.5 "Open Sans", sans-serif;
  background: url(data:image/png;base64,iVBORw0KGgo=) no-repeat;
  transition:
    opacity 0.3s ease,
    transform 0.2s;
  grid-template-areas:
    "head head"
    "side main";
  *zoom: 1;
  width: expression(document.body.clientWidth > 800 ? "800px" : "auto");
  &:hover {
    color: red;
  }
  @container sidebar (400px <= width) and (max-width: 700px) {
    @apply hover:bg-blue-500/50 w-1/2;
  }
}
`;

const scss = `@use "sass:math";

$sizes: (
  "small": 576px,
  "large": (
    min: 1px,
    max: math.div($a, 2),
  ),
) !default;
$fonts: Arial, sans-serif !default;
%placeholder {
  color: blue;
}
@mixin button($color, $rest...) {
  &-#{$name}:hover {
    width: calc(100% - #{$gap * 2});
    margin: -$a $a -$b $a - $b;
    @content;
  }
}
@if $a == 1 and not $b {
  @include button($color: red, $size: 2px) {
    @extend %placeholder;
  }
} @else if $b { // why
  @debug "#{f("x")}";
}
`;

const less = `@import (reference) "base";
@min: ~"(min-width: 768px)";
@rules: {
  color: red;
};
.border(@color; @width: 2px) when (iscolor(@color)) and (@width > 0) {
  border: (@width * 2) solid fade(@color, 20%);
}
.@{name}-item:extend(.a all) {
  .border(#fff; 1px) !important;
  #ns > .mixin();
  @rules();
  @media @min {
    width: ~"calc(100% - @{gap})"; // why
  }
}
`;

test.each([
  { language: 'css', formatted: css },
  { language: 'scss', formatted: scss },
  { language: 'less', formatted: less },
])('formats $language the same however it was laid out', async ({ language, formatted }) => {
  expect(await format(language, formatted)).toBe(formatted);
  // A line comment needs its line break.
  const oneLine = formatted.replaceAll(/(?<!\/\/.*)\n\s*/g, ' ');
  expect(await format(language, oneLine)).toBe(formatted.replaceAll('\n\n', '\n'));
  const spread = formatted.replaceAll(/(?<=[;{}]) *(?=\n)/g, '\r\n').replaceAll(/^ +/gm, '\t\t\t');
  expect(((await format(language, spread)) as string).replaceAll(/\n+/g, '\n')).toBe(
    formatted.replaceAll('\n\n', '\n')
  );
});

test('writes numbers, quotes, colors, and selectors in one form but keeps the text of custom properties', async () => {
  const source = `A[ href = 'x' ]>b , c{COLOR:#FFF;margin:.50EM +.5px 1.0px;content:'"';content:'\\'';--c:#FFF .50em 'x'}`;
  expect(await format('css', source)).toBe(`A[href="x"] > b,
c {
  color: #fff;
  margin: 0.5em +0.5px 1px;
  content: '"';
  content: "'";
  --c: #FFF .50em 'x';
}
`);
});

test('keeps every comment where the code around it stays', async () => {
  const source = `/* a */ .a /* b */ { /* c */ color /* d */ : red /* e */; /* f */
/* g */ }
$m: (a: 1, // h
/* i */ b: 2 // j
);
@if $x { b: c } // k
@else { /* l */ }
/* m */`;
  const expected = `/* a */
.a {
  /* b */
  /* c */
  color /* d */: red /* e */; /* f */
  /* g */
}
$m: (
  a: 1, // h
  /* i */ b: 2, // j
);
@if $x {
  b: c;
} // k
@else {
  /* l */
}
/* m */
`;
  expect(await format('scss', source)).toBe(expected);
  expect(await format('scss', expected)).toBe(expected);
});

test.each([
  { language: 'css', source: '.a { color: red', message: 'Missing } to close the { on line 1', line: 1, column: 16 },
  { language: 'css', source: '.a {\n  color: red\n  width: 1px;\n}', message: 'Missing ;', line: 2, column: 13 },
  {
    language: 'css',
    source: '.a { width: calc(1px; b: c }',
    message: 'Missing ) to close the ( on line 1',
    line: 1,
    column: 21,
  },
  { language: 'css', source: '.a { color red }', message: 'Missing :', line: 1, column: 11 },
  { language: 'css', source: '.a { content: "x; }\n.b { c: d }', message: 'Missing "', line: 1, column: 20 },
  { language: 'css', source: '.a { @apply p-(2; }', message: 'Missing )', line: 1, column: 19 },
  { language: 'css', source: '.a { b: c } }', message: 'Unexpected } that closes nothing', line: 1, column: 13 },
  { language: 'scss', source: '@include a(1, 2', message: 'Missing ) to close the ( on line 1', line: 1, column: 16 },
  { language: 'less', source: '@a: 1\n@b: 2;', message: 'Missing ;', line: 1, column: 6 },
])(
  'locates the syntax error in $source and refuses to format it',
  async ({ language, source, message, line, column }) => {
    const { body } = await call('lint', language, source);
    expect((body as { result: unknown[] }).result[0]).toMatchObject({
      rule: 'syntax-error',
      message,
      start: { line, column },
    });
    expect(await call('format', language, source)).toMatchObject({ status: 400 });
  }
);

test('reports what browsers do not read and still formats it', async () => {
  const source = '// a\n.a { b: c; };\n.d. .g { e: f; }\n';
  const { body } = await call('lint', 'css', source);
  expect((body as { result: { message: string }[] }).result.map(({ message }) => message)).toEqual([
    'CSS has no // comments: use /* */',
    'Browsers ignore the rule after this semicolon',
    'Unexpected .d.',
  ]);
  expect(await format('css', source)).toBe('// a\n.a {\n  b: c;\n};\n.d. .g {\n  e: f;\n}\n');
});

test('handles brackets and blocks that are nested without end', async () => {
  for (const [language, open] of [
    ['css', 'a{'],
    ['scss', 'a{b:#{('],
    ['less', '.a({'],
  ] as const) {
    expect(await call('format', language, open.repeat(100_000))).toMatchObject({ status: 400 });
  }
});

test('takes linear time for long runs', async () => {
  const spaces = ' '.repeat(200_000);
  expect(await format('css', `a { b: url(x${spaces}); }`)).toBe('a {\n  b: url(x);\n}\n');
  expect(await call('format', 'css', `a { b: ${'url(data:a b '.repeat(50_000)}}`)).toMatchObject({ status: 400 });
  expect(await format('less', `.a { b: f(${'{}'.repeat(50_000)}); }`)).toContain('{}{}{}');
});

test.each([
  { language: 'css', source: 'a: url(\n/* ) {' },
  { language: 'scss', source: 'a { b: #{/*}' },
  { language: 'less', source: "a: '\n({' {" },
  { language: 'less', source: 'a: `\n@{ ` {' },
])('survives a statement that ends in the middle of a token: $source', async ({ language, source }) => {
  expect(await call('format', language, source)).toMatchObject({ status: 400 });
});

test('keeps the class names of @apply, which whitespace separates', async () => {
  const source = readOssFile('shadcn-ui-style-mira.css');
  const formatted = (await format('css', source)) as string;
  expect(classNames(formatted)).toEqual(classNames(source));
});

test.each([
  // A directive of a linter applies only to its line.
  { file: 'bootstrap-_masthead.scss', kept: '#carbonads { // stylelint-disable-line selector-max-id\n' },
  { file: 'cupdate-theme.css', kept: '--color-*: initial;' },
  // LESS before 3.5 needs the semicolon.
  { file: 'ipl-web-variables.less', kept: '\n};\n' },
  // Browsers drop the rule, and quotes would make it apply.
  { file: 'cfxnes-Button.css', kept: '&:not([tabindex=-1]):focus {' },
  // Browsers ignore this, but not `20`.
  { file: 'findoctor-style_reservation.css', kept: 'z-index: 20.0;' },
  { file: 'shadowfox-userChrome.css', kept: 'url-prefix(https://discovery.addons.mozilla.org)' },
  { file: 'reviewboard-responsive.less', kept: '@else();' },
  { file: 'walletbeat-css-attributes.css', kept: '(--t <number>) returns <number> {' },
  { file: 'basecoat-otp-invalid.css', kept: '@supports at-rule(@container) {' },
  { file: 'dojox-RollingList.css', kept: '#zoom: 1;' },
  // `@formStates[@@state][borderColor]` looks it up by its letter case.
  { file: 'fomantic-ui-colors.less', kept: 'borderColor: @formErrorBorder;' },
  { file: 'daisyui-global.css', kept: String.raw`dir\=rtl` },
  // A space after the escape would belong to it.
  { file: 'designlab-main.css', kept: '\n  margin-top: 0px\\0/IE8+9;\n' },
  { file: 'dijit.css', kept: 'behavior: expression( /* if the font-family = inherit' },
  { file: 'reshaped-Text.module.css', kept: '.--color-$(color) {' },
])('accepts $file and keeps $kept', async ({ file, kept }) => {
  const language = path.extname(file).slice(1);
  const source = readOssFile(file);
  expect(await format(language, source)).toContain(kept);
  expect(await syntaxErrorLines(language, source)).toEqual([]);
});

test('refuses a file with a merge conflict', async () => {
  const source = readOssFile('anima-source-_fonts.scss');
  expect(await syntaxErrorLines('scss', source)).toEqual([28, 32, 36]);
  expect(await call('format', 'scss', source)).toMatchObject({ status: 400 });
});

async function syntaxErrorLines(language: string, source: string): Promise<number[]> {
  const { body } = await call('lint', language, source);
  const { result } = body as { result: { rule: string; start: { line: number } }[] };
  return result.filter(({ rule }) => rule === 'syntax-error').map(({ start }) => start.line);
}

function readOssFile(file: string): string {
  return readFileSync(path.resolve(import.meta.dirname, '..', 'fixtures', 'oss', file), 'utf8');
}

function classNames(code: string): string[][] {
  return [...code.matchAll(/@apply ([^;}]*)/g)].map(([, names]) => (names as string).trim().split(/\s+/));
}

test('uses double quotes around interpolated attribute values', async () => {
  const source = readOssFile('hint-theme.scss');
  expect(await format('scss', source)).toContain('[class*="#{$hintPrefix}"]');
  expect(await format('scss', source.replace('"#{$hintPrefix}"', "'#{$hintPrefix}'"))).toBe(
    await format('scss', source)
  );
});
