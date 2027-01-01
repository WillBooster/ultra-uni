import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

import { z } from 'zod';

import type { Condition } from './condition.ts';
import type { Task } from './task.ts';
import { benchDirectory, gitEnvironment } from './workspace.ts';

export interface Limits {
  model: string;
  effort: string;
  maxTurns: number;
  maxBudgetUsd: number;
  timeoutMs: number;
}

export interface Tokens {
  input: number;
  cacheRead: number;
  cacheWrite: number;
  output: number;
}

export interface SessionResult {
  /** How the session ended. Only `infrastructure` says nothing about the agent or the tools. */
  end: 'completed' | 'limit' | 'infrastructure';
  detail: string;
  tokens: Tokens;
  costUsd: number;
  turns: number;
  durationMs: number;
  lintRuns: number;
  formatRuns: number;
  /** Characters that commands running one of the tools printed. */
  toolOutputLength: number;
  deniedCalls: number;
  /** The transcript names this repository, so the agent may have seen a check. */
  exposed: boolean;
}

const modelUsageSchema = z.object({
  inputTokens: z.number(),
  outputTokens: z.number(),
  cacheReadInputTokens: z.number(),
  cacheCreationInputTokens: z.number(),
});

const initSchema = z.object({
  type: z.literal('system'),
  subtype: z.literal('init'),
  model: z.string(),
  tools: z.array(z.string()),
  mcp_servers: z.array(z.unknown()),
  slash_commands: z.array(z.unknown()),
  skills: z.array(z.unknown()),
  claude_code_version: z.string(),
});

const resultSchema = z.object({
  type: z.literal('result'),
  subtype: z.string(),
  is_error: z.boolean(),
  api_error_status: z.number().nullish(),
  terminal_reason: z.string().nullish(),
  num_turns: z.number(),
  total_cost_usd: z.number(),
  modelUsage: z.record(z.string(), modelUsageSchema),
  permission_denials: z.array(z.object({ tool_use_id: z.string() })),
});

const responseSchema = z.object({
  type: z.literal('assistant'),
  message: z.object({
    id: z.string(),
    usage: z.object({
      input_tokens: z.number(),
      cache_read_input_tokens: z.number(),
      cache_creation_input_tokens: z.number(),
      output_tokens: z.number(),
    }),
  }),
});

const contentSchema = z.object({
  type: z.enum(['assistant', 'user']),
  message: z.object({ content: z.union([z.string(), z.array(z.looseObject({ type: z.string() }))]) }),
});
const bashCallSchema = z.object({
  type: z.literal('tool_use'),
  id: z.string(),
  name: z.literal('Bash'),
  input: z.object({ command: z.string() }),
});
const toolResultSchema = z.object({ type: z.literal('tool_result'), tool_use_id: z.string(), content: z.unknown() });

const agentTools = ['Bash', 'Edit', 'Read', 'Write'];

export function promptFor(task: Task, condition: Condition): string {
  return task.prompt.replaceAll('{lint}', condition.lint).replaceAll('{format}', condition.format);
}

/**
 * Leaves out the settings of the person who runs the benchmark: memory files, settings, hooks, skills, plugins and
 * MCP servers. The sandbox confines commands to the workspace without the network, and hides the checks.
 */
export function claudeArguments(prompt: string, limits: Limits): string[] {
  const settings = {
    sandbox: {
      enabled: true,
      autoAllowBashIfSandboxed: true,
      allowUnsandboxedCommands: false,
      filesystem: { denyRead: [path.dirname(benchDirectory)] },
    },
    // Without the rule, Claude Code denies some sandboxed commands by their syntax, which would favor one condition.
    permissions: { allow: ['Bash'], deny: [`Read(/${path.dirname(benchDirectory)}/**)`] },
  };
  return [
    '--print',
    prompt,
    '--safe-mode',
    '--setting-sources=',
    '--strict-mcp-config',
    '--disable-slash-commands',
    '--no-session-persistence',
    '--permission-mode=acceptEdits',
    '--permission-prompts=none',
    `--settings=${JSON.stringify(settings)}`,
    `--tools=${agentTools.join(',')}`,
    `--model=${limits.model}`,
    `--effort=${limits.effort}`,
    `--max-turns=${limits.maxTurns}`,
    `--max-budget-usd=${limits.maxBudgetUsd}`,
    '--output-format=stream-json',
    '--verbose',
  ];
}

/** A session started from another session would inherit its effort level, identifiers and entry point. */
export function claudeEnvironment(workspace: string): NodeJS.ProcessEnv {
  const inherited = Object.entries(process.env).filter(([name]) => !/^(?:CLAUDE|ANTHROPIC_|AI_AGENT$)/u.test(name));
  return {
    ...Object.fromEntries(inherited),
    ...gitEnvironment,
    CLAUDE_CODE_DISABLE_AUTO_MEMORY: '1',
    // Sessions must not find the temporary files of each other. Claude Code ignores a path of more than about 30
    // characters here and uses a directory that all sessions share.
    CLAUDE_CODE_TMPDIR: path.join(workspace, '..', 't'),
    DISABLE_AUTOUPDATER: '1',
    npm_config_update_notifier: 'false',
  };
}

