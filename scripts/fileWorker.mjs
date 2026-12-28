import { parentPort, workerData } from 'node:worker_threads';

import { drain } from './parallelFiles.mjs';

const { queue, next, mode } = workerData;
const results = [];
drain(queue, next, mode, (index, result) => results.push([index, result]));
parentPort.postMessage(results);
