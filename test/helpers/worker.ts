import path from 'node:path';

import { Miniflare } from 'miniflare';
import { afterAll } from 'vitest';

const miniflare = new Miniflare({
  compatibilityDate: '2026-07-01',
  modules: true,
  modulesRules: [
    { type: 'ESModule', include: ['**/*.js'] },
    { type: 'CompiledWasm', include: ['**/*.wasm'] },
  ],
  scriptPath: path.resolve(import.meta.dirname, '..', 'fixtures', 'worker.js'),
});

afterAll(async () => {
  await miniflare.dispose();
});

/** Calls a function of the package in a Cloudflare Worker. */
export async function call(
  operation: string,
  language: string,
  source: string,
  options?: object
): Promise<{ status: number; body: unknown }> {
  return request({ language, operation, options, source });
}

export function checkProject(
  files: Record<string, string>,
  options?: object
): Promise<{ status: number; body: unknown }> {
  return request({ files, operation: 'typeCheck', options });
}

async function request(payload: object): Promise<{ status: number; body: unknown }> {
  const response = await miniflare.dispatchFetch('http://localhost', {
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
