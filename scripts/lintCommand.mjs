import path from 'node:path';

import ignore from 'ignore';

import { cleanFiles } from './cleanFiles.mjs';
import { checkProject, verifyFiles } from './engine.mjs';
import { lintConfigs } from './lintConfig.mjs';
import { lintOutput } from './lintOutput.mjs';
import { checkSources, isLargeProject, processFiles } from './parallelFiles.mjs';
import { configuredFiles, repositoryRootOf, requireFiles } from './selection.mjs';
import { printError } from './sourceFiles.mjs';
import { readProjectConfig, strictParts, tsconfigs } from './tsconfig.mjs';

/** Enough parts to keep threads busy that differ in speed. */
const LINT_PARTS = 16;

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
  const combine = (await project?.analyze(checked, status)) ?? (({ findings }) => findings);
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
  if (!isRequested && (isStdin || !configured.typeAware)) {
    if (config !== undefined) throw new Error('--project-config requires --type-aware or --type-check');
    return;
  }
  const explicit = config === undefined ? undefined : readProjectConfig(config);
  if (explicit !== undefined) checkProject({}, explicit);
  const configs = tsconfigs(rootOf);
  return {
    isRequested,
    rules: explicit?.rules,
    optionsOf: async (file) => ({
      ...inherited(await configs.optionsOf(path.resolve(file)), explicit),
      ...explicit,
      typeCheck: Boolean(flags['type-check']),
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
  const settings = new Set(selected.filter(({ file }) => file in sources).map((item) => item.settings?.lint));
  // Rules for single files can then use the same sources, at the same time or in the same analysis.
  const isShared = !flags.fix && !flags.cache && settings.size === 1;
  return {
    isShared: (file) => isShared && file in sources,
    async analyze(checked, status) {
      for (const { file, code } of checked) if (file in sources) sources[file] = code;
      // What a file that failed declares would look missing, so nothing is said about the project.
      const active = status === 2 ? [{ files: Object.keys(sources) }] : groups;
      const { lint, types } = await checkGroups(sources, active, isShared ? ([...settings][0] ?? {}) : undefined);
      return (item) => combineDiagnostics(item, lint[item.file], types[item.file], checks);
    },
  };
}

/** Groups the files whose checks need the same options. */
async function optionGroups(files, checks) {
  const groups = new Map();
  for (const file of files) {
    // A manifest only tells how to resolve modules, and nothing is reported on it.
    if (path.basename(file) === 'package.json') continue;
    const options = effectiveOptions(await checks.optionsOf(file));
    const key = JSON.stringify(options);
    if (!groups.has(key)) groups.set(key, { files: [], options });
    groups.get(key).files.push(file);
  }
  return [...groups.values()];
}

/** Without type errors, only the options that change the inferred types matter. */
function effectiveOptions({ strict = true, strictNullChecks = strict, browser = true, ...others }) {
  const { typeCheck, rules } = others;
  if (typeCheck) return { strict, strictNullChecks, browser, ...others };
  return { strictNullChecks, browser, moduleResolution: 'bundler', typeCheck, rules };
}

/**
 * Checks each group with its options, and all files with the rules for single files if there are options for them. The
 * check of a group sees all files, since those of one group can import others.
 */
async function checkGroups(sources, groups, lintOptions) {
  const isLarge = isLargeProject(sources);
  if (lintOptions && groups.length === 1 && !isLarge) {
    return verifyFiles(sources, { lint: lintOptions, project: groups[0].options });
  }
  const checked = groups.filter(({ options }) => options);
  const tasks = checked.map(({ options }) => ({ project: options }));
  if (lintOptions) {
    const files = Object.keys(sources);
    const parts = isLarge ? LINT_PARTS : 1;
    for (let part = 0; part < parts; part++) {
      tasks.push({ files: files.filter((_, index) => index % parts === part), lint: lintOptions });
    }
  }
  const results = tasks.length > 0 ? await checkSources(sources, tasks) : [];
  const lint = {};
  const types = {};
  for (const [index, { files }] of checked.entries()) {
    for (const file of files) {
      lint[file] = results[index].lint[file];
      types[file] = results[index].types[file];
    }
  }
  for (const [file, findings] of results.slice(checked.length).flatMap((result) => Object.entries(result.lint))) {
    lint[file] = [...findings, ...(lint[file] ?? [])];
  }
  return { lint, types };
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
