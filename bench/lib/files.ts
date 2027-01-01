import { createHash } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';

export function hashDirectory(directory: string): string {
  const hash = createHash('sha256');
  const entries = fs.readdirSync(directory, { recursive: true, encoding: 'utf8' }).toSorted();
  for (const entry of entries) {
    const file = path.join(directory, entry);
    if (fs.statSync(file).isFile()) hash.update(`${entry}\0`).update(fs.readFileSync(file)).update('\0');
  }
  return hash.digest('hex').slice(0, 16);
}
