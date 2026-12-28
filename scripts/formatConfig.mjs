import path from 'node:path';

import { configResolver, overrideMatcher, readConfig } from './configFiles.mjs';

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

/** Resolves the format options of each file, a function of its language because the languages differ in their options. */
export function formatConfigs(rootOf, note) {
  return configResolver(names, undefined, rootOf, async (file) => {
    const { ignorePatterns, overrides: entries = [], $schema, ...base } = await readConfig(file, await configSchema());
    const shown = path.relative('.', file);
    const used = [base, ...entries.map(({ options }) => options ?? {})];
    const gaps = skipped.filter((name) => used.some((options) => options[name]));
    if (gaps.length > 0) note(`${shown}: ultra-uni does not support ${gaps.join(', ')}`);
    const overrides = await Promise.all(
      entries.map(async (override) => ({ options: override.options, matches: await overrideMatcher(override) }))
    );
    return {
      ignorePatterns,
      resolve(relative) {
        const layers = overrides.filter(({ matches }) => matches(relative)).map(({ options }) => options);
        const options = Object.assign({}, base, ...layers);
        return (language) => profileOf(options, language, shown);
      },
    };
  });
}

function profileOf(options, language, file) {
  const isScript = ['javascript', 'typescript', 'tsx'].includes(language);
  const expected = isScript ? { ...fixed, ...fixedInScripts } : fixed;
  const conflicts = conflictsOf(options, expected);
  const layout = { ...profiles.default, ...options };
  const profile = Object.keys(profiles).find((name) => conflictsOf(layout, profiles[name]).length === 0);
  if (isScript && !profile) conflicts.push(...conflictsOf(layout, profiles.default));
  if (conflicts.length > 0) {
    throw new Error(
      `${file}: ultra-uni cannot format with ${conflicts.join(', ')}. Pass --profile to use one of its layouts`
    );
  }
  return isScript && profile !== 'default' ? { profile } : undefined;
}

function conflictsOf(options, expected) {
  return Object.keys(expected)
    .filter((name) => options[name] !== undefined && options[name] !== expected[name])
    .map((name) => `${name} ${JSON.stringify(options[name])}`);
}

async function configSchema() {
  const { z } = await import('zod');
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
  return z.strictObject({
    ...options,
    $schema: z.unknown().optional(),
    ignorePatterns: z.array(z.string()).optional(),
    overrides: z
      .array(
        z.strictObject({ files: globs, excludeFiles: globs.optional(), options: z.strictObject(options).optional() })
      )
      .optional(),
  });
}
