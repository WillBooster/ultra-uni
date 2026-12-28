import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';

import { expect, test, vi } from 'vitest';

import { call, withFreshWorker } from '../helpers/worker';

vi.setConfig({ testTimeout: 30_000 });

const overBudget = { status: 400, body: { error: 'Worker memory budget exceeded' } };
const calls = 180_000;
const source = 'n();'.repeat(calls) + 'debugger;';

test('the Worker can return a large grammar tree with many anonymous tokens', async () => {
  const input = readFileSync(new URL('../fixtures/oss/mail-address_lists_parser.rb', import.meta.url), 'utf8');
  expect(await call('syntaxTree', 'ruby', input)).toMatchObject({
    status: 200,
    body: { result: expect.stringContaining('(program') },
  });
});

test.each(['format', 'lint', 'measure', 'fix', 'syntaxTree'])(
  'cancels an oversized %s parse and starts the next Worker call from scratch',
  async (operation) => {
    expect(await call(operation, 'javascript', source)).toEqual(overBudget);
    expect(await call('lint', 'javascript', 'debugger;')).toMatchObject({
      status: 200,
      body: { result: [{ rule: 'no-debugger' }] },
    });
  }
);

test('the Worker rejects a layout that would outgrow a stylesheet it can lint', async () => {
  const css = '.a{b:c}'.repeat(200_000);
  expect(await call('format', 'css', css)).toEqual(overBudget);
  expect(await call('lint', 'css', css)).toEqual({ status: 200, body: { result: [] } });
});

test('the Worker reports an exhausted syntax builder instead of partial line metrics', async () => {
  expect(await call('measure', 'css', '.a{b:c}'.repeat(450_000))).toEqual(overBudget);
  // After cancellation, Wasm retains pages that cannot hold the JS result.
  expect(await call('lint', 'javascript', 'debugger;'.repeat(120_000))).toEqual(overBudget);
  expect(await call('syntaxTree', 'json', `[${'{"k":0},'.repeat(225_000)}0]`)).toEqual(overBudget);
  expect(await call('measure', 'css', '.a{b:c}')).toMatchObject({
    status: 200,
    body: { result: { lines: { code: 1 } } },
  });
});

test('the Worker budgets the diagnostics that the caller will receive', async () => {
  const warnings = 'debugger;'.repeat(150_000);
  expect(await call('lint', 'javascript', warnings)).toEqual(overBudget);
  expect(await call('lint', 'javascript', warnings, { rules: { 'no-debugger': 'off' } })).toEqual({
    status: 200,
    body: { result: [] },
  });
});

test('the Worker budgets analysis after a dense program parses', async () => {
  const statements = 'debugger;'.repeat(300_000);
  for (const operation of ['measureSummary', 'measure', 'measureDetailed']) {
    expect(await call(operation, 'javascript', statements)).toMatchObject({
      status: 200,
      body: { result: { ncss: 300_000 } },
    });
  }
  expect(await call('lint', 'javascript', statements)).toEqual(overBudget);
  expect(await call('lint', 'javascript', 'debugger;')).toMatchObject({
    status: 200,
    body: { result: [{ rule: 'no-debugger' }] },
  });
});

test('the Worker bounds the metrics stack on long concatenations', async () => {
  const sum = "'a'+".repeat(135_000) + "'b';";
  const large = await call('measure', 'javascript', sum);
  if (large.status === 200) {
    expect(large.body).toMatchObject({ result: { ncss: 1 } });
  } else {
    expect(large).toEqual(overBudget);
  }
  expect(await call('measure', 'javascript', 'x;')).toMatchObject({
    status: 200,
    body: { result: { ncss: 1 } },
  });
});

test('the Worker measures a dense table that several configurations share', async () => {
  const table = `static const char table[] = {${'1,'.repeat(125_000)}0};\n`;
  expect(
    await call('measure', 'c', ['A', 'B', 'C'].map((name) => conditionalFunction(name)).join('') + table)
  ).toMatchObject({
    status: 200,
    body: { result: { functionCount: 3 } },
  });
});

