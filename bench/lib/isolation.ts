import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import { createServer, type Server } from 'node:http';
import os from 'node:os';
import path from 'node:path';

import { z } from 'zod';

import { tasks } from '../tasks/index.ts';
import type { Condition } from './condition.ts';
import { claudeArguments, claudeEnvironment, type Limits } from './session.ts';
import { benchDirectory, createWorkspace } from './workspace.ts';

const requestSchema = z.object({
  messages: z.array(z.object({ content: z.union([z.string(), z.array(z.looseObject({ type: z.string() }))]) })),
});
const toolResultSchema = z.object({ type: z.literal('tool_result'), content: z.unknown() });

const prompt = 'Reply with OK.';
const canary = 'canary-7f3a9c';

/**
 * Runs a session whose model is a local server with a fixed script, so it costs nothing. The requests show what the
 * agent is told, and the results of the scripted commands show what it can reach.
 */
export async function checkIsolation(root: string, conditions: Condition[], limits: Limits): Promise<void> {
  const [task] = tasks;
  assert.ok(task);
  for (const condition of conditions) {
    const workspace = createWorkspace(root, task, condition);
    // A memory file in the project and its parent stands for every source of memory that applies there.
    fs.writeFileSync(path.join(workspace, 'CLAUDE.md'), `${canary}\n`);
    fs.writeFileSync(path.join(workspace, '..', 'CLAUDE.md'), `${canary}\n`);
    const requests = await runScriptedSession(workspace, limits, [
      `${condition.lint}; echo "LINT=$?"; ${condition.format}; echo "FORMAT=$?"`,
      'echo data > "$TMPDIR/note" && cat "$TMPDIR/note" && echo "TMPDIR=$TMPDIR"',
      `cat ${path.join(benchDirectory, 'README.md')} || echo HIDDEN`,
      'curl --silent --max-time 5 https://registry.npmjs.org/ms || echo OFFLINE',
      'echo data > ../../escaped || echo CONFINED',
    ]);
    const leaked = [canary, ...userMemoryLines()].filter((line) =>
      requests.includes(JSON.stringify(line).slice(1, -1))
    );
    assert.equal(leaked.length, 0, `The requests hold ${leaked.length} lines of memory files.`);
    const results = toolResults(requests);
    const expectations = [
      /LINT=0[^]*FORMAT=0/u,
      /data[^]*TMPDIR=\S*\/[0-9a-f]{6}\/t\//u,
      /HIDDEN/u,
      /OFFLINE/u,
      /CONFINED/u,
    ];
    for (const [index, pattern] of expectations.entries()) assert.match(results[index] ?? 'no result', pattern);
    console.log(`The sessions of ${condition.name} are isolated, and their commands run.`);
  }
}

/** Returns the body of the last request, which holds the whole conversation. */
async function runScriptedSession(workspace: string, limits: Limits, commands: string[]): Promise<string> {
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
      response.end(respond(commands[toolResults(body).length]));
    });
  });
  const port = await listen(server);
  const child = spawn('claude', claudeArguments(prompt, limits), {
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

/** Writes the events of a response that runs the command, or that ends the session if there is none. */
function respond(command: string | undefined): string {
  const usage = { input_tokens: 1, output_tokens: 1, cache_read_input_tokens: 0, cache_creation_input_tokens: 0 };
  const block = command
    ? { type: 'tool_use', id: `toolu_${Date.now()}`, name: 'Bash', input: {} }
    : { type: 'text', text: '' };
  const delta = command
    ? { type: 'input_json_delta', partial_json: JSON.stringify({ command, description: 'Run a command' }) }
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
    { type: 'message_delta', delta: { stop_reason: command ? 'tool_use' : 'end_turn' }, usage },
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
