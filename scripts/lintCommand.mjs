import { lstatSync } from 'node:fs';
import path from 'node:path';

import ignore from 'ignore';

import { cleanFiles } from './cleanFiles.mjs';
import { checkProject, detectLanguage, verifyFiles } from './engine.mjs';
import { lintConfigs } from './lintConfig.mjs';
import { lintOutput } from './lintOutput.mjs';
import { processFiles } from './parallelFiles.mjs';
import { configuredFiles, repositoryRootOf, requireFiles, trackedFiles } from './selection.mjs';
import { printError, readSource } from './sourceFiles.mjs';
import { readProjectConfig, strictParts, tsconfigs } from './tsconfig.mjs';

export async function lintFiles(flags, files, warn) {
  const rootOf = repositoryRootOf();
  const configs = lintConfigs(flags.config, rootOf, flags.quiet ? () => {} : warn);
  const config = await configs.root();
  const checks = projectChecks(flags, rootOf, config?.options);
  const selected = await configuredFiles(files, configs);
  if (flags['stdin-filepath'] === undefined) requireFiles(selected, flags);
  const output = lintOutput(withLimits(flags, config), selected.length);
  const project = checks && (await lintProject(flags, selected, checks));
  const cache = flags.cache ? cleanFiles('lint') : undefined;
  const tasks = selected.map(({ file, language, settings }) => ({
    file,
    language,
    options: settings?.lint,
    isStdin: flags['stdin-filepath'] !== undefined,
    readOnly: project?.isShared(file),
    cached: cache?.lookup(file, language, settings?.lint),
  }));
  const mode = {
    command: 'lint',
    writes: flags.fix,
    unsafe: Boolean(flags.unsafe),
    returnsCode: Boolean(project),
    locatesFindings: Boolean(flags.format),
  };
  const results = await processFiles(tasks, mode);
  let status = 0;
  const checked = [];
  for (const [index, result] of results.entries()) {
    status = Math.max(status, result.status);
    if (result.error) printError(result.error);
    else checked.push({ ...selected[index], ...result });
    if (result.fingerprint) cache.record(tasks[index].cached.id, result.fingerprint);
  }
  const combine = project?.analyze(checked, status, flags.quiet ? () => {} : warn) ?? (({ findings }) => findings);
  for (const result of checked) output.add(result.file, result.code, combine(result));
  cache?.save();
  return Math.max(status, output.finish());
}

/** Flags outrank the limits in the configuration of the working directory. */
function withLimits(flags, config) {
  if (flags['deny-warnings'] || flags['max-warnings'] !== undefined) return flags;
  const { denyWarnings, maxWarnings } = config?.options ?? {};
  return {
    ...flags,
    'deny-warnings': denyWarnings,
    'max-warnings': denyWarnings ? undefined : maxWarnings?.toString(),
  };
}

/**
 * The project checks that flags or the configuration ask for. `optionsOf` gives the options of a file. A flag asks for
 * the checks of every file, a configuration for those that the selected files allow.
 */
function projectChecks(flags, rootOf, configured = {}) {
  const config = flags['project-config'];
  const isStdin = flags['stdin-filepath'] !== undefined;
  const isRequested = Boolean(flags['type-aware'] || flags['type-check']);
  if (isRequested && isStdin) throw new Error('Project checks require file or directory paths');
  if (!isRequested && (isStdin || !(configured.typeAware || configured.typeCheck))) {
    if (config !== undefined) throw new Error('--project-config requires --type-aware or --type-check');
    return;
  }
  const explicit = config === undefined ? undefined : readProjectConfig(config);
  if (explicit !== undefined) checkProject({}, explicit);
  const typeCheck = Boolean(flags['type-check'] || configured.typeCheck);
  const configs = tsconfigs(rootOf);
  return {
    isRequested,
    reportsAllTypes: Boolean(flags['type-check']),
    rules: explicit?.rules,
    optionsOf: async (file) => ({
      ...inherited(await configs.optionsOf(path.resolve(file)), explicit),
      ...explicit,
      typeCheck,
    }),
  };
}

/** What a TypeScript configuration still sets next to explicit options. Those with `strict` replace all its parts. */
function inherited(options, explicit) {
  if (explicit?.strict === undefined) return options;
  return Object.fromEntries(Object.entries(options).filter(([name]) => !strictParts.includes(name)));
}

