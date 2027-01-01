import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { nativeEngine, packageName, platform } from '../scripts/native.mjs';
import * as wasm from './ultra_uni.js';

const require = createRequire(import.meta.url);
const native = loadNative();
export const binaryPath = native?.file ?? path.join(path.dirname(fileURLToPath(import.meta.url)), 'ultra_uni_bg.wasm');
export const engine = native ? nativeEngine(native.binding) : wasm;
if (!native) wasm.initSync({ module: readFileSync(binaryPath) });

function loadNative() {
  if (process.env.ULTRA_UNI_WASM === '1') return;
  const { version, optionalDependencies } = require('../package.json');
  if (!optionalDependencies) return;
  try {
    const name = packageName(platform());
    if (optionalDependencies[name] !== version || require(name + '/package.json').version !== version) return;
    const file = require.resolve(name + '/ultra-uni.node');
    return { file, binding: require(file) };
  } catch {
    // Optional packages can be omitted, or the host may reject the binary at load time.
    return;
  }
}
