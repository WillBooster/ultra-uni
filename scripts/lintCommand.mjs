import path from 'node:path';

import ignore from 'ignore';

import { cleanFiles } from './cleanFiles.mjs';
import { checkProject, verifyFiles } from './engine.mjs';
import { lintConfigs } from './lintConfig.mjs';
import { lintOutput } from './lintOutput.mjs';
import { processFiles } from './parallelFiles.mjs';
import { configuredFiles, repositoryRootOf, requireFiles } from './selection.mjs';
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
    programOf: (file) => configs.programOf(path.resolve(file)),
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
  const context = checks.isRequested ? {} : await contextOf(sources, checks);
  const options = new Set(selected.filter(({ file }) => file in sources).map(({ settings }) => settings?.lint));
  // One analysis can serve both kinds of rules only if it runs on unedited files with one set of options.
  const isShared =
    !flags.fix && !flags.cache && options.size === 1 && groups.length === 1 && Object.keys(context).length === 0;
  const check = (project) =>
    isShared
      ? verifyFiles(sources, { lint: [...options][0], project: project[0]?.options })
      : checkGroups({ ...context, ...sources }, project);
  return {
    isShared: (file) => isShared && file in sources,
    analyze(checked, status, warn) {
      for (const { file, code } of checked) if (file in sources) sources[file] = code;
      const { lint, types } = check(status === 2 ? [] : groups);
      if (!checks.reportsAllTypes) dropDependentTypes(types, warn);
      return (item) => combineDiagnostics(item, lint[item.file], types[item.file], checks);
    },
  };
}

/**
 * Reads the other files of the TypeScript projects to which the selected files belong, since those can declare what the
 * selected ones use. Files that the engine cannot take leave their declarations missing.
 */
async function contextOf(sources, { programOf }) {
  const context = {};
  for (const selected of Object.keys(sources)) {
    for (const target of await programOf(selected)) {
      const file = path.relative('.', target);
      if (file in sources || !isProjectPath(file)) continue;
      try {
        context[file] = readSource(target);
      } catch {}
    }
  }
  return context;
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

/** Checks each group with its options. Every check sees all files, since those of one group can import others. */
function checkGroups(sources, groups) {
  const lint = {};
  const types = {};
  for (const { files, options } of groups) {
    const result = checkProject(sources, options);
    for (const file of files) {
      lint[file] = result.lint[file];
      types[file] = result.types[file];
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
    if (!['javascript', 'typescript', 'tsx'].includes(language) && path.basename(file) !== 'package.json') continue;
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

function isProjectPath(file) {
  return ignore.isPathValid(file) && !path.win32.parse(file).root && !(path.sep === '/' && file.includes('\\'));
}
