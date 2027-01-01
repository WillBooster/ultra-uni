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

test('reports the cost of a killed session as unknown', () => {
  expect(readTranscript('', condition, true)).toMatchObject({ end: 'limit', costUsd: undefined });
});

test('counts a session with several results once and in full', () => {
  const transcript = [result(26, 1000, 0.012, ['a']), result(1, 1500, 0.013, [])].join('\n');
  expect(readTranscript(transcript, condition, false)).toMatchObject({
    end: 'completed',
    turns: 27,
    tokens: { input: 11, cacheRead: 1500, cacheWrite: 33, output: 22 },
    costUsd: 0.013,
    deniedCalls: 1,
  });
});
