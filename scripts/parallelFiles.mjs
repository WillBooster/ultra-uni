import { lstatSync } from 'node:fs';
import { availableParallelism } from 'node:os';
import { Worker } from 'node:worker_threads';

import { wasmModule } from './engine.mjs';
import { processFile } from './fileTasks.mjs';
import { printError } from './sourceFiles.mjs';

/** Starting a thread takes about this long, so a run that ends earlier stays on one. */
const THREAD_MS = 25;

/** More threads compete for memory bandwidth and slow cores without finishing earlier. */
const MAX_THREADS = 7;

/** Processes the tasks, on several threads if they take long, and returns the results in the order of the tasks. */
export async function processFiles(tasks, mode) {
  const results = Array.from({ length: tasks.length });
  const started = performance.now();
  let count = 0;
  let elapsed = 0;
  while (count < tasks.length && elapsed < THREAD_MS) {
    results[count] = processFile(tasks[count], mode);
    count++;
    elapsed = performance.now() - started;
  }
  const rest = tasks.length - count;
  const threads = Math.min(MAX_THREADS, availableParallelism() - 1, Math.floor(((elapsed / count) * rest) / THREAD_MS));
  const queue = tasks.slice(count).map((task, index) => ({ index: count + index, task }));
  // The largest files go first, so that no thread starts a long one when the others are done.
  if (threads > 0) sortBySize(queue);
  const next = new Int32Array(new SharedArrayBuffer(4));
  const workers = Array.from({ length: threads }, () => startWorker({ queue, next, mode, wasmModule }));
  drain(queue, next, mode, (index, result) => (results[index] = result));
  for (const batch of await Promise.all(workers)) {
    for (const [index, result] of batch) results[index] = result;
  }
  return results.map((result, index) => result ?? { status: 2, error: `${tasks[index].file}: The worker stopped` });
}

/** Takes tasks from the shared queue until it is empty. */
export function drain(queue, next, mode, report) {
  for (;;) {
    const entry = queue[Atomics.add(next, 0, 1)];
    if (!entry) return;
    report(entry.index, processFile(entry.task, mode));
  }
}

function startWorker(workerData) {
  return new Promise((resolve) => {
    const worker = new Worker(new URL('fileWorker.mjs', import.meta.url), { workerData });
    let results = [];
    worker.on('message', (batch) => (results = batch));
    worker.on('error', (error) => printError(error.message));
    worker.on('exit', () => resolve(results));
  });
}

function sortBySize(queue) {
  const sizes = new Map(queue.map(({ task }) => [task, sizeOf(task.file)]));
  queue.sort((a, b) => sizes.get(b.task) - sizes.get(a.task));
}

/** The size only orders the work. Reading the file reports why it is not available. */
function sizeOf(file) {
  try {
    return lstatSync(file).size;
  } catch {
    return 0;
  }
}
