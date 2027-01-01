import assert from 'node:assert/strict';

export type Category = 'feature' | 'lint-repair' | 'bracket-repair' | 'multi-edit' | 'no-advantage';

/** Replaces text that occurs exactly once in a file before it is formatted. */
export interface Edit {
  file: string;
  find: string;
  /** Extends the replaced text from `find` to the end of the next occurrence of this text. */
  through?: string;
  replace: string;
}

/**
 * Deletes the `nth` occurrence of `bracket` after the first occurrence of `after`.
 * Positions count brackets, not characters, because both formatters have already laid the file out.
 * A line that holds nothing else goes too, because only one linter reports the spaces that would show the place.
 */
export interface Breakage {
  file: string;
  after: string;
  bracket: string;
  nth: number;
}

// oxlint-disable-next-line typescript/no-explicit-any -- a check calls modules that an agent may have left in any shape
export type LoadedModule = any;

export interface CheckContext {
  /** Imports a file of the workspace the agent edited. */
  load: (file: string) => Promise<LoadedModule>;
  /** Imports the same file as its repository published it. */
  loadOriginal: (file: string) => Promise<LoadedModule>;
  /** Reads a file of the workspace the agent edited. */
  read: (file: string) => string;
  /** Reads the same file as its repository published it. */
  readOriginal: (file: string) => string;
  /** Compiles code that uses the types of the workspace. It imports files relative to the project root. */
  compile: (usage: string) => void;
}

export interface Task {
  id: string;
  category: Category;
  /** Maps a path in the workspace to a path under `3rd-party`. */
  files: Record<string, string>;
  moduleType: 'module' | 'commonjs';
  /** Rewrites upstream code that a linter reports by default, because a project that uses the linter starts clean. */
  cleanup?: Edit[];
  /** Defects put in before the workspace is formatted. Every one has its own entry in `solution`. */
  seed?: Edit[];
  /** A syntax error put in after the workspace is formatted. */
  breakage?: Breakage;
  /** `{lint}` and `{format}` stand for the commands of the condition. */
  prompt: string;
  /** Turns the seeded files into files that pass `check`. Brackets are restored without an entry here. */
  solution: Edit[];
  check: (context: CheckContext) => Promise<void>;
}

export const finalCheck = `When you are done, run these two commands from the project root. Fix what they report about the code you changed, and leave other code alone.

- Lint: \`{lint}\`
- Format: \`{format}\``;

export function applyEdits(contents: Record<string, string>, edits: Edit[]): void {
  for (const { file, find, through, replace } of edits) {
    const source = contents[file];
    assert.ok(source !== undefined, `${file} is not a file of the task`);
    const start = source.indexOf(find);
    assert.ok(start !== -1 && !source.includes(find, start + 1), `${file} must contain this text once: ${find}`);
    let end = start + find.length;
    if (through !== undefined) {
      const index = source.indexOf(through, end);
      assert.ok(index !== -1, `${file} must contain this text after ${find}: ${through}`);
      end = index + through.length;
    }
    contents[file] = source.slice(0, start) + replace + source.slice(end);
  }
}

export function breakBracket(source: string, { after, bracket, nth }: Breakage): string {
  let index = source.indexOf(after);
  assert.ok(index !== -1, `Missing text: ${after}`);
  index += after.length - 1;
  for (let count = 0; count < nth; count++) {
    index = source.indexOf(bracket, index + 1);
    assert.ok(index !== -1, `Missing bracket ${nth} after: ${after}`);
  }
  const lineStart = source.lastIndexOf('\n', index) + 1;
  const lineEnd = source.indexOf('\n', index) + 1;
  const isAlone = source.slice(lineStart, lineEnd).trim() === bracket;
  return isAlone
    ? source.slice(0, lineStart) + source.slice(lineEnd)
    : source.slice(0, index) + source.slice(index + 1);
}
