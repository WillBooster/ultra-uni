import { processFile } from './fileTasks.mjs';

export function processFiles(tasks, mode) {
  return tasks.map((task) => processFile(task, mode));
}
