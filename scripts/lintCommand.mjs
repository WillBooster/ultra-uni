import path from 'node:path';

import ignore from 'ignore';

import { cleanFiles } from './cleanFiles.mjs';
import { checkProject, verifyFiles } from './engine.mjs';
import { lintConfigs } from './lintConfig.mjs';
import { lintOutput } from './lintOutput.mjs';
import { processFiles } from './parallelFiles.mjs';
import { configuredFiles, repositoryRootOf, requireFiles } from './selection.mjs';
import { readProjectConfig, tsconfigOptions } from './tsconfig.mjs';

export async function lintFiles(flags, files, warn) {
  const rootOf = repositoryRootOf();
  const configs = lintConfigs(flags.config, rootOf, flags.quiet ? () => {} : warn);
  const config = await configs.root();
  const checks = await projectOptions(flags, rootOf, config?.options);
  const selected = await configuredFiles(files, configs);
  if (flags['stdin-filepath'] === undefined) requireFiles(selected, flags);
  const output = lintOutput(withLimits(flags, config), selected.length);
  const project = checks && lintProject(flags, selected, checks);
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
    returnsCode: Boolean(project || flags.format),
  };
  const results = await processFiles(tasks, mode);
  let status = 0;
  const checked = [];
  for (const [index, result] of results.entries()) {
    status = Math.max(status, result.status);
    if (result.error) console.error(result.error);
    else checked.push({ ...selected[index], ...result });
    if (result.fingerprint) cache.record(tasks[index].cached.id, result.fingerprint);
  }
  const combine = project?.analyze(checked, status) ?? (({ findings }) => findings);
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

async function projectOptions(flags, rootOf, configured = {}) {
  const config = flags['project-config'];
  const isStdin = flags['stdin-filepath'] !== undefined;
  const isRequested = Boolean(flags['type-aware'] || flags['type-check']);
  if (isRequested && isStdin) throw new Error('Project checks require file or directory paths');
  if (!isRequested && (isStdin || !(configured.typeAware || configured.typeCheck))) {
    if (config !== undefined) throw new Error('--project-config requires --type-aware or --type-check');
    return;
  }
  const options = config === undefined ? undefined : readProjectConfig(config);
  if (options !== undefined) checkProject({}, options);
  return { ...(await tsconfigOptions(rootOf)), ...options, typeCheck: Boolean(flags['type-check']) };
}

function lintProject(flags, selected, checks) {
  const sources = projectSources(selected, Boolean(flags['type-aware'] || flags['type-check']));
  if (!sources) return;
  const members = selected.filter(({ file }) => Object.hasOwn(sources, file));
  // One analysis can serve both kinds of rules only if it runs on unedited files with one set of options.
  const options = new Set(members.map(({ settings }) => settings?.lint));
  const isShared = !flags.fix && !flags.cache && options.size === 1;
  return {
    isShared: (file) => isShared && Object.hasOwn(sources, file),
    analyze(checked, status) {
      for (const { file, code } of checked) if (Object.hasOwn(sources, file)) sources[file] = code;
      const project = status === 2 ? undefined : checks;
      if (isShared) {
        const result = verifyFiles(sources, { lint: [...options][0], project });
        return (item) => combineDiagnostics(item, result.lint[item.file], result.types[item.file], checks);
      }
      const result = project && checkProject(sources, project);
      return (item) => combineDiagnostics(item, result?.lint[item.file], result?.types[item.file], checks);
    },
  };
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
    if (!ignore.isPathValid(file) || path.win32.parse(file).root || (path.sep === '/' && file.includes('\\'))) {
      // A configuration asks for the checks where they are possible. A flag asks for all of them.
      if (!isRequested) continue;
      throw new Error(`${file}: Expected a project path under the current directory`);
    }
    hasTypeScript ||= language === 'typescript' || language === 'tsx';
    sources[file] = '';
  }
  return hasTypeScript ? sources : undefined;
}
