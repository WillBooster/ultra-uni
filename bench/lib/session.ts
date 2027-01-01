import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

import { z } from 'zod';

import type { Condition } from './condition.ts';
import type { Task } from './task.ts';
import { benchDirectory, gitEnvironment, repositoryDirectory } from './workspace.ts';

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
  /** Unknown if the session was killed before it reported its last result. */
  costUsd?: number;
  /** Unknown if the session ended before it began. */
  claudeVersion?: string;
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
  startup_failure_reason: z.string().nullish(),
  num_turns: z.number(),
  total_cost_usd: z.number(),
  modelUsage: z.record(z.string(), modelUsageSchema),
  permission_denials: z.array(z.object({ tool_use_id: z.string() })),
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

/** How the process of a session ended: with exit code 0, with another one, after the interrupt at the time limit, or by a signal. */
type Ending = 'exited' | 'failed' | 'timeout' | 'killed';

const interruptGraceMs = 30_000;
const agentTools = ['Bash', 'Edit', 'Read', 'Write'];

export function promptFor(task: Task, condition: Condition): string {
  return task.prompt.replaceAll('{lint}', condition.lint).replaceAll('{format}', condition.format);
}

/**
 * Leaves out the settings of the person who runs the benchmark: memory files, settings, hooks, skills, plugins and
 * MCP servers. The sandbox confines commands to the directory of the session without the network. It hides the checks,
 * the workspaces of other sessions and the home directory, where a package cache can hold the upstream files.
 */
