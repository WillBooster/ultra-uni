import path from 'node:path';

import { Miniflare } from 'miniflare';
import { afterAll } from 'vitest';

const miniflare = createWorker();

afterAll(async () => {
  await miniflare.dispose();
});

export const call = callIn.bind(undefined, miniflare);
export const checkProject = checkProjectIn.bind(undefined, miniflare, 'typeCheck');
export const projectDiagnostics = checkProjectIn.bind(undefined, miniflare, 'checkProject');
export const verifyFiles = checkProjectIn.bind(undefined, miniflare, 'verifyFiles');
export const formatFiles = checkProjectIn.bind(undefined, miniflare, 'formatFiles');
export const measureExtendedFiles = checkProjectIn.bind(undefined, miniflare, 'measureExtendedFiles');
export const measureFiles = checkProjectIn.bind(undefined, miniflare, 'measureFiles');
export const summarizeFiles = checkProjectIn.bind(undefined, miniflare, 'summarizeFiles');

export async function withFreshWorker(
  run: (invoke: typeof call, check: typeof checkProject) => Promise<void>
): Promise<void> {
  const worker = createWorker();
  try {
    await run(callIn.bind(undefined, worker), checkProjectIn.bind(undefined, worker, 'typeCheck'));
  } finally {
    await worker.dispose();
  }
}

function createWorker(): Miniflare {
  return new Miniflare({
    compatibilityDate: '2026-07-01',
    modules: true,
    modulesRules: [
      { type: 'ESModule', include: ['**/*.js'] },
      { type: 'CompiledWasm', include: ['**/*.wasm'] },
    ],
    scriptPath: path.resolve(import.meta.dirname, '..', 'fixtures', 'worker.js'),
  });
}

async function callIn(
  worker: Miniflare,
  operation: string,
  language: string,
  source: string,
  options?: object
): Promise<{ status: number; body: unknown }> {
  return request(worker, { language, operation, options, source });
}

function checkProjectIn(
  worker: Miniflare,
  operation:
    | 'typeCheck'
    | 'checkProject'
    | 'verifyFiles'
    | 'formatFiles'
    | 'measureFiles'
    | 'measureExtendedFiles'
    | 'summarizeFiles',
  files: Record<string, string>,
  options?: object
): Promise<{ status: number; body: unknown }> {
  return request(worker, { files, operation, options });
}

async function request(worker: Miniflare, payload: object): Promise<{ status: number; body: unknown }> {
  const response = await worker.dispatchFetch('http://localhost', {
    body: JSON.stringify(payload),
    method: 'POST',
  });
  return { status: response.status, body: await response.json() };
}

/** The formatted code, or the whole response if there is none. */
export async function format(language: string, source: string): Promise<unknown> {
  const { body } = await call('format', language, source);
  return (body as { result?: string }).result ?? body;
}

export async function supportedLanguages(): Promise<unknown> {
  const response = await miniflare.dispatchFetch('http://localhost');
  return response.json();
}