export async function runSession(
  task: Task,
  condition: Condition,
  workspace: string,
  transcript: string,
  limits: Limits
): Promise<SessionResult> {
  const startedAt = Date.now();
  const log = fs.openSync(transcript, 'w');
  const child = spawn('claude', claudeArguments(promptFor(task, condition), limits), {
    cwd: workspace,
    env: claudeEnvironment(workspace),
    stdio: ['ignore', log, log],
  });
  const timer = setTimeout(() => child.kill('SIGKILL'), limits.timeoutMs);
  let timedOut = false;
  timer.unref();
  await new Promise<void>((resolve, reject) => {
    child.once('error', reject);
    child.once('close', (_code, signal) => {
      timedOut = signal === 'SIGKILL';
      resolve();
    });
  });
  clearTimeout(timer);
  fs.closeSync(log);
  const text = fs.readFileSync(transcript, 'utf8');
  return { ...readTranscript(text, condition, timedOut), durationMs: Date.now() - startedAt };
}

export function readTranscript(
  text: string,
  condition: Condition,
  timedOut: boolean
): Omit<SessionResult, 'durationMs'> {
  const events = text.split('\n').flatMap((line): unknown[] => (line.startsWith('{') ? [JSON.parse(line)] : []));
  const init = events.flatMap((event) => initSchema.safeParse(event).data ?? [])[0];
  if (init) assertIsolated(init);
  const result = events.flatMap((event) => resultSchema.safeParse(event).data ?? []).at(-1);
  return {
    ...classifyEnd(result, timedOut),
    tokens: countTokens(events, result),
    costUsd: result?.total_cost_usd ?? 0,
    turns: result?.num_turns ?? 0,
    deniedCalls: result?.permission_denials.length ?? 0,
    exposed: text.includes(benchDirectory),
    ...measureToolUse(events, condition, new Set(result?.permission_denials.map((denial) => denial.tool_use_id))),
  };
}

function countTokens(events: unknown[], result: z.infer<typeof resultSchema> | undefined): Tokens {
  const tokens = { input: 0, cacheRead: 0, cacheWrite: 0, output: 0 };
  if (result) {
    for (const usage of Object.values(result.modelUsage)) {
      tokens.input += usage.inputTokens;
      tokens.cacheRead += usage.cacheReadInputTokens;
      tokens.cacheWrite += usage.cacheCreationInputTokens;
      tokens.output += usage.outputTokens;
    }
    return tokens;
  }
  // A session that timed out has no totals. Several events can carry the usage of one response.
  const responses = new Map(
    events.flatMap((event) => {
      const message = responseSchema.safeParse(event).data?.message;
      return message ? [[message.id, message.usage] as const] : [];
    })
  );
  for (const usage of responses.values()) {
    tokens.input += usage.input_tokens;
    tokens.cacheRead += usage.cache_read_input_tokens;
    tokens.cacheWrite += usage.cache_creation_input_tokens;
    tokens.output += usage.output_tokens;
  }
  return tokens;
}

function assertIsolated(init: z.infer<typeof initSchema>): void {
  const extras = [...init.mcp_servers, ...init.slash_commands, ...init.skills];
  if (extras.length > 0 || init.tools.toSorted().join(',') !== agentTools.join(',')) {
    throw new Error(`The session is not isolated: ${JSON.stringify(init)}`);
  }
}

function classifyEnd(
  result: z.infer<typeof resultSchema> | undefined,
  timedOut: boolean
): Pick<SessionResult, 'end' | 'detail'> {
  if (timedOut) return { end: 'limit', detail: 'timeout' };
  if (!result) return { end: 'infrastructure', detail: 'no result' };
  const detail = [result.subtype, result.terminal_reason, result.api_error_status].filter(Boolean).join(' ');
  if (result.api_error_status || result.terminal_reason === 'api_error') return { end: 'infrastructure', detail };
  return { end: result.is_error ? 'limit' : 'completed', detail };
}

function measureToolUse(
  events: unknown[],
  condition: Condition,
  denied: Set<string>
): Pick<SessionResult, 'lintRuns' | 'formatRuns' | 'toolOutputLength'> {
  const [lintTool, formatTool] = [condition.lint, condition.format].map((command) => command.replace(/ src$/u, ''));
  const toolCalls = new Set<string>();
  const use = { lintRuns: 0, formatRuns: 0, toolOutputLength: 0 };
  for (const event of events) {
    const content = contentSchema.safeParse(event).data?.message.content;
    for (const block of Array.isArray(content) ? content : []) {
      const call = bashCallSchema.safeParse(block).data;
      if (call && !denied.has(call.id)) {
        const lints = call.input.command.includes(lintTool ?? '');
        const formats = call.input.command.includes(formatTool ?? '');
        if (lints) use.lintRuns++;
        if (formats) use.formatRuns++;
        if (lints || formats) toolCalls.add(call.id);
      }
      const result = toolResultSchema.safeParse(block).data;
      if (result && toolCalls.has(result.tool_use_id)) {
        use.toolOutputLength +=
          typeof result.content === 'string' ? result.content.length : JSON.stringify(result.content).length;
      }
    }
  }
  return use;
}
