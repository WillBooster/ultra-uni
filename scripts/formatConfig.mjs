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

const names = ['.oxfmtrc.json', '.oxfmtrc.jsonc', 'oxfmt.config.ts', 'oxfmt.config.mts'];
// The default layout expands an object by its width and content, which no value of `objectWrap` asks for.
const profiles = {
  default: { printWidth: 100, singleQuote: false, trailingComma: 'all', objectWrap: [] },
  oxfmt: { printWidth: 120, singleQuote: true, trailingComma: 'es5', objectWrap: 'preserve' },
};

/** The values of the options that oxfmt applies to a language, as ultra-uni formats it. */
const inEveryLanguage = { endOfLine: 'lf', insertFinalNewline: true, tabWidth: 2 };
const inScripts = {
  ...inEveryLanguage,
  arrowParens: 'always',
  bracketSameLine: false,
  bracketSpacing: true,
  experimentalOperatorPosition: 'end',
  experimentalTernaries: false,
  jsxSingleQuote: false,
  quoteProps: 'as-needed',
  semi: true,
  singleAttributePerLine: false,
  useTabs: false,
};
const inData = { ...inEveryLanguage, bracketSpacing: true, printWidth: 100, useTabs: false };
const inJson = { ...inData, objectWrap: [] };
const inStyles = { ...inEveryLanguage, printWidth: 100, singleQuote: false, useTabs: false };
const inDocuments = { ...inScripts, ...profiles.default, embeddedLanguageFormatting: 'auto' };
const inMarkup = { ...inDocuments, htmlWhitespaceSensitivity: 'css' };
const layouts = {
  javascript: inScripts,
  typescript: inScripts,
  tsx: inScripts,
  css: inStyles,
  less: inStyles,
  // oxfmt has the same layout for both values.
  scss: { ...inStyles, trailingComma: ['all', 'es5'] },
  graphql: inData,
  json: inJson,
  json5: { ...inJson, quoteProps: 'as-needed', singleQuote: false, trailingComma: 'all' },
  jsonc: { ...inJson, trailingComma: 'none' },
  // A tab cannot indent YAML, and ultra-uni keeps its quotes.
  yaml: { ...inEveryLanguage, bracketSpacing: true, printWidth: 100, proseWrap: 'preserve', trailingComma: 'none' },
  html: inMarkup,
  markdown: { ...inDocuments, proseWrap: 'preserve' },
  vue: { ...inMarkup, vueIndentScriptAndStyle: false },
};

/** What ultra-uni leaves out. The result keeps the order and the text that the author wrote. */
const skipped = [
  'associations',
  'astro',
  'experimentalSortImports',
  'experimentalSortPackageJson',
  'experimentalTailwindcss',
  'jsdoc',
  'sortImports',
  'sortPackageJson',
  'sortTailwindcss',
  'svelte',
];

/**
 * Resolves the format options of each file, a function of its language because the languages differ in their options.
 * The function returns `{ options }`, or `{ conflict }` for a file that the layout of ultra-uni would rewrite against its
 * configuration.
 * As in `bun fmt`, `[fmt]` in bunfig.toml outranks the configuration of oxfmt, which outranks .editorconfig.
 */
export function formatConfigs(rootOf, note) {
  const oxfmt = configResolver(names, undefined, rootOf, async (file) =>
    readLayout(file, await readConfig(file, await oxfmtSchema()), note, '')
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
      if (shared?.options.editorconfig === false) return resolveLayout(own, shared);
      editorconfig ??= await editorconfigOptions(cwd);
      const useTabs = shared?.options.useTabs ?? own?.options.useTabs;
      return resolveLayout(own, shared, editorconfig(target, useTabs));
    },
  };
}

