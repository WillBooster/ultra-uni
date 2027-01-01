import { expect, test } from 'vitest';

import { readTranscript } from '../../bench/lib/session.ts';

const condition = {
  name: 'oxc',
  lint: 'npx oxlint --format agent src',
  format: 'npx oxfmt src',
  toolchain: '',
  configuration: {},
  fingerprint: '',
} as const;

/** The CLI repeats the running totals in `modelUsage` and `total_cost_usd`, but `num_turns` covers one result. */
function result(turns: number, cacheRead: number, cost: number, denied: string[]): string {
  const modelUsage = {
    main: { inputTokens: 10, outputTokens: 20, cacheReadInputTokens: cacheRead, cacheCreationInputTokens: 30 },
    helper: { inputTokens: 1, outputTokens: 2, cacheReadInputTokens: 0, cacheCreationInputTokens: 3 },
  };
  return JSON.stringify({
    type: 'result',
    subtype: 'success',
    is_error: false,
    num_turns: turns,
    total_cost_usd: cost,
    modelUsage,
    permission_denials: denied.map((id) => ({ tool_use_id: id })),
  });
}

test('adds the responses after the last result of a killed session, whose last event is cut off', () => {
  const usage = { input_tokens: 1, cache_read_input_tokens: 2, cache_creation_input_tokens: 3, output_tokens: 4 };
  const response = JSON.stringify({ type: 'assistant', message: { id: 'b', usage } });
  const first = result(3, 1000, 0.01, []);
  expect(readTranscript(`${first}\n{"type":"assis`, condition, 'timeout').costUsd).toBeUndefined();
  for (const ending of ['killed', 'exited'] as const) {
    expect(readTranscript(`${first}\n{"type":"assis`, condition, ending)).toMatchObject({
      end: 'infrastructure',
      costUsd: undefined,
    });
  }
  const transcript = [first, response, response, '{"type":"assis'].join('\n');
  expect(readTranscript(transcript, condition, 'timeout')).toMatchObject({
    end: 'limit',
    turns: 4,
    tokens: { input: 12, cacheRead: 1002, cacheWrite: 36, output: 26 },
    costUsd: undefined,
  });
});

test('accepts only an error as the final result of a failed process', () => {
  const success = result(3, 1000, 0.01, []);
  expect(readTranscript(success, condition, 'failed')).toMatchObject({ end: 'infrastructure', costUsd: undefined });
  const limit = { ...(JSON.parse(success) as object), subtype: 'error_max_turns', is_error: true };
  expect(readTranscript(JSON.stringify(limit), condition, 'failed')).toMatchObject({ end: 'limit', costUsd: 0.01 });
});

test('does not count a session that never reached the model', () => {
  const failure = { ...(JSON.parse(result(0, 0, 0, [])) as object), is_error: true, modelUsage: {} };
  expect(readTranscript(JSON.stringify(failure), condition, 'exited')).toMatchObject({ end: 'infrastructure' });
  const refusal = JSON.stringify({ ...failure, startup_failure_reason: 'config_file_invalid' });
  expect(() => readTranscript(refusal, condition, 'exited')).toThrow('config_file_invalid');
});

test('reports the cost of a killed session as unknown', () => {
  expect(readTranscript('', condition, 'timeout')).toMatchObject({ end: 'limit', costUsd: undefined });
});

test('counts a session with several results once and in full', () => {
  const transcript = [result(26, 1000, 0.012, ['a']), result(1, 1500, 0.013, [])].join('\n');
  expect(readTranscript(transcript, condition, 'exited')).toMatchObject({
    end: 'completed',
    turns: 27,
    tokens: { input: 11, cacheRead: 1500, cacheWrite: 33, output: 22 },
    costUsd: 0.013,
    deniedCalls: 1,
  });
});
