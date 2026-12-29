import path from 'node:path';

import { configResolver, overrideMatcher, readConfig } from './configFiles.mjs';
import { projectRules, rulesByCategory } from './lintRules.mjs';

const names = ['.oxlintrc.json', '.oxlintrc.jsonc', 'oxlint.config.ts', 'oxlint.config.mts'];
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
const categoryNames = ['correctness', 'nursery', 'pedantic', 'perf', 'restriction', 'style', 'suspicious'];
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
      resolve(relative, target) {
        const name = relative.startsWith('../') ? target.replaceAll(path.sep, '/') : relative;
        const layers = overrides.filter(({ matches }) => matches(name));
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
  const hasPlugins = layers.some((layer) => layer.plugins);
  return {
    categories: Object.assign({}, ...layers.map((layer) => layer.categories)),
    rules: Object.assign({}, ...layers.map((layer) => normalizeRules(layer.rules))),
    overrides: layers.flatMap((layer) => layer.overrides ?? []),
    plugins: hasPlugins ? layers.flatMap((layer) => layer.plugins ?? defaultPlugins) : undefined,
    jsPlugins: layers.flatMap((layer) => [layer, ...(layer.overrides ?? [])].flatMap((part) => part.jsPlugins ?? [])),
    sourceType: layers.findLast((layer) => layer.sourceType)?.sourceType,
    options: Object.assign({}, ...layers.map((layer) => layer.options)),
    unread: [...new Set(layers.flatMap(unreadSettings))],
    // The paths of a shared configuration belong to the project it is written for.
    ignorePatterns: config.ignorePatterns,
  };
}

/** What a configuration or an override of it sets and ultra-uni does not read. */
function unreadSettings({ env, globals, settings, overrides = [], unread = [] }) {
  const environments = Object.entries(env ?? {}).filter(([name, value]) => name !== 'builtin' && value);
  const own = { env: environments, globals: Object.keys(globals ?? {}), settings: Object.keys(settings ?? {}) };
  const names = Object.keys(own).filter((name) => own[name].length > 0);
  return [...unread, ...names, ...overrides.flatMap(unreadSettings)];
}

function settingsOf(config, layers) {
  const base = pluginSet(config.plugins ?? defaultPlugins);
  const levels = {};
  for (const [rule, category] of categories) {
    const level = levelOf(rule, category, config.rules, config.categories, base);
    if (level) levels[rule] = level;
  }
  applyOverrides(
    levels,
    layers.map(({ override }) => override),
    config.categories,
    base
  );
  const entries = Object.entries(levels);
  return {
    lint: {
      rules: Object.fromEntries(entries.filter((entry) => !isProjectRule(entry))),
      ...(config.sourceType && { sourceType: config.sourceType }),
    },
    project: Object.fromEntries(entries.filter(isProjectRule)),
  };
}

/**
 * Applies overrides like oxlint. The first one with another list than all of them together turns on the categories of
 * all added plugins. The rules of an override can only be those of the configuration's plugins and its own.
 */
function applyOverrides(levels, overrides, categoryLevels, base) {
  const all = pluginSet([...base, ...overrides.flatMap(({ plugins }) => plugins ?? [])]);
  let isPending = all.size > base.size;
  for (const { plugins, rules } of overrides) {
    if (isPending && plugins && pluginSet(plugins).size < all.size) {
      isPending = false;
      enableAddedPlugins(levels, categoryLevels, base, all);
    }
    const active = pluginSet([...base, ...(plugins ?? [])]);
    for (const [rule, value] of Object.entries(normalizeRules(rules))) {
      if (categories.has(rule) && isActive(rule, categories.get(rule), active)) levels[rule] = ruleSetting(rule, value);
    }
  }
}

function enableAddedPlugins(levels, categoryLevels, base, all) {
  for (const [rule, category] of categories) {
    if (isActive(rule, category, base) || (levels[rule] ?? 'off') !== 'off') continue;
    levels[rule] = levelOf(rule, category, {}, categoryLevels, all);
  }
}

function pluginSet(plugins) {
  return new Set(plugins.map(normalizePlugin));
}

function isProjectRule([rule]) {
  return projectRules.includes(rule);
}

function levelOf(rule, category, rules, categoryLevels, active) {
  const plugin = pluginOf(rule);
  if (!isActive(rule, category, active)) return 'off';
  if (rules[rule] !== undefined) return ruleSetting(rule, rules[rule]);
  const level = categoryLevels[category];
  if (level !== undefined) return severities.get(level);
  return ['react', 'jsx-a11y'].includes(plugin) && category === 'correctness' ? 'warning' : undefined;
}

function isActive(rule, category, active) {
  const plugin = pluginOf(rule);
  return category === 'uncategorized' || plugin === 'eslint' || active.has(plugin);
}

function ruleSetting(rule, value) {
  const level = severities.get(severityOf(value));
  return rule === 'eqeqeq' && Array.isArray(value) ? [level, ...value.slice(1)] : level;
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
    known.filter(([rule, value]) => rule !== 'eqeqeq' && Array.isArray(value) && value.length > 1).map(([rule]) => rule)
  );
  const gaps = [];
  if (missing.size > 0) gaps.push(`does not have ${missing.size} of the enabled rules (${summarize(missing)})`);
  if (withOptions.size > 0) gaps.push(`ignores the options of ${summarize(withOptions)}`);
  if (config.jsPlugins.length > 0) gaps.push('does not load jsPlugins');
  const read = new Set(['denyWarnings', 'maxWarnings', 'typeAware']);
  const unread = Object.keys(config.options).filter((name) => !read.has(name));
  const ignored = [...config.unread, ...unread.map((name) => `options.${name}`)];
  if (ignored.length > 0) gaps.push(`does not read ${ignored.join(', ')}`);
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
    env: z.record(z.string(), z.unknown()).nullish(),
    globals: z.record(z.string(), z.unknown()).nullish(),
    rules: rules.optional(),
  };
  const config = z.strictObject({
    ...shared,
    $schema: z.unknown().optional(),
    settings: z.record(z.string(), z.unknown()).nullish(),
    unsafe: z.unknown().optional(),
    categories: z.partialRecord(z.enum(categoryNames), severity).optional(),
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