function resolveLayout(own, shared, editor) {
  // An empty `[fmt]` section still means the defaults of `bun fmt`.
  const sources = [editor, own, shared].filter(
    (layer) => layer && (layer === shared || Object.keys(layer.options).length > 0)
  );
  if (sources.length === 0) return;
  // Without a configuration of oxfmt, `bun fmt` starts from the defaults of Prettier.
  const prettier = !own && shared && shared.options.flavor !== 'oxfmt';
  const options = Object.assign(prettier ? { printWidth: 80 } : {}, ...sources.map((layer) => layer.options));
  if (!prettier && options.printWidth === 'off') delete options.printWidth;
  const files = sources.map(({ file }) => path.relative('.', file)).join(', ');
  return (language) => (layouts[language] ? profileOf(options, language, files) : {});
}

async function readLayout(file, config, note, section) {
  const { ignorePatterns, overrides: entries = [], $schema, ...base } = config;
  const used = [base, ...entries.map(({ options }) => options ?? {})];
  const gaps = skipped.filter((name) => used.some((options) => options[name]));
  if (gaps.length > 0) note(`${path.relative('.', file)}: ultra-uni does not support ${gaps.join(', ')}`);
  const { shape } = await bunfigSchema();
  const unknown = new Set(used.flatMap(Object.keys).filter((name) => !Object.hasOwn(shape, name)));
  if (unknown.size > 0) {
    const names = [...unknown].map((name) => section + name);
    note(`${path.relative('.', file)}: ultra-uni does not read ${names.join(', ')}`);
  }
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
  return readLayout(file, checkShape(file, await bunfigSchema(), parseToml(file).fmt), note, 'fmt.');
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
  const parsing = { cache: new Map(), unset: true };
  return (target, useTabs) => ({ file: name, options: layoutOf(parseFromFilesSync(target, files, parsing), useTabs) });
}

function layoutOf(properties, configuredTabs) {
  const { indent_size: size, indent_style: style, tab_width: tab } = properties;
  const useTabs = configuredTabs ?? { tab: true, space: false }[style];
  // Like oxfmt, uses `indent_size` only if spaces are asked for.
  const width = useTabs === false && size !== 'tab' ? (size ?? tab) : (tab ?? size);
  const options = {
    useTabs,
    tabWidth: numberOf(width),
    printWidth: properties.max_line_length === 'off' ? 'off' : numberOf(properties.max_line_length),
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
  const conflicts = conflictsOf(options, layouts[language]);
  if (layouts[language] !== inScripts) {
    return conflicts.length > 0 ? { conflict: `${conflicts.join(', ')} (${files})` } : {};
  }
  // The default layout can take the place of the defaults of oxfmt, but not of a value that a project chose.
  const layout = { ...profiles.default, objectWrap: undefined, ...options };
  const [closest] = Object.entries(profiles)
    .map(([profile, expected]) => ({ profile, gaps: conflictsOf(layout, expected) }))
    .toSorted((a, b) => a.gaps.length - b.gaps.length);
  conflicts.push(...closest.gaps);
  if (conflicts.length > 0) {
    throw new Error(
      `${files}: ultra-uni cannot format with ${conflicts.join(', ')}. Pass --profile to use one of its layouts`
    );
  }
  return { options: closest.profile === 'default' ? undefined : { profile: closest.profile } };
}

function conflictsOf(options, expected) {
  return Object.keys(expected)
    .filter((name) => options[name] !== undefined && ![expected[name]].flat().includes(options[name]))
    .map((name) => `${name} ${JSON.stringify(options[name])}`);
}

async function oxfmtSchema() {
  const { z } = await import('zod');
  return z.looseObject(schemaShape(z));
}

/** `bun fmt` also accepts its flags as keys. */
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
    htmlWhitespaceSensitivity: z.enum(['css', 'strict', 'ignore']).optional(),
    insertFinalNewline: flag,
    jsxSingleQuote: flag,
    objectWrap: z.enum(['preserve', 'collapse']).optional(),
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
        z.strictObject({ files: globs, excludeFiles: globs.optional(), options: z.looseObject(options).optional() })
      )
      .optional(),
  };
}
