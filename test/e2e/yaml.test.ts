import { readFileSync } from 'node:fs';
import path from 'node:path';

import { expect, test } from 'vitest';

import { call, format } from '../helpers/worker';

test('indents nested YAML collections and keeps tags, anchors, aliases and the document stream', async () => {
  const source = `---
defaults: &defaults {enabled: true,ports: [80,443]}
services:
-   name: !!str 01
    settings: *defaults    # inherited
...
---
健康: "yes"
`;
  const expected = `---
defaults: &defaults { enabled: true, ports: [80, 443] }
services:
  - name: !!str 01
    settings: *defaults # inherited
...
---
健康: "yes"
`;
  expect(await format('yaml', source)).toBe(expected);
  expect(await format('yaml', expected)).toBe(expected);
});

test('aligns YAML headings with the keys that follow a sequence', async () => {
  const file = path.join(import.meta.dirname, '..', 'fixtures', 'oss', 'helm-charts-modbus-values.yaml');
  const formatted = await format('yaml', readFileSync(file, 'utf8'));
  expect(formatted).toContain(
    '\n        metricType: gauge\n\n## The prometheus operator serviceMonitor for modbus\nserviceMonitor:'
  );
  expect(formatted).toContain(
    '\n          - "1"\n  ## configurations common for all above endpoints:\n  endpointsCommonConfig:'
  );
});

test('keeps multiline YAML scalars stable inside broken flow mappings', async () => {
  const file = path.join(import.meta.dirname, '..', 'fixtures', 'oss', 'cloud-custodian-namespace.yaml');
  const formatted = await format('yaml', readFileSync(file, 'utf8'));
  if (typeof formatted !== 'string') throw new Error('Expected formatted YAML');
  expect(formatted).toContain('\n      body: {\n        string:');
  expect(formatted).toContain("\n          '\n      }");
  expect(await format('yaml', formatted)).toBe(formatted);
});

test('normalizes CRLF inside YAML block scalars with the surrounding file', async () => {
  const file = path.join(import.meta.dirname, '..', 'fixtures', 'oss', 'azure-pipelines-react.yml');
  const source = readFileSync(file, 'utf8').replaceAll('\n', '\r\n');
  const formatted = await format('yaml', source);
  expect(formatted).toContain('\n');
  expect(formatted).not.toContain('\r\n');
});

test('keeps whitespace and hash signs inside YAML block scalars', async () => {
  const source = 'job:\n    script: |-\n      # input  \n      run\n    # configuration\n    retry:  yes\n';
  expect(await format('yaml', source)).toBe(
    'job:\n  script: |-\n    # input  \n    run\n  # configuration\n  retry: yes\n'
  );
  expect(await call('measure', 'yaml', source)).toEqual({
    status: 200,
    body: { result: { lines: { total: 6, code: 5, comment: 1, blank: 0 } } },
  });
  expect(await call('lint', 'yaml', source)).toEqual({ status: 200, body: { result: [] } });
});

test('breaks a long YAML flow sequence at entry boundaries', async () => {
  const first = 'a'.repeat(70);
  const second = 'b'.repeat(55);
  const expected = `settings: [\n  ${first},\n  ${second}\n]\n`;
  expect(await format('yaml', `settings: [${first},${second}]`)).toBe(expected);
  expect(await format('yaml', expected)).toBe(expected);
});

test('reads YAML token boundaries after repeated byte order marks', async () => {
  const source = '\uFEFF\uFEFF\uFEFF\u008511_*\uFEFF2}]\u0085日[';
  expect(await format('yaml', source)).toBe(source + '\n');
});

test.each(['build: [linux, macos', '[3日本a,!,\uFEFF\u0085,a&>2'])(
  'rejects incomplete YAML flow lists',
  async (source) => {
    expect(await call('format', 'yaml', source)).toMatchObject({ status: 400 });
    expect(await call('lint', 'yaml', source)).toMatchObject({
      status: 200,
      body: { result: [{ rule: 'syntax-error' }] },
    });
  }
);

test.each(['settings.yaml', '.github/workflows/test.yml'])('detects %s as YAML', async (file) => {
  expect(await call('detectLanguage', file, '')).toMatchObject({ status: 200, body: { result: 'yaml' } });
});