export function claudeArguments(prompt: string, workspace: string, limits: Limits): string[] {
  const sessionDirectory = path.dirname(workspace);
  const settings = {
    sandbox: {
      enabled: true,
      autoAllowBashIfSandboxed: true,
      allowUnsandboxedCommands: false,
      filesystem: {
        denyRead: [os.homedir(), repositoryDirectory, path.dirname(sessionDirectory)],
        allowRead: [sessionDirectory, findNodeDirectory()],
      },
    },
    // Without the rule, Claude Code denies some sandboxed commands by their syntax, which would favor one condition.
    permissions: { allow: ['Bash'] },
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
    PATH: [path.join(findNodeDirectory(), 'bin'), '/usr/bin', '/bin', '/usr/sbin', '/sbin'].join(path.delimiter),
    CLAUDE_CODE_DISABLE_BACKGROUND_TASKS: '1',
    CLAUDE_CODE_DISABLE_AUTO_MEMORY: '1',
    // Sessions must not find the temporary files of each other. Claude Code ignores a path of more than about 30
    // characters here and uses a directory that all sessions share.
    CLAUDE_CODE_TMPDIR: path.join(workspace, '..', 't'),
    DISABLE_AUTOUPDATER: '1',
    // Git warns in the output of its commands about an ignore file that it may not read.
    XDG_CONFIG_HOME: path.join(workspace, '..', 't'),
    npm_config_cache: path.join(workspace, '..', 't', 'npm'),
    npm_config_update_notifier: 'false',
    npm_config_userconfig: '/dev/null',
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
  const log = fs.openSync(transcript, 'wx');
  const child = spawn(findProgram('claude'), claudeArguments(promptFor(task, condition), workspace, limits), {
    cwd: workspace,
    env: claudeEnvironment(workspace),
    stdio: ['ignore', log, log],
  });
  let isInterrupted = false;
  // Only Claude Code knows the usage of a session, and it reports it when it is interrupted, but not when it is killed.
  const interrupt = setTimeout(() => {
    isInterrupted = true;
    child.kill('SIGINT');
  }, limits.timeoutMs);
  const kill = setTimeout(() => child.kill('SIGKILL'), limits.timeoutMs + interruptGraceMs);
  const ending = await new Promise<Ending>((resolve, reject) => {
    child.once('error', reject);
    child.once('close', (code, signal) => {
      if (signal) resolve('killed');
      else if (isInterrupted) resolve('timeout');
      else resolve(code === 0 ? 'exited' : 'failed');
    });
  });
  clearTimeout(interrupt);
  clearTimeout(kill);
  fs.closeSync(log);
  const text = fs.readFileSync(transcript, 'utf8');
  return { ...readTranscript(text, condition, ending), durationMs: Date.now() - startedAt };
}

export function readTranscript(text: string, condition: Condition, ending: Ending): Omit<SessionResult, 'durationMs'> {
  const events = parseEvents(text);
  const init = events.flatMap((event) => initSchema.safeParse(event).data ?? [])[0];
  if (init) assertIsolated(init);
  // A session can report several results. Usage and cost are running totals, and the rest covers one result.
  const results = events.flatMap((event) => resultSchema.safeParse(event).data ?? []);
  const last = resultSchema.safeParse(events.at(-1)).data;
  // Without an interrupt, Claude Code exits with an error code exactly when its final result is an error.
  const hasFinished = ending === 'exited' || ending === 'timeout' || (ending === 'failed' && last?.is_error);
  const final = hasFinished ? last : undefined;
  if (final?.startup_failure_reason) throw new Error(`Claude Code did not start: ${final.startup_failure_reason}`);
  const denied = new Set(results.flatMap((one) => one.permission_denials.map((denial) => denial.tool_use_id)));
  return {
    ...classifyEnd(final, ending),
    tokens: final ? countTokens(final) : { input: 0, cacheRead: 0, cacheWrite: 0, output: 0 },
    costUsd: final?.total_cost_usd,
    claudeVersion: init?.claude_code_version,
    turns: results.reduce((total, one) => total + one.num_turns, 0),
    deniedCalls: denied.size,
    exposed: text.includes(benchDirectory),
    ...measureToolUse(events, condition, denied),
  };
}

function findNodeDirectory(): string {
  // The program in PATH can be the shim of a version manager.
  return path.resolve(execFileSync('node', ['-p', 'process.execPath'], { encoding: 'utf8' }).trim(), '..', '..');
}

export function readClaudeVersion(): string {
  return execFileSync(findProgram('claude'), ['--version'], { encoding: 'utf8' }).split(' ')[0] ?? '';
}

export function findProgram(name: string): string {
  return execFileSync('sh', ['-c', `command -v ${name}`], { encoding: 'utf8' }).trim();
}

/** A session that was interrupted can end with half an event, which becomes `undefined`. */
function parseEvents(text: string): unknown[] {
  const lines = text.split('\n').filter((line) => line.startsWith('{'));
  return lines.flatMap((line, index): unknown[] => {
    try {
      return [JSON.parse(line)];
    } catch (error) {
      if (index === lines.length - 1) return [undefined];
      throw error;
    }
  });
}

function countTokens({ modelUsage }: z.infer<typeof resultSchema>): Tokens {
  const tokens = { input: 0, cacheRead: 0, cacheWrite: 0, output: 0 };
  for (const usage of Object.values(modelUsage)) {
    tokens.input += usage.inputTokens;
    tokens.cacheRead += usage.cacheReadInputTokens;
    tokens.cacheWrite += usage.cacheCreationInputTokens;
    tokens.output += usage.outputTokens;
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
  ending: Ending
): Pick<SessionResult, 'end' | 'detail'> {
  if (!result) return { end: 'infrastructure', detail: `${ending} without a final result` };
  const detail = [result.subtype, result.terminal_reason, result.api_error_status].filter(Boolean).join(' ');
  if (Object.keys(result.modelUsage).length === 0) return { end: 'infrastructure', detail };
  if (ending === 'timeout') return { end: 'limit', detail: 'timeout' };
  if (result.api_error_status || result.terminal_reason === 'api_error') {
    return { end: 'infrastructure', detail };
  }
  return { end: result.is_error ? 'limit' : 'completed', detail };
}

function measureToolUse(
  events: unknown[],
  condition: Condition,
  denied: Set<string>
): Pick<SessionResult, 'lintRuns' | 'formatRuns' | 'toolOutputLength'> {
  const [lintTool, formatTool] = [condition.lint, condition.format].map((command) =>
    command.replace(/ (?:-|src\b).*$/u, '')
  );
  const blocks = events.flatMap((event) => {
    const content = contentSchema.safeParse(event).data?.message.content;
    return Array.isArray(content) ? content : [];
  });
  const calls = blocks
    .flatMap((block) => bashCallSchema.safeParse(block).data ?? [])
    .filter((call) => !denied.has(call.id));
  const callsOf = (tool = '') => calls.filter((call) => call.input.command.includes(tool)).map((call) => call.id);
  const [lintCalls, formatCalls] = [callsOf(lintTool), callsOf(formatTool)];
  const outputs = blocks
    .flatMap((block) => toolResultSchema.safeParse(block).data ?? [])
    .filter((result) => [...lintCalls, ...formatCalls].includes(result.tool_use_id))
    .map(({ content }) => (typeof content === 'string' ? content : JSON.stringify(content)));
  return { lintRuns: lintCalls.length, formatRuns: formatCalls.length, toolOutputLength: outputs.join('').length };
}
