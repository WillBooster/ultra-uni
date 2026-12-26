import { readFileSync } from 'node:fs';
import path from 'node:path';

import { expect, test } from 'vitest';

import { call, format } from '../helpers/worker';

test('breaks long HTML tags while retaining the boundaries of inline content', async () => {
  const input =
    '<html lang="en"><body><main><h1>Order <em>two</em> items</h1><form action="/order" method="post" aria-label="Confirm the order and submit payment details for these items"><input name="count" value="2"><!-- Submit --><button>Send</button></form></main></body></html>';
  const expected = `<html lang="en">
  <body>
    <main>
      <h1>Order <em>two</em> items</h1>
      <form
        action="/order"
        method="post"
        aria-label="Confirm the order and submit payment details for these items"
      >
        <input name="count" value="2"><!-- Submit --><button>Send</button>
      </form>
    </main>
  </body>
</html>
`;
  expect(await format('html', input)).toEqual(expected);
  expect(await format('html', expected)).toEqual(expected);
});

test('detects Vue components and formats each supported block in place', async () => {
  expect(await call('detectLanguage', 'components/Results.vue', '')).toEqual({ status: 200, body: { result: 'vue' } });
  const input =
    '<script setup lang="ts">const n:number=2</script><template><main><h1>Results</h1><p>{{ n }} found</p></main></template><style scoped>p{color:red}</style>';
  const expected = `<script setup lang="ts">
const n: number = 2;
</script>

<template>
  <main>
    <h1>Results</h1>
    <p>{{ n }} found</p>
  </main>
</template>

<style scoped>
p {
  color: red;
}
</style>
`;
  expect(await format('vue', input)).toEqual(expected);
  expect(await format('vue', expected)).toEqual(expected);
});

test('keeps an interpolation with a less-than comparison inside the Vue template', async () => {
  const source = readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss/elk-Notification.vue'), 'utf8');
  expect(await format('vue', source)).toContain("{{ notifications < 10 ? notifications : '•' }}");
});

test('keeps the entire HTML file when a directive spans markup nodes', async () => {
  const source = readFileSync(
    path.resolve(import.meta.dirname, '../fixtures/oss/flask-admin-row_actions.html'),
    'utf8'
  );
  expect(await format('html', source)).toEqual(source);
});

test('preserves adjacent inline Vue children without introducing a visible space', async () => {
  const source = readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss/vueadmin-UserCard.vue'), 'utf8');
  expect(await format('vue', source)).toContain('<svg-icon icon-class="education" /><span>Education</span>');
});

test('preserves a Pug comparison in Vue while formatting the script', async () => {
  const source = readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss/oax-index.vue'), 'utf8');
  const output = await format('vue', source);
  expect(output).toContain(source.slice(0, source.indexOf('</template>')));
  expect(output).toContain('<script>\nimport ');
});

test('formats inline HTML scripts with a classic JavaScript MIME alias', async () => {
  const source = readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss/collabora-index.html'), 'utf8');
  const output = await format('html', source);
  expect(output).toContain('console.log("loading ... " + formElem.action);');
});

test('keeps consecutive Vue comparisons inside their interpolations', async () => {
  const source = readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss/cleanarchitecture-Timer.vue'), 'utf8');
  expect(await format('vue', source)).toContain('{{ seconds < 10 ? "0" + seconds : seconds }}');
});

test('preserves the text nodes in Vue slot fallback content', async () => {
  const source = readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss/uptime-Tooltip.vue'), 'utf8');
  expect(await format('vue', source)).toContain('<slot :content="content">\n                    <!-- Default content');
});

test('indents a Vue template with a local nowrap rule', async () => {
  const source = readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss/uptime-Tag.vue'), 'utf8');
  expect(await format('vue', source)).toContain('\n    <span class="tag-text">');
});

test.each([
  ['cleopatra-layout-start.html', 'Missing </div> before </header>', 281, 9],
  ['frappe-version-view.html', 'Missing </table> before </div>', 168, 1],
] as const)('reports the missing required end tag in %s', async (file, message, line, column) => {
  const source = readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss', file), 'utf8');
  const { body } = await call('lint', 'html', source);
  expect(body).toMatchObject({
    result: expect.arrayContaining([
      expect.objectContaining({
        rule: 'syntax-error',
        message,
        start: { line, column },
      }),
    ]),
  });
  expect(await call('format', 'html', source)).toMatchObject({
    status: 400,
    body: { error: 'Cannot format code with syntax errors' },
  });
});

test.each([
  'django-admin-fieldset.html',
  'taslab-partners.html',
  'gbe-base.html',
  'baleen-tiles.html',
  'toha-education.html',
  'papermod-header.html',
  'github-toc-layout.html',
  'doks-single.html',
  'doks-header.html',
  'toha-post-series.html',
])('accepts template markup in %s', async (file) => {
  const source = readFileSync(path.resolve(import.meta.dirname, '../fixtures/oss', file), 'utf8');
  const response = await call('lint', 'html', source);
  expect(response).toMatchObject({ status: 200, body: { result: expect.any(Array) } });
  expect(response.body).not.toMatchObject({
    result: expect.arrayContaining([expect.objectContaining({ rule: 'syntax-error' })]),
  });
  expect(await format('html', source)).toBeTypeOf('string');
});
