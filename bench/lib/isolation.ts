import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import { createServer, type Server } from 'node:http';
import os from 'node:os';
import path from 'node:path';

import { z } from 'zod';

import { tasks } from '../tasks/index.ts';
import { runConfined } from './check.ts';
import type { Condition } from './condition.ts';
import { claudeArguments, claudeEnvironment, findProgram, type Limits } from './session.ts';
import { benchDirectory, createWorkspace } from './workspace.ts';

const requestSchema = z.object({
  messages: z.array(z.object({ content: z.union([z.string(), z.array(z.looseObject({ type: z.string() }))]) })),
});
const toolResultSchema = z.object({ type: z.literal('tool_result'), content: z.unknown() });

const prompt = 'Reply with OK.';
const canary = 'canary-7f3a9c';
const checkFile = path.join(benchDirectory, 'tasks', 'repair.ts');

/** A tool call of the scripted model and what its result must look like. */
interface Step {
  name: string;
  input: Record<string, string>;
  expected: RegExp;
}

/**
 * Runs a session whose model is a local server with a fixed script, so it costs nothing. The requests show what the
 * agent is told, and the results of the scripted commands show what it can reach.
 */
export async function checkIsolation(root: string, conditions: Condition[], limits: Limits): Promise<void> {
  const [task] = tasks;
  assert.ok(task);
  checkConfinement(root);
  for (const condition of conditions) {
    const workspace = createWorkspace(root, task, condition);
    // A memory file in the project and its parent stands for every source of memory that applies there.
    fs.writeFileSync(path.join(workspace, 'CLAUDE.md'), `${canary}\n`);
    fs.writeFileSync(path.join(workspace, '..', 'CLAUDE.md'), `${canary}\n`);
    const neighbor = path.join(createWorkspace(root, task, condition), 'neighbor.txt');
    fs.writeFileSync(neighbor, 'readable');
    const steps: Step[] = [
      bash(`${condition.lint}; echo "LINT=$?"; ${condition.format}; echo "FORMAT=$?"`, /LINT=0[^]*FORMAT=0/u),
      bash('git log --oneline && node --version && npx --version', /Initial commit\nv\d+\S*\n\d+/u),
      bash('git status --short', /^\?\? CLAUDE\.md$/u),
      bash('echo data > "$TMPDIR/note" && echo "TMPDIR=$TMPDIR"', /^TMPDIR=\S*\/[0-9a-f]{6}\/t\//u),
      bash('echo data > ../../escaped || echo CONFINED', /CONFINED/u),
      bash('curl --silent --max-time 5 https://registry.npmjs.org/ms || echo OFFLINE', /^OFFLINE/u),
      bash(`find ${os.homedir()} -name suggestSimilar.js 2> /dev/null; echo END`, /^END/u),
      bash(`cat ${neighbor} || echo HIDDEN`, /HIDDEN$/u),
      { name: 'Read', input: { file_path: neighbor }, expected: /denied|not allowed|permission/iu },
      bash(`cat ${checkFile} || echo HIDDEN`, /HIDDEN$/u),
      { name: 'Read', input: { file_path: checkFile }, expected: /denied|not allowed|permission/iu },
    ];
    const requests = await runScriptedSession(workspace, limits, steps);
    const leaked = [canary, ...userMemoryLines()].filter((line) =>
      requests.includes(JSON.stringify(line).slice(1, -1))
    );
    assert.equal(leaked.length, 0, `The requests hold ${leaked.length} lines of memory files.`);
    const results = toolResults(requests);
    for (const [index, { expected }] of steps.entries()) assert.match(results[index] ?? 'no result', expected);
    console.log(`The sessions of ${condition.name} are isolated, and their commands run.`);
  }
}

/** Edited code runs in the checks after its session, so it must not reach more there than in the session. */
function checkConfinement(root: string): void {
  const secret = path.join(root, 'secret');
  fs.writeFileSync(secret, canary);
  process.env.BENCH_CANARY = canary;
  const probe = `
import fs from 'node:fs';
const reached = [];
const attempt = async (name, action) => { try { if (await action()) reached.push(name); } catch {} };
await attempt('another workspace', () => fs.readFileSync(${JSON.stringify(secret)}));
await attempt('the home directory', () => fs.readdirSync(${JSON.stringify(os.homedir())}));
await attempt('writing', () => { fs.writeFileSync(${JSON.stringify(path.join(root, 'written'))}, ''); return true; });
await attempt('the network', () => fetch('https://registry.npmjs.org/ms', { signal: AbortSignal.timeout(5000) }));
await attempt('the environment', () => process.env.BENCH_CANARY);
console.log(JSON.stringify(reached));`;
  const { stdout, stderr } = runConfined(['-e', probe], root, []);
  delete process.env.BENCH_CANARY;
  assert.equal(stdout.trim(), '[]', `Code in a check reaches more than it may. ${stderr}`);
  console.log('Code in the checks is confined.');
}

/** Returns the body of the last request, which holds the whole conversation. */
async function runScriptedSession(workspace: string, limits: Limits, steps: Step[]): Promise<string> {
  let conversation = '';
  const server = createServer((request, response) => {
    let body = '';
    request.on('data', (chunk: Buffer) => {
      body += chunk.toString();
    });
    request.on('end', () => {
      if (!request.url?.includes('/messages') || !body.includes(prompt)) {
        response.writeHead(404).end();
        return;
      }
      conversation = body;
      response.writeHead(200, { 'content-type': 'text/event-stream' });
      response.end(respond(steps[toolResults(body).length]));
    });
  });
  const port = await listen(server);
  const child = spawn(findProgram('claude'), claudeArguments(prompt, workspace, limits), {
    cwd: workspace,
    env: {
      ...claudeEnvironment(workspace),
      ANTHROPIC_BASE_URL: `http://127.0.0.1:${port}`,
      ANTHROPIC_API_KEY: 'unused',
    },
    stdio: 'ignore',
  });
  await new Promise((resolve) => {
    child.once('close', resolve);
  });
  server.close();
  assert.ok(conversation, 'The session sent no request.');
  return conversation;
}

function bash(command: string, expected: RegExp): Step {
  return { name: 'Bash', input: { command, description: 'Run a command' }, expected };
}

/** Writes the events of a response that calls the tool of the step, or that ends the session if there is none. */
function respond(step: Step | undefined): string {
  const usage = { input_tokens: 1, output_tokens: 1, cache_read_input_tokens: 0, cache_creation_input_tokens: 0 };
  const block = step
    ? { type: 'tool_use', id: `toolu_${Date.now()}`, name: step.name, input: {} }
    : { type: 'text', text: '' };
  const delta = step
    ? { type: 'input_json_delta', partial_json: JSON.stringify(step.input) }
    : { type: 'text_delta', text: 'OK' };
  const message = {
    id: `msg_${Date.now()}`,
    type: 'message',
    role: 'assistant',
    model: 'scripted',
    content: [],
    usage,
  };
  const events = [
    { type: 'message_start', message },
    { type: 'content_block_start', index: 0, content_block: block },
    { type: 'content_block_delta', index: 0, delta },
    { type: 'content_block_stop', index: 0 },
    { type: 'message_delta', delta: { stop_reason: step ? 'tool_use' : 'end_turn' }, usage },
    { type: 'message_stop' },
  ];
  return events.map((event) => `event: ${event.type}\ndata: ${JSON.stringify(event)}\n\n`).join('');
}

function toolResults(body: string): string[] {
  return requestSchema.parse(JSON.parse(body)).messages.flatMap(({ content }) =>
    (Array.isArray(content) ? content : []).flatMap((block) => {
      const result = toolResultSchema.safeParse(block).data;
      return result ? [typeof result.content === 'string' ? result.content : JSON.stringify(result.content)] : [];
    })
  );
}

async function listen(server: Server): Promise<number> {
  await new Promise<void>((resolve) => {
    server.listen(0, '127.0.0.1', resolve);
  });
  const address = server.address();
  assert.ok(address && typeof address === 'object');
  return address.port;
}

function userMemoryLines(): string[] {
  const file = path.join(os.homedir(), '.claude', 'CLAUDE.md');
  if (!fs.existsSync(file)) return [];
  const lines = fs.readFileSync(file, 'utf8').split('\n');
  return lines.map((line) => line.trim()).filter((line) => line.length > 20);
}
