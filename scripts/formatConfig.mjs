import path from 'node:path';

import { parse } from 'smol-toml';

import {
  checkShape,
  configResolver,
  findUpwards,
  ignored,
  overrideMatcher,
  readConfig,
  readText,
} from './configFiles.mjs';

const names = ['.oxfmtrc.json', '.oxfmtrc.jsonc', 'oxfmt.config.ts'];
const profiles = {
  default: { printWidth: 100, singleQuote: false, trailingComma: 'all' },
  oxfmt: { printWidth: 120, singleQuote: true, trailingComma: 'es5' },
};

/** The values that every layout of ultra-uni has. Another value would reformat a project against its configuration. */
const fixed = {
  embeddedLanguageFormatting: 'auto',
  endOfLine: 'lf',
  insertFinalNewline: true,
  proseWrap: 'preserve',
  tabWidth: 2,
  useTabs: false,
  vueIndentScriptAndStyle: false,
};
const fixedInScripts = {
  arrowParens: 'always',
  bracketSameLine: false,
  bracketSpacing: true,
  experimentalOperatorPosition: 'end',
  experimentalTernaries: false,
  jsxSingleQuote: false,
  quoteProps: 'as-needed',
  semi: true,
  singleAttributePerLine: false,
};

/** What ultra-uni leaves out. The result keeps the order and the text that the author wrote. */
const skipped = [
  'associations',
  'astro',
  'htmlWhitespaceSensitivity',
  'jsdoc',
  'objectWrap',
  'sortImports',
  'sortPackageJson',
  'sortTailwindcss',
  'svelte',
];

/** The languages that oxfmt formats too. Its options say nothing about the others. */
const covered = new Set(
  'css graphql html javascript json json5 jsonc less markdown scss tsx typescript vue yaml'.split(' ')
);

/**
 * Resolves the format options of each file, a function of its language because the languages differ in their options.
 * As in `bun fmt`, `[fmt]` in bunfig.toml outranks the configuration of oxfmt, which outranks .editorconfig.
 */
export function formatConfigs(rootOf, note) {
  const oxfmt = configResolver(names, undefined, rootOf, async (file) =>
    readLayout(file, await readConfig(file, await oxfmtSchema()), note)
  );
  const cwd = process.cwd();
  const bunfig = findUpwards('bunfig.toml', cwd, (directory) => rootOf(directory) === directory, hasFmtSection);
  const section =
    bunfig === undefined ? undefined : configResolver([], bunfig, rootOf, (file) => readBunfig(file, note));
  let editorconfig;
  return {
    async settings(target) {
      const own = await oxfmt.settings(target);
      const shared = await section?.settings(target);
      if (own === ignored || shared === ignored) return ignored;
      editorconfig ??= await editorconfigOptions(cwd);
      const layers = [shared?.options.editorconfig === false ? undefined : editorconfig(target), own, shared];
      const sources = layers.filter((layer) => layer && Object.keys(layer.options).length > 0);
      if (sources.length === 0) return;
      // Without a configuration of oxfmt, `bun fmt` starts from the defaults of Prettier.
      const defaults = !own && shared && shared.options.flavor !== 'oxfmt' ? { printWidth: 80 } : {};
      const options = Object.assign(defaults, ...sources.map((layer) => layer.options));
      const files = sources.map(({ file }) => path.relative('.', file)).join(', ');
      return (language) => (covered.has(language) ? profileOf(options, language, files) : undefined);
    },
  };
}

async function readLayout(file, config, note) {
  const { ignorePatterns, overrides: entries = [], $schema, ...base } = config;
  const used = [base, ...entries.map(({ options }) => options ?? {})];
  const gaps = skipped.filter((name) => used.some((options) => options[name]));
  if (gaps.length > 0) note(`${path.relative('.', file)}: ultra-uni does not support ${gaps.join(', ')}`);
  const overrides = await Promise.all(
    entries.map(async (override) => ({ options: override.options, matches: await overrideMatcher(override) }))
  );
  return {
    ignorePatterns,
    resolve(relative) {
      const layers = overrides.filter(({ matches }) => matches(relative)).map(({ options }) => options);
      return { file, options: Object.assign({}, base, ...layers) };
    },
  };
}

function hasFmtSection(file) {
  return Object.hasOwn(parseToml(file), 'fmt');
}

async function readBunfig(file, note) {
  const schema = await bunfigSchema();
  const config = checkShape(file, schema, parseToml(file).fmt);
  const unknown = Object.keys(config).filter((name) => !Object.hasOwn(schema.shape, name));
  if (unknown.length > 0) note(`${path.relative('.', file)}: ultra-uni does not read fmt.${unknown.join(', fmt.')}`);
  return readLayout(file, config, note);
}

