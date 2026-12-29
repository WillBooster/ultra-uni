import { readFileSync } from 'node:fs';
import { workerData } from 'node:worker_threads';

import { initSync } from '../dist/ultra_uni.js';

/** The compiled module, which threads share because Bun takes longer to compile it than to start a thread. */
export const wasmModule =
  workerData?.wasmModule ?? new WebAssembly.Module(readFileSync(new URL('../dist/ultra_uni_bg.wasm', import.meta.url)));
initSync({ module: wasmModule });

export {
  checkGroups,
  checkProject,
  detectLanguage,
  findClones,
  format,
  hasMarkdownFence,
  lint,
  lintAndFix,
  measureSummary,
  supportedLanguages,
  verifyFiles,
} from '../dist/ultra_uni.js';