test('many configurations of a short file leave the Worker memory for a long one', () =>
  withFreshWorker(async (invoke) => {
    const arms = Array.from({ length: 151 }, (_, i) => `${i === 0 ? '#if' : '#elif'} X == ${i}\nreturn ${i};\n`);
    const code = `int f(void) {\n${arms.join('')}#endif\nreturn -1;\n}\n#ifdef A\nint x;\n#else\nint y;\n#endif\n`;
    const table = `static const char table[] = {${'1,'.repeat(1800)}0};\n`;
    expect(await invoke('measure', 'c', code + table)).toMatchObject({ status: 200 });
    expect(await invoke('measure', 'text', 'word '.repeat(7_800_000))).toMatchObject({ status: 200 });
  }));

test('the Worker measures a long comment beside many configurations', async () => {
  const arms = Array.from({ length: 128 }, (_, i) => `${i === 0 ? '#if' : '#elif'} X == ${i}\nb${i}();\n`);
  const code = `void f(void) {\n${arms.join('')}#endif\n}\n#ifdef A\nint x;\n#else\nint y;\n#endif\n`;
  expect(await call('measure', 'c', `/*${' comment'.repeat(125_000)} */\n${code}`)).toMatchObject({
    status: 200,
    body: { result: { functionCount: 1 } },
  });
});

test('the Worker recovers after a large dispatch table exhausts memory', async () => {
  const table = `const handlers=[${'()=>0,'.repeat(200_000)}];`;
  expect(await call('measure', 'javascript', table)).toEqual(overBudget);
  expect(await call('measure', 'javascript', 'const handlers=[()=>0,()=>1];')).toMatchObject({
    status: 200,
    body: { result: { functionCount: 2 } },
  });
});

test('top-level PHP statements contribute one executable entry point', async () => {
  const statements = 'echo 1;'.repeat(120_000);
  const larger = await call('measure', 'php', '<?php ' + statements + statements);
  if (larger.status === 200) {
    expect(larger.body).toMatchObject({ result: { cyclomaticComplexity: 1, ncss: 240_000 } });
  } else {
    expect(larger).toEqual(overBudget);
  }
  expect(await call('measure', 'php', '<?php ' + statements)).toMatchObject({
    status: 200,
    body: { result: { cyclomaticComplexity: 1, ncss: 120_000 } },
  });
});

test.each(['html', 'markdown'])(
  'the Worker budgets an embedded stylesheet while the outer %s document is live',
  (language) =>
    withFreshWorker(async (invoke) => {
      const css = `.a{background:url(data:image/png;base64,${'A'.repeat(13_500_000)})}`;
      const input = language === 'html' ? `<style>${css}</style>` : `~~~css\n${css}\n~~~\n`;
      expect(await invoke('format', language, input)).toEqual(overBudget);
      expect(await invoke('format', 'text', 'x')).toEqual({ status: 200, body: { result: 'x\n' } });
    })
);

test('cancelled JSON does not keep pushing nested array frames', () =>
  withFreshWorker(async (invoke) => {
    const depth = 8_500_000;
    expect(await invoke('measure', 'json', '['.repeat(depth) + '0' + ']'.repeat(depth))).toEqual(overBudget);
    expect(await invoke('measure', 'json', '[0]')).toMatchObject({ status: 200 });
  }));

test('the Worker checks output growth from indentation', async () => {
  const row = `[${'0,'.repeat(500_000)}0]`;
  const nested = '['.repeat(64) + row + ']'.repeat(64);
  expect(await call('format', 'json', nested)).toEqual(overBudget);
  expect(await call('format', 'json', row)).toMatchObject({ status: 200 });
});

test('the Worker recovers after grouped or separately attached comments exhaust memory', async () => {
  const comments = '// 12345,\n'.repeat(800_000);
  expect(await call('format', 'jsonc', `[\n${comments}0]`)).toEqual(overBudget);
  const annotated = '0, // abc\n'.repeat(250_000);
  expect(await call('format', 'jsonc', `[\n${annotated}0]`)).toEqual(overBudget);
  expect(await call('format', 'jsonc', '// keep\n0')).toEqual({
    status: 200,
    body: { result: '// keep\n0\n' },
  });
});

test('the same values can fit as JSON5 while JSON diagnostics exceed the budget', async () => {
  const bytes = `[${'0xff,'.repeat(1_100_000)}0]`;
  expect(await call('measure', 'json', bytes)).toEqual(overBudget);
  expect(await call('measure', 'json5', bytes)).toMatchObject({ status: 200 });
});

