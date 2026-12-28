import { statSync } from 'node:fs';
import path from 'node:path';

import { nearestConfig } from './configFiles.mjs';
import { checkProject } from './engine.mjs';
import { readSource } from './sourceFiles.mjs';
import { isTypeScript } from './tsconfig.mjs';

/** The codes of modules that the checker does not find. */
const missingModule = new Set(['TS2307', 'TS2834', 'TS2882']);

/**
 * Collects the unselected files that TypeScript loads for the selected ones, since those can declare what the selected
 * ones use: the files of their projects, what these import by a relative path, and the manifests that govern them.
 */
export async function projectContext(selected, programOf, rootOf) {
  const manifestOf = nearestConfig(['package.json'], rootOf);
  const known = new Set(selected.map((file) => path.resolve(file)));
  const files = new Map();
  const add = (target) => {
    if (known.has(target)) return false;
    known.add(target);
    try {
      files.set(target, readSource(target));
      return true;
    } catch {
      // Its declarations stay missing, as if the project did not have the file.
      return false;
    }
  };
  const addManifest = (target) => {
    const manifest = manifestOf(path.dirname(target));
    if (manifest) add(manifest);
  };
  for (const file of selected) {
    for (const target of await programOf(file)) add(target);
  }
  for (const target of known) addManifest(target);
  return {
    files,
    /** Adds the files that the checked ones import without finding them, and says whether there are any. */
    addImports({ files: sources, types }, root) {
      let added = importsOf(sources, types, root).filter(add);
      const hasAdded = added.length > 0;
      while (added.length > 0) {
        for (const target of added) addManifest(target);
        // Checked on their own, these files report every import of another file.
        const directory = commonDirectory(root, added);
        const batch = Object.fromEntries(added.map((target) => [path.relative(directory, target), files.get(target)]));
        added = importsOf(batch, checkProject(batch, { moduleResolution: 'bundler' }).types, directory).filter(add);
      }
      return hasAdded;
    },
  };
}

/** The nearest directory that contains all paths. */
export function commonDirectory(directory, targets) {
  for (const target of targets) {
    while (path.relative(directory, target).startsWith('..')) directory = path.dirname(directory);
  }
  return directory;
}

function importsOf(sources, types, root) {
  return Object.entries(types).flatMap(([file, issues]) => {
    const missing = issues.filter(({ code }) => missingModule.has(code));
    if (missing.length === 0) return [];
    const lines = sources[file].split('\n');
    return missing.flatMap(({ start, end }) => {
      const text = lines[start.line - 1].slice(start.column - 1, end.column - 1);
      const specifier = /^(['"`])(?<name>\.\.?(?:\/.*)?)\1$/u.exec(text)?.groups.name;
      const target = specifier && importedFile(path.resolve(root, path.dirname(file), specifier));
      return target ? [target] : [];
    });
  });
}

function importedFile(target) {
  const [, stem, kind] = /^(.*)\.([cm]?)jsx?$/su.exec(target) ?? [undefined, target, ''];
  const candidates = [
    target,
    ...[`.${kind}ts`, '.tsx', `.d.${kind}ts`].map((extension) => stem + extension),
    ...['.ts', '.tsx', '.d.ts'].map((extension) => path.join(target, `index${extension}`)),
  ];
  return candidates.find((file) => isTypeScript(file) && statSync(file, { throwIfNoEntry: false })?.isFile());
}
