import path from 'node:path';

import { configResolver, overrideMatcher, readConfig } from './configFiles.mjs';
import { projectRules, rulesByCategory } from './lintRules.mjs';

const names = ['.oxlintrc.json', '.oxlintrc.jsonc', 'oxlint.config.ts'];
const severities = new Map([
  ...['off', 'allow', 0].map((name) => [name, 'off']),
  ...['warn', 'warning', 1].map((name) => [name, 'warning']),
  ...['error', 'deny', 2].map((name) => [name, 'error']),
]);
const defaultPlugins = ['oxc', 'typescript', 'unicorn'];
const categories = new Map(
  Object.entries(rulesByCategory).flatMap(([category, rules]) => rules.map((rule) => [rule, category]))
);
for (const rule of projectRules) categories.set(rule, 'correctness');
const plugins = new Set([...categories.keys()].map(pluginOf));

/** Resolves the lint options of each file: `{ lint, project }`, where `project` has the severities of project rules. */
export function lintConfigs(explicit, rootOf, note) {
  return configResolver(names, explicit, rootOf, async (file) => {
    const config = await readLayers(file);
    reportGaps(file, config, note);
    const overrides = await Promise.all(
      config.overrides.map(async (override) => ({ override, matches: await overrideMatcher(override) }))
    );
    const resolved = new Map();
    return {
      ignorePatterns: config.ignorePatterns,
      options: config.options,
      resolve(relative) {
        const layers = overrides.filter(({ matches }) => matches(relative));
        const key = layers.map(({ override }) => config.overrides.indexOf(override)).join(',');
        // Files with the same settings share one object, which lets project checks reuse the single-file analysis.
        if (!resolved.has(key)) resolved.set(key, settingsOf(config, layers));
        return resolved.get(key);
      },
    };
  });
}

/** Merges the configurations that `extends` names, the later ones over the earlier ones, below the file itself. */
async function readLayers(file, ancestors = []) {
  if (ancestors.includes(file)) throw new Error(`${file}: Circular extends`);
  return mergeLayers(await readConfig(file, await configSchema()), file, ancestors);
}

async function mergeLayers(config, file, ancestors) {
  const bases = [];
  for (const base of config.extends ?? []) {
    const layer =
      typeof base === 'string'
        ? readLayers(path.resolve(path.dirname(file), base), [...ancestors, file])
        : mergeLayers(base, file, ancestors);
    bases.push(await layer);
  }
  const layers = [...bases, config];
  const inherited = bases.flatMap((base) => base.plugins ?? []);
  const own = config.plugins ?? (inherited.length > 0 ? defaultPlugins : undefined);
  return {
    categories: Object.assign({}, ...layers.map((layer) => layer.categories)),
    rules: Object.assign({}, ...layers.map((layer) => normalizeRules(layer.rules))),
    overrides: layers.flatMap((layer) => layer.overrides ?? []),
    plugins: own && [...inherited, ...own],
    jsPlugins: layers.flatMap((layer) => layer.jsPlugins ?? []),
    sourceType: layers.findLast((layer) => layer.sourceType)?.sourceType,
    // Paths and limits of a shared configuration belong to the project it is written for.
    ignorePatterns: config.ignorePatterns,
    options: config.options ?? {},
  };
}

function settingsOf(config, layers) {
  let { plugins: enabled } = config;
  const rules = { ...config.rules };
  for (const { override } of layers) {
    if (override.plugins) enabled = [...(enabled ?? defaultPlugins), ...override.plugins];
    Object.assign(rules, normalizeRules(override.rules));
  }
  const active = enabled && new Set(enabled.map(normalizePlugin));
  const levels = {};
  for (const [rule, category] of categories) {
    const level = levelOf(rule, category, rules, config.categories, active);
    if (level) levels[rule] = level;
  }
  const entries = Object.entries(levels);
  return {
    lint: {
      rules: Object.fromEntries(entries.filter((entry) => !isProjectRule(entry))),
      ...(config.sourceType && { sourceType: config.sourceType }),
    },
    project: Object.fromEntries(entries.filter(isProjectRule)),
  };
}

function isProjectRule([rule]) {
  return projectRules.includes(rule);
}

function levelOf(rule, category, rules, categoryLevels, active) {
  const plugin = pluginOf(rule);
  if (category !== 'uncategorized' && plugin !== 'eslint' && active && !active.has(plugin)) return 'off';
  if (rules[rule] !== undefined) return severities.get(severityOf(rules[rule]));
  const level = categoryLevels[category];
  // Without a list of plugins, a category covers those that oxlint enables by default.
  const isOptional = ['react', 'jsx-a11y'].includes(plugin);
  if (isOptional && !active) return;
  if (level !== undefined) return severities.get(level);
  return isOptional && category === 'correctness' ? 'warning' : undefined;
}

