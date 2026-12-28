import { execFileSync, spawnSync } from 'node:child_process';
import {
  accessSync,
  constants,
  copyFileSync,
  lstatSync,
  mkdtempSync,
  readFileSync,
  realpathSync,
  renameSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import path from 'node:path';

export function replaceFile(file, source, replacement) {
  const target = path.resolve(file);
  if (realpathSync.native(file) !== target) throw new Error('File path changed during analysis');
  const original = lstatSync(file);
  if (!original.isFile() || original.nlink !== 1) throw new Error('Expected a regular file with one link');
  accessSync(file, constants.W_OK);
  const directory = mkdtempSync(path.resolve(path.dirname(file), '.ultra-uni-'));
  const staged = path.join(directory, 'source');
  try {
    stageFile(file, staged);
    writeFileSync(staged, replacement, { flush: true });
    const copy = lstatSync(staged);
    if (copy.uid !== original.uid || copy.gid !== original.gid || copy.mode !== original.mode) {
      throw new Error('Cannot preserve file ownership and permissions');
    }
    if (realpathSync.native(file) !== target || readSource(file) !== source) {
      throw new Error('File changed during analysis');
    }
    renameSync(staged, file);
  } catch (error) {
    // A copied macOS ACL can forbid deleting even the private copy.
    if (process.platform === 'darwin') spawnSync('/bin/chmod', ['-N', staged]);
    try {
      rmSync(directory, { recursive: true, force: true });
    } catch (error) {
      printError(error.message);
    }
    throw error;
  }
  rmSync(directory, { recursive: true });
}

function stageFile(file, staged) {
  if (process.platform === 'win32') return copyFileSync(file, staged, constants.COPYFILE_EXCL);
  // Node's copyFile omits file-specific ACLs on macOS.
  const cp = process.platform === 'darwin' ? '/bin/cp' : 'cp';
  execFileSync(cp, ['-p', path.resolve(file), staged]);
}

export function readSource(file) {
  const bytes = readFileSync(file);
  if (bytes.includes(0)) throw new Error('Unexpected NUL byte');
  return new TextDecoder('utf-8', { fatal: true, ignoreBOM: true }).decode(bytes);
}

/** Bun colors what `console.error` prints, which would change messages that other tools read. */
export function printError(message) {
  process.stderr.write(`${message}\n`);
}