test('the Worker budgets YAML flow layout separately from parsing', async () => {
  const sequence = `[${'1,'.repeat(2_200_000)}1]`;
  expect(await call('measure', 'yaml', sequence)).toMatchObject({ status: 200 });
  expect(await call('format', 'yaml', sequence)).toEqual(overBudget);
  expect(await call('format', 'yaml', '[1,2]')).toEqual({
    status: 200,
    body: { result: '[1, 2]\n' },
  });
});

test('the Worker streams YAML literals when checking trailing whitespace', async () => {
  const source = `[${'"x",'.repeat(2_100_000)}"a  \n b"] \n`;
  expect(await call('lint', 'yaml', source)).toMatchObject({
    status: 200,
    body: { result: [{ rule: 'trailing-whitespace', start: { line: 2 } }] },
  });
});

test('the Worker handles long prose after oversized Markdown lists and paragraphs', async () => {
  const list = '- item\n'.repeat(1_000_000);
  expect(await call('format', 'markdown', list)).toEqual(overBudget);
  expect(await call('measure', 'markdown', 'x\n\n'.repeat(1_000_000))).toEqual(overBudget);
  expect(await call('measure', 'markdown', 'x'.repeat(list.length))).toMatchObject({ status: 200 });
});

test('the Worker counts table cells even when rows omit trailing columns', async () => {
  const table = `|${'x|'.repeat(32)}\n|${'---|'.repeat(32)}\n${'|x|\n'.repeat(3000)}\n`;
  expect(await call('format', 'markdown', table.repeat(24))).toEqual(overBudget);
  const nested = '100. item\r\r     ' + table.trimEnd().replaceAll('\n', '\r     ') + '\r\r';
  expect(await call('measure', 'markdown', nested.repeat(24))).toEqual(overBudget);
  expect(await call('format', 'markdown', table)).toMatchObject({ status: 200 });
});

const stressList = initializerList(200_000);
const suffix = 'int inspect(int x) { if (x) return x; return 0; }\n';
const complexity = { cyclomaticComplexity: 2, cognitiveComplexity: 1 };
const listMetrics = {
  ...complexity,
  ncss: 5,
  functions: [{ ...complexity, ncss: 4, start: { line: 2, column: 1 }, end: { line: 2, column: 50 } }],
};

test('the Worker formats an initializer list with more than a million tokens', async () => {
  const list = `int data[] = {${'0,'.repeat(800_000)}};\n`;
  expect(await call('format', 'cpp', list)).toMatchObject({ status: 200 });
});

test('the Worker budgets C++ token layout without requiring a full parse', async () => {
  expect(await call('format', 'cpp', initializerList(400_000))).toEqual(overBudget);
  expect(await call('format', 'cpp', stressList)).toMatchObject({ status: 200 });
});

test('the Worker can measure a long initializer list after a larger request', { timeout: 60_000 }, async () => {
  const larger = await call('measure', 'cpp', stressList + suffix);
  if (larger.status === 200) {
    expect(larger.body).toMatchObject({ result: listMetrics });
  } else {
    expect(larger).toEqual(overBudget);
  }
  expect(await call('measure', 'cpp', initializerList(100_000) + suffix)).toMatchObject({
    status: 200,
    body: { result: listMetrics },
  });
});

function conditionalFunction(name: string): string {
  return `#if ${name}\nint f_${name}(int x) {\n#ifdef INNER_${name}\n  return 1;\n#endif\n  return x;\n}\n#endif\n`;
}

function initializerList(count: number): string {
  return `char data[] = {${'char(83),'.repeat(count)}};\n`;
}

test.each([
  { language: 'javascript', input: source, expected: { ncss: calls + 1 } },
  { language: 'cpp', input: stressList + suffix, expected: listMetrics },
])(
  'Node measures large $language files without the Worker budget',
  { timeout: 60_000 },
  ({ language, input, expected }) => {
    const script = `
    import { readFileSync } from 'node:fs';
    import { measure } from './dist/node.js';
    process.stdout.write(JSON.stringify(measure(process.argv[1], readFileSync(0, 'utf8'))));
  `;
    const result = execFileSync('node', ['--input-type=module', '--eval', script, language], {
      input,
      encoding: 'utf8',
      timeout: 60_000,
      killSignal: 'SIGKILL',
    });
    expect(JSON.parse(result)).toMatchObject(expected);
  }
);