function severityOf(value) {
  return Array.isArray(value) ? value[0] : value;
}

function pluginOf(rule) {
  return rule.includes('/') ? rule.slice(0, rule.indexOf('/')) : 'eslint';
}

function normalizePlugin(name) {
  return name === '@typescript-eslint' || name === 'typescript-eslint' ? 'typescript' : name.replaceAll('_', '-');
}

function normalizeRules(rules = {}) {
  return Object.fromEntries(Object.entries(rules).map(([name, value]) => [ruleName(name), value]));
}

/** The name of a rule in ultra-uni, or the given name if it does not have the rule. */
function ruleName(name) {
  const slash = name.lastIndexOf('/');
  const local = name.slice(slash + 1);
  const plugin = slash === -1 ? 'eslint' : normalizePlugin(name.slice(0, slash));
  // Plugins extend ESLint rules under the same name, and oxlint also finds the rules of a plugin without its prefix.
  const extended = plugin === 'typescript' || plugin === 'eslint' ? local : undefined;
  const candidates = [`${plugin}/${local}`, extended];
  if (slash === -1) candidates.push(...[...plugins].map((other) => `${other}/${local}`));
  return candidates.find((candidate) => categories.has(candidate)) ?? name;
}

/** Says what the configuration asks for and ultra-uni does not do, since a silent gap would look like a clean check. */
function reportGaps(file, config, note) {
  const enabled = enabledRules(config);
  const missing = new Set(enabled.map(([rule]) => rule).filter((rule) => !categories.has(rule)));
  const known = enabled.filter(([rule]) => categories.has(rule));
  const withOptions = new Set(
    known.filter(([, value]) => Array.isArray(value) && value.length > 1).map(([rule]) => rule)
  );
  const gaps = [];
  if (missing.size > 0) gaps.push(`does not have ${missing.size} of the enabled rules (${summarize(missing)})`);
  if (withOptions.size > 0) gaps.push(`ignores the options of ${summarize(withOptions)}`);
  if (config.jsPlugins.length > 0) gaps.push('does not load jsPlugins');
  if (config.options.typeCheck) gaps.push('reports type errors only with --type-check');
  const read = new Set(['denyWarnings', 'maxWarnings', 'typeAware', 'typeCheck']);
  const unread = Object.keys(config.options).filter((name) => !read.has(name));
  if (unread.length > 0) gaps.push(`does not read options.${unread.join(', options.')}`);
  if (gaps.length > 0) note(`${path.relative('.', file)}: ultra-uni ${gaps.join(', ')}`);
}

function enabledRules(config) {
  const layers = [config.rules, ...config.overrides.map((override) => normalizeRules(override.rules))];
  return layers
    .flatMap((rules) => Object.entries(rules))
    .filter(([, value]) => severities.get(severityOf(value)) !== 'off');
}

function summarize(rules) {
  const shown = [...rules].slice(0, 10).join(', ');
  return rules.size > 10 ? `${shown} and ${rules.size - 10} more` : shown;
}

async function configSchema() {
  const { z } = await import('zod');
  const severity = z.literal([...severities.keys()]);
  const rules = z.record(z.string(), z.union([severity, z.tuple([severity], z.unknown())]));
  const globs = z.union([z.string(), z.array(z.string())]);
  const shared = {
    plugins: z.array(z.string()).nullish(),
    jsPlugins: z.array(z.unknown()).nullish(),
    env: z.unknown().optional(),
    globals: z.unknown().optional(),
    rules: rules.optional(),
  };
  const config = z.strictObject({
    ...shared,
    $schema: z.unknown().optional(),
    settings: z.unknown().optional(),
    unsafe: z.unknown().optional(),
    categories: z.record(z.string(), severity).optional(),
    sourceType: z.enum(['auto', 'module']).optional(),
    ignorePatterns: z.array(z.string()).optional(),
    options: z
      .looseObject({ denyWarnings: z.boolean().optional(), maxWarnings: z.int().nonnegative().optional() })
      .optional(),
    overrides: z.array(z.strictObject({ ...shared, files: globs, excludeFiles: globs.optional() })).optional(),
    get extends() {
      return z.array(z.union([z.string(), config])).optional();
    },
  });
  return config;
}