function parseToml(file) {
  try {
    return parse(readText(file));
  } catch (error) {
    throw new Error(`${file}: ${error.message}`, { cause: error });
  }
}

/** Like oxfmt, reads only the nearest .editorconfig from the working directory up, even outside the repository. */
async function editorconfigOptions(cwd) {
  const name = findUpwards('.editorconfig', cwd);
  if (name === undefined) return () => {};
  const { parseFromFilesSync } = await import('editorconfig');
  const files = [{ name, contents: Buffer.from(readText(name)) }];
  return (target) => ({ file: name, options: layoutOf(parseFromFilesSync(target, files)) });
}

function layoutOf(properties) {
  const width = properties.indent_size === 'tab' ? properties.tab_width : properties.indent_size;
  const options = {
    useTabs: { tab: true, space: false }[properties.indent_style],
    tabWidth: numberOf(width ?? properties.tab_width),
    printWidth: numberOf(properties.max_line_length),
    singleQuote: { single: true, double: false }[properties.quote_type],
    endOfLine: properties.end_of_line,
    insertFinalNewline: { true: true, false: false }[properties.insert_final_newline],
  };
  return Object.fromEntries(Object.entries(options).filter(([, value]) => value !== undefined));
}

function numberOf(value) {
  return typeof value === 'number' ? value : undefined;
}

function profileOf(options, language, files) {
  const isScript = ['javascript', 'typescript', 'tsx'].includes(language);
  const expected = isScript ? { ...fixed, ...fixedInScripts } : fixed;
  const conflicts = conflictsOf(options, expected);
  const layout = { ...profiles.default, ...options };
  const profile = Object.keys(profiles).find((name) => conflictsOf(layout, profiles[name]).length === 0);
  if (isScript && !profile) conflicts.push(...conflictsOf(layout, profiles.default));
  if (conflicts.length > 0) {
    throw new Error(
      `${files}: ultra-uni cannot format with ${conflicts.join(', ')}. Pass --profile to use one of its layouts`
    );
  }
  return isScript && profile !== 'default' ? { profile } : undefined;
}

function conflictsOf(options, expected) {
  return Object.keys(expected)
    .filter((name) => options[name] !== undefined && options[name] !== expected[name])
    .map((name) => `${name} ${JSON.stringify(options[name])}`);
}

async function oxfmtSchema() {
  const { z } = await import('zod');
  return z.strictObject(schemaShape(z));
}

/** `bun fmt` also accepts its flags as keys. Those that do not change the layout are only named in a note. */
async function bunfigSchema() {
  const { z } = await import('zod');
  return z.looseObject({
    ...schemaShape(z),
    editorconfig: z.boolean().optional(),
    endOfLine: z.enum(['lf', 'crlf', 'cr', 'auto']).optional(),
    experimentalTernaries: z.boolean().optional(),
    flavor: z.enum(['oxfmt', 'prettier']).optional(),
  });
}

function schemaShape(z) {
  const flag = z.boolean().optional();
  const options = {
    ...Object.fromEntries(skipped.map((name) => [name, z.unknown().optional()])),
    arrowParens: z.enum(['always', 'avoid']).optional(),
    bracketSameLine: flag,
    bracketSpacing: flag,
    embeddedLanguageFormatting: z.enum(['auto', 'off']).optional(),
    endOfLine: z.enum(['lf', 'crlf', 'cr']).optional(),
    experimentalOperatorPosition: z.enum(['start', 'end']).optional(),
    insertFinalNewline: flag,
    jsxSingleQuote: flag,
    printWidth: z.int().positive().optional(),
    proseWrap: z.enum(['always', 'never', 'preserve']).optional(),
    quoteProps: z.enum(['as-needed', 'consistent', 'preserve']).optional(),
    semi: flag,
    singleAttributePerLine: flag,
    singleQuote: flag,
    tabWidth: z.int().positive().optional(),
    trailingComma: z.enum(['all', 'es5', 'none']).optional(),
    useTabs: flag,
    vueIndentScriptAndStyle: flag,
  };
  const globs = z.union([z.string(), z.array(z.string())]);
  return {
    ...options,
    $schema: z.unknown().optional(),
    ignorePatterns: z.array(z.string()).optional(),
    overrides: z
      .array(
        z.strictObject({ files: globs, excludeFiles: globs.optional(), options: z.strictObject(options).optional() })
      )
      .optional(),
  };
}