async function lintProject(flags, selected, checks) {
  const sources = projectSources(selected, checks.isRequested);
  if (!sources) return;
  const groups = await optionGroups(Object.keys(sources), checks);
  // `--type-check` reports what the selected files lack. Otherwise that must not look like an error of theirs.
  const context = checks.reportsAllTypes ? {} : unselectedSources(sources);
  const settings = new Set(selected.filter(({ file }) => file in sources).map((item) => item.settings?.lint));
  const isAlone = Object.keys(context).length === 0;
  // One analysis can serve both kinds of rules only if it runs on unedited files with one set of options.
  const isShared = !flags.fix && !flags.cache && settings.size === 1 && groups.length === 1 && isAlone;
  const run = isShared
    ? (files, project) => verifyFiles(files, { lint: [...settings][0], project })
    : (files, project) => (project ? checkProject(files, project) : { lint: {}, types: {} });
  return {
    isShared: (file) => isShared && file in sources,
    analyze(checked, status, warn) {
      for (const { file, code } of checked) if (file in sources) sources[file] = code;
      // What a file that failed declares would look missing, so nothing is said about the project.
      const active = status === 2 ? [{ files: Object.keys(sources) }] : groups;
      const { lint, types } = checkGroups(sources, active, run, context);
      if (!checks.reportsAllTypes) dropDependentTypes(types, warn);
      return (item) => combineDiagnostics(item, lint[item.file], types[item.file], checks);
    },
  };
}

/** Groups the files whose TypeScript configurations give the same options. */
async function optionGroups(files, checks) {
  const groups = new Map();
  for (const file of files) {
    const options = await checks.optionsOf(file);
    const key = JSON.stringify(options);
    if (!groups.has(key)) groups.set(key, { files: [], options });
    groups.get(key).files.push(file);
  }
  return [...groups.values()];
}

/** The other files of the repository that project checks read, so that the selection does not change the results. */
function unselectedSources(selected) {
  const sources = Object.create(null);
  for (const file of trackedFiles((name) => isProjectSource(name, detectLanguage(name)))) {
    if (file in selected) continue;
    try {
      // Git can still list a file that a link or a pipe has replaced.
      if (lstatSync(file).isFile()) sources[file] = readSource(file);
    } catch {
      // Its declarations stay missing, as if the repository did not have the file.
    }
  }
  return sources;
}

/** Checks each group with its options. Every check sees all files, since those of one group can import others. */
function checkGroups(sources, groups, run, context) {
  const directory = process.cwd();
  // The checker needs a directory that contains all files.
  const depth = Math.max(0, ...Object.keys(context).map((file) => file.split(path.sep).lastIndexOf('..') + 1));
  const root = path.resolve(directory, '../'.repeat(depth));
  const keyOf = (file) => path.relative(root, path.resolve(directory, file));
  const files = Object.fromEntries(
    Object.entries({ ...context, ...sources }).map(([file, source]) => [keyOf(file), source])
  );
  const lint = {};
  const types = {};
  for (const { files: members, options } of groups) {
    const only = Object.keys(context).length > 0 ? members.map(keyOf) : undefined;
    const result = run(files, options && { ...options, only });
    for (const file of members) {
      lint[file] = result.lint[keyOf(file)];
      types[file] = result.types[keyOf(file)] ?? [];
    }
  }
  return { lint, types };
}

/** Drops the type errors that declarations outside the project can cause, such as those in node_modules. */
function dropDependentTypes(types, warn) {
  const incomplete = Object.keys(types).filter((file) => types[file].some((issue) => issue.missingDeclaration));
  for (const file of incomplete) types[file] = types[file].filter((issue) => !issue.missingDeclaration);
  if (incomplete.length > 0) {
    warn(
      `options.typeCheck: ${incomplete.length} of ${Object.keys(types).length} files need declarations from outside the project, such as those of packages. Use --type-check to see the errors that this causes`
    );
  }
}

function combineDiagnostics({ findings, settings }, project = [], types = [], checks) {
  const configured = project.flatMap((finding) => {
    const level = checks.rules?.[finding.rule] ?? settings?.project[finding.rule];
    if (level === 'off') return [];
    return [level ? { ...finding, severity: level } : finding];
  });
  if (configured.length === 0 && types.length === 0) return findings;
  const combined = [...findings, ...configured, ...types];
  return combined.toSorted((a, b) => a.start.line - b.start.line || a.start.column - b.start.column);
}

function projectSources(selected, isRequested) {
  const sources = Object.create(null);
  let hasTypeScript = false;
  for (const { file, language } of selected) {
    if (!isProjectSource(file, language)) continue;
    if (!isProjectPath(file)) {
      // A configuration asks for the checks where they are possible. A flag asks for all of them.
      if (!isRequested) continue;
      throw new Error(`${file}: Expected a project path under the current directory`);
    }
    hasTypeScript ||= language === 'typescript' || language === 'tsx';
    sources[file] = '';
  }
  return hasTypeScript ? sources : undefined;
}

function isProjectSource(file, language) {
  return ['javascript', 'typescript', 'tsx'].includes(language) || path.basename(file) === 'package.json';
}

function isProjectPath(file) {
  return ignore.isPathValid(file) && !path.win32.parse(file).root && !(path.sep === '/' && file.includes('\\'));
}
