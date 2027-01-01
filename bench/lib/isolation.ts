import { spawn } from 'node:child_process';
import fs from 'node:fs';
import { createServer } from 'node:http';
import os from 'node:os';
import path from 'node:path';

import { claudeArguments, claudeEnvironment, type Limits } from './session.ts';

/**
 * Captures the request that a session sends, using a local server in place of the API, and fails if it holds a line of
 * a memory file. It costs nothing because the request never reaches a model.
 */
export async function checkIsolation(root: string, limits: Limits): Promise<void> {
  const workspace = path.join(root, 'isolation', 'project');
  fs.mkdirSync(workspace, { recursive: true });
  const canary = 'canary-7f3a9c';
  // A memory file in the project and its parent stands for every source of memory that applies there.
  fs.writeFileSync(path.join(workspace, 'CLAUDE.md'), `${canary}\n`);
  fs.writeFileSync(path.join(root, 'isolation', 'CLAUDE.md'), `${canary}\n`);
  const bodies: string[] = [];
  const server = createServer((request, response) => {
    let body = '';
    request.on('data', (chunk: Buffer) => {
      body += chunk.toString();
    });
    request.on('end', () => {
      if (request.url?.includes('/messages')) bodies.push(body);
      response.writeHead(400, { 'content-type': 'application/json' });
      response.end('{"type":"error","error":{"type":"invalid_request_error","message":"captured"}}');
    });
  });
  await new Promise<void>((resolve) => {
    server.listen(0, '127.0.0.1', resolve);
  });
  const address = server.address();
  if (!address || typeof address === 'string') throw new Error('The capture server has no port.');
  const child = spawn('claude', claudeArguments('Reply with OK.', limits), {
    cwd: workspace,
    env: {
      ...claudeEnvironment(),
      ANTHROPIC_BASE_URL: `http://127.0.0.1:${address.port}`,
      ANTHROPIC_API_KEY: 'unused',
    },
    stdio: 'ignore',
  });
  await new Promise((resolve) => {
    child.once('close', resolve);
  });
  server.close();
  const request = bodies.join('\n');
  if (!request.includes('Reply with OK.')) throw new Error('The session sent no request to capture.');
  const leaked = [canary, ...userMemoryLines()].filter((line) => request.includes(JSON.stringify(line).slice(1, -1)));
  if (leaked.length > 0) throw new Error(`The request holds ${leaked.length} lines of memory files.`);
  console.log(`The session is isolated: ${bodies.length} captured requests hold no line of a memory file.`);
}

function userMemoryLines(): string[] {
  const file = path.join(os.homedir(), '.claude', 'CLAUDE.md');
  if (!fs.existsSync(file)) return [];
  const lines = fs.readFileSync(file, 'utf8').split('\n');
  return lines.map((line) => line.trim()).filter((line) => line.length > 20);
}
