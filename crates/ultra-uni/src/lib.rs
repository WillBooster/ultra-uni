mod cases;
pub mod clones;
mod conditional;
mod csharp;
mod detect;
pub mod extended;
mod format;
pub mod formatter;
mod functions;
mod js;
mod language;
mod layout;
mod lines;
mod lint;
mod merge;
mod metrics;
mod ncss;
mod ordering;
mod packed;
mod paged;
mod parse;
mod preprocessor;
mod rules;
pub mod syntax;
mod tree;
mod verify;
mod whitespace;
mod worker;

use std::{cell::OnceCell, collections::BTreeMap, ops::Range};

pub use clones::wasm::{find_prepared_clones, prepare_extended_file, prepare_file};
pub use functions::{CognitiveBlock, Contribution, FunctionDetails};
pub use js::typecheck;
pub use lines::LineMetrics;
pub use lint::Position;
pub use merge::{Complexity, FunctionMetrics};
pub use metrics::Detail;

use serde::Serialize;
use tree_sitter::{SourceView, Tree};
use wasm_bindgen::prelude::*;

use crate::clones::CloneSource;
use crate::language::{LANGUAGE_IDS, LanguageSpec};
use crate::preprocessor::Recovery;

#[wasm_bindgen(typescript_custom_section)]
const TYPES: &str = r#"
export type Language =
  | 'c' | 'cpp' | 'csharp' | 'css' | 'dart' | 'go' | 'graphql' | 'haskell' | 'html' | 'java' | 'javascript' | 'json'
  | 'json5' | 'jsonc' | 'jsp' | 'kotlin' | 'less' | 'markdown' | 'php' | 'python' | 'ruby' | 'rust' | 'scss' | 'text' | 'tsx'
  | 'typescript' | 'vue' | 'yaml' | 'zig';

export interface MetricsSummary {
  functionCount: number;
  cyclomaticComplexity: number;
  cognitiveComplexity: number;
  /** Non-commenting source statements. */
  ncss: number;
  maxNestingDepth: number;
  /** Present when the conditional directives of a C, C++, or C# file could not be analyzed, so that they count as no branches. */
  directivesIgnored?: true;
}

/** Only line counts are present in languages without complexity metrics. */
export interface Metrics extends Partial<MetricsSummary> {
  lines: { total: number; code: number; comment: number; blank: number };
  /** In the order they start. Nested functions are listed too. */
  functions?: FunctionMetrics[];
}

export interface FunctionMetrics {
  start: Position;
  end: Position;
  cyclomaticComplexity: number;
  cognitiveComplexity: number;
  ncss: number;
  maxNestingDepth: number;
}

export interface DetailedMetrics extends Metrics {
  /** UTF-8 length of the source. */
  bytes: number;
  /** One-based line numbers counted in lines.code, in source order. */
  codeLineNumbers: number[];
  functions?: DetailedFunctionMetrics[];
}

export interface ProjectMetrics<T extends DetailedMetrics = DetailedMetrics> {
  metrics: Record<string, T>;
  clones: CloneGroup[];
}

export interface PreparedFile<T extends DetailedMetrics = DetailedMetrics> {
  metrics: T;
  /** Opaque input to findPreparedClones. Transfer its buffer between workers. */
  cloneData: Uint32Array;
}

export interface ExtendedMetrics extends DetailedMetrics {
  halstead: Halstead;
  /** In functions order. Nested functions share slices of tokens. */
  functionExtras: FunctionExtras[];
  tokens: number[];
}

export interface FunctionExtras {
  halstead: Halstead;
  depDegree?: number;
  tokenStart: number;
  tokenEnd: number;
}

export interface Halstead {
  distinctOperators: number;
  distinctOperands: number;
  totalOperators: number;
  totalOperands: number;
  vocabulary: number;
  length: number;
  volume: number;
  difficulty: number;
  effort: number;
}

export interface DetailedFunctionMetrics extends FunctionMetrics {
  /** The declared name, or the name of the variable, field, or key that a function written as a value is bound to. */
  name?: string;
  /**
   * The type, module, or object that a function with a name is a member of, read from the syntax alone. A member of an
   * object literal has the path to the object, such as `api.admin` for `const api = { admin: { load() {} } }`.
   */
  containerName?: string;
  nodeType: string;
  /** Explicit input slots, excluding syntactic receivers. */
  parameterCount: number;
  /** In source order. The points sum to this function's cognitive complexity. */
  cognitiveContributions: CognitiveContribution[];
  cognitiveBlocks: CognitiveBlock[];
}

export interface CognitiveBlock {
  start: Position;
  end: Position;
  cognitiveComplexity: number;
  name?: string;
}

export interface CognitiveContribution {
  start: Position;
  points: number;
  kind: 'syntax' | 'logical' | 'directive' | 'nested-function' | 'function';
}

export interface Position {
  line: number;
  /** Counted in UTF-16 code units, like JavaScript string indices. */
  column: number;
}

export type Severity = 'error' | 'warning';

export interface Diagnostic {
  rule: Rule;
  severity: Severity;
  message: string;
  start: Position;
  end: Position;
  /** Set when `fix` can correct the problem. An `unsafe` fix may change what the program does. */
  fix?: 'safe' | 'unsafe';
}

export interface TypeCheckOptions {
  /** Check implicit any and nullability. Defaults to true. */
  strict?: boolean;
  /** Allow JSX syntax and imports resolved to TSX source. Defaults to true. */
  jsx?: boolean;
  /** Provide browser globals, including window and document. Defaults to true. */
  browser?: boolean;
  /** Require extensions on ECMAScript relative imports in NodeNext mode (default). */
  moduleResolution?: 'nodenext' | 'bundler';
  /** Allow explicit TypeScript source extensions. Defaults to true. */
  allowImportingTsExtensions?: boolean;
  /** Require type-only re-exports to use type-only syntax. Defaults to false. */
  isolatedModules?: boolean;
  /** Flag unused @ts-expect-error for simple scalar declarations and redundant directives. Defaults to false. */
  reportUnusedExpectError?: boolean;
}

export interface TypeDiagnostic {
  code: `TS${number}`;
  severity: 'error';
  message: string;
  start: Position;
  end: Position;
}

export type ProjectRule =
  | 'typescript/await-thenable'
  | 'typescript/no-floating-promises'
  | 'typescript/no-redundant-type-constituents'
  | 'typescript/unbound-method';

export interface ProjectOptions extends TypeCheckOptions {
  /** Set to false to run project lint without type diagnostics. */
  typeCheck?: boolean;
  rules?: Partial<Record<ProjectRule, Severity | 'off'>>;
}

export interface ProjectResults {
  types: Record<string, TypeDiagnostic[]>;
  lint: Record<string, (Omit<Diagnostic, 'rule' | 'fix'> & { rule: ProjectRule })[]>;
}

export interface VerifyOptions {
  /** Format before linting. Omit to leave formatting alone. */
  format?: FormatOptions;
  lint?: LintOptions;
  /** Apply safe fixes, or include potentially behavior-changing edits. */
  fix?: 'safe' | 'unsafe';
  /** Run project checks on the resulting files. */
  project?: ProjectOptions;
}

export interface VerifyResults {
  files: Record<string, string>;
  lint: Record<string, (Diagnostic | ProjectResults['lint'][string][number])[]>;
  types: ProjectResults['types'];
}

type LintLevel = Severity | 'off';
type EqualitySetting = LintLevel | readonly [LintLevel] | readonly [LintLevel, 'always' | 'smart']
  | readonly [LintLevel, 'smart', Record<string, never>]
  | readonly [LintLevel, 'always', { null?: 'always' | 'ignore' | 'never' }];

export interface LintOptions {
  /** Check top-level JavaScript, TypeScript and TSX bindings as module-local even without imports or exports. Defaults to 'auto'. */
  sourceType?: 'auto' | 'module';
  /** Set the severity of a rule, including opt-in style rules, or turn it off. */
  rules?: Partial<Record<Exclude<Rule, 'eqeqeq'>, LintLevel>> & { eqeqeq?: EqualitySetting };
}

export interface FixOptions extends LintOptions {
  /** Also applies the fixes that may change what the program does. */
  unsafe?: boolean;
}

export interface FormatOptions {
  /**
   * 'oxfmt' targets 120 columns in JavaScript, JSX, TypeScript, TSX, CSS, Less, SCSS, JSON, JSONC,
   * JSON5, GraphQL, YAML flow collections, HTML and Vue. Supported Markdown code fences and
   * script and style blocks in HTML and Vue use the same profile.
   */
  profile?: 'default' | 'oxfmt';
  /** Reorders groups of static imports. This can change module evaluation order. */
  sortImports?: boolean;
  /** Treat JSON as a package manifest. formatFiles and verifyFiles apply this only to package.json. */
  sortPackageJson?: boolean;
}

export interface CloneOptions {
  /** The least number of matching tokens in a copy, where statements of one shape count once. Defaults to 50. */
  minTokens?: number;
  /** Maximum tokens in consecutive skipped statements on either side. Edits within matched statements do not count. Defaults to unlimited. */
  maxGapTokens?: number;
  /** The least percentage of the tokens of the larger copy that must match, from 1 to 100. Defaults to 70. */
  minSimilarity?: number;
}

export interface CloneGroup {
  /** The matching lines of every copy but the largest. */
  redundantLines: number;
  /** In the order of their paths, then of their positions. */
  copies: CloneCopy[];
}

export interface CloneCopy {
  path: string;
  start: Position;
  end: Position;
  /** The tokens that match another copy. */
  tokens: number;
  /** The one-based lines of these tokens in ascending order. */
  lineNumbers: number[];
}

export interface EditResult {
  code: string;
  diagnostics: Diagnostic[];
}

export interface FormatResults {
  files: Record<string, string>;
  diagnostics: Record<string, Diagnostic[]>;
}

export type Rule =
  | 'bare-except'
  | 'duplicate-attribute'
  | 'duplicate-case'
  | 'duplicate-key'
  | 'empty-conditional'
  | 'syntax-error'
  | 'trailing-whitespace'
  | 'unreachable-code'
  | 'constructor-super'
  | 'for-direction'
  | 'getter-return'
  | 'no-async-promise-executor'
  | 'no-caller'
  | 'no-class-assign'
  | 'no-compare-neg-zero'
  | 'no-cond-assign'
  | 'no-const-assign'
  | 'no-constant-binary-expression'
  | 'no-constant-condition'
  | 'no-control-regex'
  | 'no-debugger'
  | 'no-delete-var'
  | 'no-dupe-class-members'
  | 'no-dupe-else-if'
  | 'no-dupe-keys'
  | 'no-duplicate-case'
  | 'no-empty-character-class'
  | 'no-empty-pattern'
  | 'no-empty-static-block'
  | 'no-eval'
  | 'no-extra-boolean-cast'
  | 'no-func-assign'
  | 'no-global-assign'
  | 'no-import-assign'
  | 'no-invalid-regexp'
  | 'no-irregular-whitespace'
  | 'no-loss-of-precision'
  | 'no-misleading-character-class'
  | 'no-new-native-nonconstructor'
  | 'no-nonoctal-decimal-escape'
  | 'no-obj-calls'
  | 'no-self-assign'
  | 'no-self-compare'
  | 'no-setter-return'
  | 'no-shadow-restricted-names'
  | 'no-sparse-arrays'
  | 'no-this-before-super'
  | 'no-unassigned-vars'
  | 'no-unreachable'
  | 'no-unsafe-finally'
  | 'no-unsafe-negation'
  | 'no-unsafe-optional-chaining'
  | 'no-unused-expressions'
  | 'no-unused-labels'
  | 'no-unused-private-class-members'
  | 'no-unused-vars'
  | 'no-useless-backreference'
  | 'no-useless-catch'
  | 'no-useless-escape'
  | 'no-useless-rename'
  | 'no-with'
  | 'use-isnan'
  | 'valid-typeof'
  | 'oxc/bad-array-method-on-arguments'
  | 'oxc/bad-char-at-comparison'
  | 'oxc/bad-comparison-sequence'
  | 'oxc/bad-match-all-arg'
  | 'oxc/bad-min-max-func'
  | 'oxc/bad-object-literal-comparison'
  | 'oxc/bad-replace-all-arg'
  | 'oxc/const-comparisons'
  | 'oxc/double-comparisons'
  | 'oxc/missing-throw'
  | 'oxc/number-arg-out-of-range'
  | 'oxc/only-used-in-recursion'
  | 'oxc/uninvoked-array-callback'
  | 'typescript/no-extra-non-null-assertion'
  | 'typescript/no-misused-new'
  | 'typescript/no-non-null-asserted-optional-chain'
  | 'typescript/no-this-alias'
  | 'typescript/no-unnecessary-parameter-property-assignment'
  | 'typescript/no-wrapper-object-types'
  | 'typescript/prefer-as-const'
  | 'typescript/prefer-namespace-keyword'
  | 'unicorn/no-await-in-promise-methods'
  | 'unicorn/no-empty-file'
  | 'unicorn/no-invalid-fetch-options'
  | 'unicorn/no-invalid-remove-event-listener'
  | 'unicorn/no-single-promise-in-promise-methods'
  | 'unicorn/no-unnecessary-await'
  | 'unicorn/no-useless-fallback-in-spread'
  | 'unicorn/no-useless-length-check'
  | 'unicorn/no-useless-spread'
  | 'unicorn/prefer-set-size'
  | 'unicorn/prefer-string-starts-ends-with'
  | 'eqeqeq'
  | 'object-shorthand'
  | 'jsx-a11y/alt-text'
  | 'jsx-a11y/anchor-has-content'
  | 'jsx-a11y/heading-has-content'
  | 'jsx-a11y/html-has-lang'
  | 'jsx-a11y/iframe-has-title'
  | 'jsx-a11y/img-redundant-alt'
  | 'jsx-a11y/media-has-caption'
  | 'jsx-a11y/mouse-events-have-key-events'
  | 'jsx-a11y/no-access-key'
  | 'jsx-a11y/no-autofocus'
  | 'jsx-a11y/no-distracting-elements'
  | 'jsx-a11y/scope'
  | 'jsx-a11y/tabindex-no-positive'
  | 'react/jsx-key'
  | 'react/jsx-no-comment-textnodes'
  | 'react/jsx-no-undef'
  | 'react/no-children-prop'
  | 'react/no-danger-with-children'
  | 'react/no-string-refs'
  | 'typescript/consistent-type-definitions'
  | 'typescript/no-explicit-any'
  | 'unicorn/no-array-for-each'
  | 'unicorn/no-array-reverse'
  | 'unicorn/no-array-sort'
  | 'unicorn/no-unnecessary-array-flat-depth'
  | 'unicorn/no-unnecessary-slice-end'
  | 'unicorn/prefer-node-protocol'
  | 'unicorn/prefer-number-properties'
  | 'unicorn/prefer-string-slice'
  | 'unicorn/prefer-string-trim-start-end'
  | 'unicorn/require-array-join-separator'
  | 'unicorn/require-number-to-fixed-digits-argument'
  | 'unicorn/throw-new-error'
  | 'promise/param-names'
  | 'typescript/consistent-type-imports'
  | 'typescript/explicit-function-return-type'
  | 'unicorn/catch-error-name'
  | 'unicorn/consistent-existence-index-check'
  | 'unicorn/consistent-function-scoping'
  | 'unicorn/escape-case'
  | 'unicorn/explicit-length-check'
  | 'unicorn/new-for-builtins'
  | 'unicorn/no-array-method-this-argument'
  | 'unicorn/no-array-reduce'
  | 'unicorn/no-await-expression-member'
  | 'unicorn/no-hex-escape'
  | 'unicorn/no-lonely-if'
  | 'unicorn/no-null'
  | 'unicorn/no-object-as-default-parameter'
  | 'unicorn/no-useless-undefined'
  | 'unicorn/numeric-separators-style'
  | 'unicorn/prefer-at'
  | 'unicorn/prefer-code-point'
  | 'unicorn/prefer-dom-node-append'
  | 'unicorn/prefer-global-this'
  | 'unicorn/prefer-optional-catch-binding'
  | 'unicorn/prefer-query-selector'
  | 'unicorn/prefer-spread'
  | 'unicorn/prefer-string-raw'
  | 'unicorn/prefer-string-replace-all'
  | 'unicorn/prefer-structured-clone'
  | 'unicorn/prefer-ternary'
  | 'unicorn/prefer-top-level-await'
  | 'unicorn/prefer-type-error'
  | 'unicorn/switch-case-braces'
  | 'unicorn/text-encoding-identifier-case';
"#;

#[wasm_bindgen(js_name = supportedLanguages, unchecked_return_type = "Language[]")]
pub fn supported_languages() -> Vec<String> {
    LANGUAGE_IDS.iter().map(|&id| id.to_owned()).collect()
}

/// The language of the file at `path`, judged by the path alone. Include its directories, because
/// some of them decide too.
#[wasm_bindgen(js_name = detectLanguage, unchecked_return_type = "Language | undefined")]
pub fn detect_language(path: &str) -> Option<String> {
    detect::detect(path).map(str::to_owned)
}

#[wasm_bindgen(js_name = detectMetricLanguage, skip_typescript)]
pub fn detect_metric_language(path: &str) -> Option<String> {
    let id = detect::detect(path)?;
    language::resolve(id)?.profile.map(|_| id.to_owned())
}

/// Parses `source` and returns its syntax tree as an S-expression.
#[wasm_bindgen(js_name = syntaxTree)]
pub fn syntax_tree(
    // Any string, as before `Language` existed, so existing typed callers still compile.
    #[wasm_bindgen(unchecked_param_type = "Language | (string & {})")] language: &str,
    source: &str,
) -> Result<String, JsError> {
    if let Some(tree) = parse::custom_syntax(language, source) {
        return worker::output(tree.to_sexp());
    }
    let (_, tree) = parse(language, source)?;
    let tree = tree.ok_or_else(|| JsError::new(&format!("{language} has no syntax tree")))?;
    worker::output(tree.root_node().to_sexp())
}

#[wasm_bindgen(unchecked_return_type = "Metrics")]
pub fn measure(
    #[wasm_bindgen(unchecked_param_type = "Language")] language: &str,
    source: &str,
) -> Result<JsValue, JsError> {
    to_js(&measure_source(language, source, Detail::Full).map_err(js_error)?)
}

/// Measure with code line numbers and function signatures in the same parse.
#[wasm_bindgen(js_name = measureDetailed, unchecked_return_type = "DetailedMetrics")]
pub fn measure_detailed(
    #[wasm_bindgen(unchecked_param_type = "Language")] language: &str,
    source: &str,
) -> Result<JsValue, JsError> {
    to_js(&measure_source(language, source, Detail::Detailed).map_err(js_error)?)
}

/// Detailed results with Halstead metrics, dependency degrees and a shared token sequence.
#[wasm_bindgen(js_name = measureExtended, unchecked_return_type = "ExtendedMetrics")]
pub fn measure_extended(
    #[wasm_bindgen(unchecked_param_type = "Language")] language: &str,
    source: &str,
) -> Result<JsValue, JsError> {
    to_js(&extended::measure_extended_source(language, source).map_err(js_error)?)
}

/// File totals without line counts or per-function results. Languages without
/// complexity metrics contribute zero to every total.
#[wasm_bindgen(js_name = measureSummary, unchecked_return_type = "MetricsSummary")]
pub fn measure_summary(
    #[wasm_bindgen(unchecked_param_type = "Language")] language: &str,
    source: &str,
) -> Result<JsValue, JsError> {
    to_js(&measure_source(language, source, Detail::Summary).map_err(js_error)?)
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Metrics {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code_line_numbers: Option<Vec<u32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lines: Option<LineMetrics>,
    #[serde(flatten)]
    pub complexity: Option<Complexity>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub directives_ignored: bool,
}

pub fn measure_source(language: &str, source: &str, detail: Detail) -> Result<Metrics, String> {
    read_metrics(language, source, detail, None, None)
}

pub fn measure_source_with_clones(
    language: &str,
    source: &str,
) -> Result<(Metrics, CloneSource), String> {
    let mut clones = CloneSource::default();
    let metrics = read_metrics(language, source, Detail::Detailed, Some(&mut clones), None)?;
    Ok((metrics, clones))
}

fn read_metrics(
    language: &str,
    source: &str,
    detail: Detail,
    clones: Option<&mut CloneSource>,
    mut tokens: Option<&mut extended::Tokens>,
) -> Result<Metrics, String> {
    let mut metrics = Metrics::new(source, detail);
    if detail == Detail::Summary {
        if parse::spec(language)?.profile.is_none() {
            metrics.complexity = Some(Complexity::default());
            return Ok(metrics);
        }
    } else if let Some(tree) = parse::custom_syntax(language, source) {
        metrics.lines = Some(lines::measure_syntax_lines(
            &tree,
            &mut metrics.code_line_numbers,
        ));
        return Ok(metrics);
    }
    let (spec, tree) = parse::parse(language, source)?;
    if detail != Detail::Summary {
        // Line counts cover the whole written file, including directives and every arm.
        metrics.lines = Some(lines::measure_lines(
            source,
            tree.as_ref(),
            &mut metrics.code_line_numbers,
        ));
    }
    let (Some(tree), Some(profile)) = (tree, spec.profile) else {
        return Ok(metrics);
    };
    let root = tree.root_node();
    let configured =
        preprocessor::read(source, language, root, Recovery::Repair).and_then(|directives| {
            directives
                .map(|directives| {
                    conditional::complexity(
                        source,
                        root,
                        &directives,
                        profile,
                        detail,
                        tokens.as_deref_mut(),
                    )
                })
                .transpose()
        });
    metrics.directives_ignored = configured.is_err();
    metrics.complexity = Some(match configured.ok().flatten() {
        Some(complexity) => {
            if let Some(clones) = clones {
                *clones = CloneSource::from_tree(source, root, profile);
            }
            complexity
        }
        None => {
            if let Some(tokens) = tokens {
                *tokens = extended::Tokens::read(language, source, root);
            }
            metrics::complexity(source, tree, profile, detail, clones)
        }
    });
    Ok(metrics)
}

impl Metrics {
    fn new(source: &str, detail: Detail) -> Self {
        let detailed = detail == Detail::Detailed;
        Self {
            bytes: detailed.then_some(source.len()),
            code_line_numbers: detailed.then(Vec::new),
            ..Self::default()
        }
    }
}

/// Check an in-memory TypeScript project. Keys are paths relative to the project root.
/// The result includes every supplied path, with one-based UTF-16 positions and exclusive ends.
#[wasm_bindgen(js_name = typeCheck, unchecked_return_type = "Record<string, TypeDiagnostic[]>")]
pub fn type_check(
    #[wasm_bindgen(unchecked_param_type = "Record<string, string>")] files: JsValue,
    #[wasm_bindgen(unchecked_optional_param_type = "TypeCheckOptions")] options: JsValue,
) -> Result<JsValue, JsValue> {
    let files = project_files(&files, false)?;
    let options = read_options(&options)?;
    to_js(&typecheck::check(&files, options).map_err(js_error)?).map_err(Into::into)
}

/// Check types and type-aware lint rules against the same in-memory project.
#[wasm_bindgen(js_name = checkProject, unchecked_return_type = "ProjectResults")]
pub fn check_project(
    #[wasm_bindgen(unchecked_param_type = "Record<string, string>")] files: JsValue,
    #[wasm_bindgen(unchecked_optional_param_type = "ProjectOptions")] options: JsValue,
) -> Result<JsValue, JsValue> {
    let files = project_files(&files, false)?;
    let options = read_options(&options)?;
    to_js(&typecheck::check_project(&files, options).map_err(js_error)?).map_err(Into::into)
}

#[wasm_bindgen(js_name = checkResolved, skip_typescript)]
pub fn check_resolved(
    files: JsValue,
    options: JsValue,
    shared: bool,
    declarations: JsValue,
) -> Result<JsValue, JsValue> {
    let files = project_files(&files, shared)?;
    let context = read_options(&declarations)?;
    if shared {
        let result = verify::run(files, read_options(&options)?, Some(&context))?;
        return to_js(&result).map_err(Into::into);
    }
    let project = read_options(&options)?;
    let result = typecheck::verify_project(&files, project, None, BTreeMap::new(), Some(&context))
        .map_err(js_error)?;
    to_js(&result).map_err(Into::into)
}

/// Format recognized paths and report syntax rejections alongside the unchanged originals.
#[wasm_bindgen(js_name = formatFiles, unchecked_return_type = "FormatResults")]
pub fn format_files(
    #[wasm_bindgen(unchecked_param_type = "Record<string, string>")] files: JsValue,
    #[wasm_bindgen(unchecked_optional_param_type = "FormatOptions")] options: JsValue,
) -> Result<JsValue, JsValue> {
    let files = project_files(&files, true)?;
    to_js(&verify::format(files, read_options(&options)?)?).map_err(Into::into)
}

/// Lint files by path, optionally formatting and fixing them before reporting diagnostics.
/// Paths and contents must be well-formed UTF-16. Unknown file types pass through unchanged.
#[wasm_bindgen(js_name = verifyFiles, unchecked_return_type = "VerifyResults")]
pub fn verify_files(
    #[wasm_bindgen(unchecked_param_type = "Record<string, string>")] files: JsValue,
    #[wasm_bindgen(unchecked_optional_param_type = "VerifyOptions")] options: JsValue,
) -> Result<JsValue, JsValue> {
    let files = project_files(&files, true)?;
    let options = read_options(&options)?;
    to_js(&verify::run(files, options, None)?).map_err(Into::into)
}

/// Finds copied code within and across files, with the most redundant lines first. Copies can
/// rename variables and edit statements. Files of languages without complexity metrics have none.
#[wasm_bindgen(js_name = findClones, unchecked_return_type = "CloneGroup[]")]
pub fn find_clones(
    #[wasm_bindgen(unchecked_param_type = "Record<string, string>")] files: JsValue,
    #[wasm_bindgen(unchecked_optional_param_type = "CloneOptions")] options: JsValue,
) -> Result<JsValue, JsValue> {
    let clones = compare_files(&files, &options, &mut |_, language, source| {
        CloneSource::read(language, source)
    })?;
    to_js(&clones).map_err(Into::into)
}

#[derive(Serialize)]
struct ProjectMetrics<T> {
    metrics: BTreeMap<String, T>,
    clones: Vec<clones::CloneGroup>,
}

/// Detailed metrics for each recognized path and copies within and across those files.
#[wasm_bindgen(js_name = measureFiles, unchecked_return_type = "ProjectMetrics")]
pub fn measure_files(
    #[wasm_bindgen(unchecked_param_type = "Record<string, string>")] files: JsValue,
    #[wasm_bindgen(unchecked_optional_param_type = "CloneOptions")] options: JsValue,
) -> Result<JsValue, JsValue> {
    project_metrics(&files, &options, measure_source_with_clones)
}

/// Extended metrics for each recognized path and copies within and across those files.
#[wasm_bindgen(js_name = measureExtendedFiles, unchecked_return_type = "ProjectMetrics<ExtendedMetrics>")]
pub fn measure_extended_files(
    #[wasm_bindgen(unchecked_param_type = "Record<string, string>")] files: JsValue,
    #[wasm_bindgen(unchecked_optional_param_type = "CloneOptions")] options: JsValue,
) -> Result<JsValue, JsValue> {
    project_metrics(
        &files,
        &options,
        extended::measure_extended_source_with_clones,
    )
}

fn project_metrics<T: Serialize>(
    files: &JsValue,
    options: &JsValue,
    measure: fn(&str, &str) -> Result<(T, CloneSource), String>,
) -> Result<JsValue, JsValue> {
    let mut metrics = BTreeMap::new();
    let clones = compare_files(files, options, &mut |path, language, source| {
        let (result, clones) = measure(language, source)?;
        metrics.insert(path.to_owned(), result);
        Ok(clones)
    })?;
    to_js(&ProjectMetrics { metrics, clones }).map_err(Into::into)
}

fn compare_files(
    files: &JsValue,
    options: &JsValue,
    read: &mut dyn FnMut(&str, &str, &str) -> Result<CloneSource, String>,
) -> Result<Vec<clones::CloneGroup>, JsValue> {
    let files = project_files(files, false)?;
    let options = read_options(options)?;
    let mut sources = BTreeMap::new();
    for (path, source) in files {
        let Some(language) = detect::detect(&path) else {
            continue;
        };
        let read = read(&path, language, &source).map_err(js_error)?;
        sources.insert(path, read);
    }
    clones::find_clones(&sources, options).map_err(|message| js_error(message).into())
}

fn project_files(
    files: &JsValue,
    returns_source: bool,
) -> Result<BTreeMap<String, String>, JsValue> {
    project_inputs(
        files,
        |value| {
            if !value.is_string() {
                return Err(JsError::new("Expected a string for each project file").into());
            }
            Ok(string_bytes(value))
        },
        |path, value| {
            let text = value.as_string().unwrap();
            if returns_source
                && text.contains(char::REPLACEMENT_CHARACTER)
                && *value != text.as_str()
            {
                return Err(
                    JsError::new(&format!("{path}: Expected well-formed UTF-16 source")).into(),
                );
            }
            Ok(text)
        },
    )
}

fn project_inputs<T>(
    files: &JsValue,
    input_bytes: impl Fn(&JsValue) -> Result<usize, JsValue>,
    read: impl Fn(&str, &JsValue) -> Result<T, JsValue>,
) -> Result<BTreeMap<String, T>, JsValue> {
    if !files.is_object() || is_array(files).map_err(worker::caught)? {
        return Err(JsError::new("Expected a map of project files").into());
    }
    let mut bytes = 0usize;
    let mut inputs = Vec::new();
    // Reserve the caller's inputs before copying any of them into Wasm.
    // A getter can return a different value if read a second time.
    for key in object_keys(files).map_err(worker::caught)? {
        let source = get_property(files, &key).map_err(worker::caught)?;
        bytes = bytes
            .saturating_add(string_bytes(&key))
            .saturating_add(input_bytes(&source)?);
        inputs.push((key, source));
    }
    worker::project_input(bytes)?;
    inputs
        .into_iter()
        .map(|(key, value)| {
            let path = key.as_string().unwrap();
            // Wasm string conversion replaces unpaired surrogates, which can merge distinct keys.
            if key != path.as_str() {
                return Err(JsError::new("Expected a well-formed UTF-16 project path").into());
            }
            let input = read(&path, &value)?;
            Ok((path, input))
        })
        .collect()
}

fn string_bytes(value: &JsValue) -> usize {
    value
        .unchecked_ref::<ProjectString>()
        .length()
        .saturating_mul(2)
}

#[wasm_bindgen(unchecked_return_type = "Diagnostic[]")]
pub fn lint(
    #[wasm_bindgen(unchecked_param_type = "Language")] language: &str,
    source: &str,
    #[wasm_bindgen(unchecked_optional_param_type = "LintOptions")] options: JsValue,
) -> Result<JsValue, JsValue> {
    let options = lint_options(&options)?;
    let mut diagnostics = diagnose(language, source, &options)?;
    options.apply(&mut diagnostics);
    to_js(&diagnostics).map_err(Into::into)
}

/// Applies the fixes that `lint` marks as safe, and with `unsafe: true` the others too. Returns
/// code with syntax errors, and code of languages without fixes, unchanged.
#[wasm_bindgen]
pub fn fix(
    #[wasm_bindgen(unchecked_param_type = "Language")] language: &str,
    source: &str,
    #[wasm_bindgen(unchecked_optional_param_type = "FixOptions")] options: JsValue,
) -> Result<String, JsValue> {
    let options = lint_options(&options)?;
    parse::spec(language).map_err(js_error)?;
    worker::output(lint::fix(source, language, &options, |text| {
        parse(language, text).ok()?.1
    }))
    .map_err(Into::into)
}

#[derive(Serialize)]
struct EditResult {
    code: String,
    diagnostics: Vec<lint::Diagnostic>,
}

/// Applies the same edits as `fix` and reports the remaining diagnostics as `lint` would.
#[wasm_bindgen(js_name = lintAndFix, unchecked_return_type = "EditResult")]
pub fn lint_and_fix(
    #[wasm_bindgen(unchecked_param_type = "Language")] language: &str,
    source: &str,
    #[wasm_bindgen(unchecked_optional_param_type = "FixOptions")] options: JsValue,
) -> Result<JsValue, JsValue> {
    let options = lint_options(&options)?;
    to_js(&edit(language, source, &options)?).map_err(Into::into)
}

fn edit(language: &str, source: &str, options: &lint::Options) -> Result<EditResult, JsError> {
    let (code, diagnostics) = lint::fix_rounds(
        source,
        language,
        options,
        |text| parse(language, text).ok()?.1,
        true,
    );
    let mut diagnostics = match diagnostics {
        Some(diagnostics) => diagnostics,
        None => diagnose(language, &code, options)?,
    };
    options.apply(&mut diagnostics);
    Ok(EditResult { code, diagnostics })
}

fn lint_options(value: &JsValue) -> Result<lint::Options, JsValue> {
    let options: lint::Options = read_options(value)?;
    options.validate().map_err(js_error)?;
    Ok(options)
}

fn read_options<T: Default + serde::de::DeserializeOwned>(value: &JsValue) -> Result<T, JsValue> {
    if value.is_undefined() {
        return Ok(T::default());
    }
    Ok(match stringify_json(value).map_err(worker::caught)? {
        Some(json) => serde_json::from_str(&json).map_err(JsError::from)?,
        None => T::default(),
    })
}

fn diagnose(
    language: &str,
    source: &str,
    options: &lint::Options,
) -> Result<Vec<lint::Diagnostic>, JsError> {
    if let Some(tree) = parse::custom_syntax(language, source) {
        let mut diagnostics = lint::custom_whitespace(language, &tree, options);
        let errors = tree.errors.into_iter();
        diagnostics.extend(lint::syntax_errors(
            source,
            errors.map(|error| (error.range, error.message)),
        ));
        return Ok(lint::sorted(diagnostics));
    }
    let (_, written) = parse(language, source)?;
    let Some(directives) = directives(language, source, written.as_ref(), Recovery::Repair)? else {
        let (code, tree) = parse_code(language, source, written)?;
        return Ok(lint::lint(language, source, code, &[], tree, options));
    };
    let nodes = written.map_or(0, |tree| tree.root_node().descendant_count());
    directives.diagnose(nodes, options).map_err(js_error)
}

#[derive(Clone, Copy, Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
struct FormatOptions {
    profile: formatter::Profile,
    sort_imports: bool,
    sort_package_json: bool,
}

/// Throws on syntax errors, but accepts JSON files without a value and any JSON5 syntax in `json`
/// and `jsonc`, even where `lint` reports them. Layout edits must preserve the parse
/// tree. Optional sorting runs after this check and can change evaluation order.
/// HTML and Vue compare normalized markup, so indentation can add or remove whitespace-only
/// text nodes from `syntaxTree`. In C and C++ the edits preserve tokens, and comments can move behind an operator or
/// brace. There, a syntax error of the grammar throws only if the code also looks incomplete at the
/// same place without it, because macros can make valid code look broken. Conditional directives
/// must pair up. The token layout needs balanced brackets in at least one view of the code and
/// skips unbalanced code in `#if 0`.
#[wasm_bindgen]
pub fn format(
    #[wasm_bindgen(unchecked_param_type = "Language")] language: &str,
    source: &str,
    #[wasm_bindgen(unchecked_optional_param_type = "FormatOptions")] options: JsValue,
) -> Result<String, JsValue> {
    worker::output(format_source(language, source, read_options(&options)?)?).map_err(Into::into)
}

/// Formats a file or returns its original text with the syntax errors that prevented formatting.
/// Throws when the failure has no syntax diagnostics.
#[wasm_bindgen(js_name = formatWithDiagnostics, unchecked_return_type = "EditResult")]
pub fn format_with_diagnostics(
    #[wasm_bindgen(unchecked_param_type = "Language")] language: &str,
    source: &str,
    #[wasm_bindgen(unchecked_optional_param_type = "FormatOptions")] options: JsValue,
) -> Result<JsValue, JsValue> {
    to_js(&format_edit(language, source, read_options(&options)?)?).map_err(Into::into)
}

fn format_edit(
    language: &str,
    source: &str,
    options: FormatOptions,
) -> Result<EditResult, JsError> {
    Ok(match format_source(language, source, options) {
        Ok(code) => EditResult {
            code,
            diagnostics: Vec::new(),
        },
        Err(error) => {
            let mut diagnostics = diagnose(language, source, &lint::Options::default())?;
            diagnostics.retain(|diagnostic| diagnostic.rule == "syntax-error");
            if diagnostics.is_empty() {
                return Err(error);
            }
            EditResult {
                code: source.to_owned(),
                diagnostics,
            }
        }
    })
}

fn format_source(language: &str, source: &str, options: FormatOptions) -> Result<String, JsError> {
    // Parsing comes later, because the trees of large files take much memory.
    match formatter::format_tokens(language, source) {
        Some(Ok(formatted)) => return Ok(formatted),
        Some(Err(formatter::Rejection::IncompleteStatement)) => {
            return Err(JsError::new(SYNTAX_ERROR));
        }
        _ => {}
    }
    let formatted = format_layout(language, source, options.profile)?;
    match ordering::order(language, &formatted, options) {
        Some(ordering::Sorted::Manifest(sorted)) => {
            format_layout(language, &sorted, options.profile)
        }
        Some(ordering::Sorted::Imports(sorted)) => Ok(sorted),
        None => Ok(formatted),
    }
}

fn format_layout(
    language: &str,
    source: &str,
    profile: formatter::Profile,
) -> Result<String, JsError> {
    let (_, written) = parse(language, source)?;
    let (code, tree) = parse_code(language, source, written)?;
    // The tree of a PHP prefix keeps the original byte offsets, so it describes the original text too.
    let original = &source[..code.len()];
    let directives = directives(language, original, tree.as_ref(), Recovery::Fail)?;
    match formatter::format_prepared(
        language,
        original,
        tree.as_ref(),
        directives.as_ref(),
        profile,
    ) {
        Some(Ok(formatted)) => return Ok(formatted + &source[code.len()..]),
        Some(Err(formatter::Rejection::SyntaxError)) => return Err(JsError::new(SYNTAX_ERROR)),
        Some(Err(_)) if matches!(language, "graphql" | "html" | "markdown" | "vue") => {
            return Ok(source.to_owned());
        }
        Some(Err(_)) | None => {}
    }
    if let Some(directives) = directives {
        return format_configurations(language, source, &directives);
    }
    let reparse = |text: &str| -> Result<Option<Reparsed>, JsError> {
        Ok(parse(language, text)?.1.map(|tree| (tree, Vec::new())))
    };
    let formatted = format_code(language, original, tree, None, reparse)?;
    let formatted = keep_crlf(language == "csharp", source, formatted);
    Ok(formatted + &source[code.len()..])
}

const SYNTAX_ERROR: &str = "Cannot format code with syntax errors";
const PARSE_FAILED: &str = "Could not parse a preprocessor configuration";

fn js_error(message: String) -> JsError {
    JsError::new(&message)
}

/// The conditional directives of a C, C++, or C# file, read from its tree as written.
fn directives<'a>(
    language: &'a str,
    source: &'a str,
    tree: Option<&Tree>,
    recovery: Recovery,
) -> Result<Option<preprocessor::Directives<'a>>, JsError> {
    let Some(tree) = tree else {
        return Ok(None);
    };
    preprocessor::read(source, language, tree.root_node(), recovery).map_err(js_error)
}

fn view(source: &str, excluded: Vec<Range<usize>>) -> Result<SourceView<'_>, String> {
    SourceView::selected(source, excluded)
        .map_err(|index| format!("Invalid exclusion at index {index}"))
}

/// A tree of reformatted text and the ranges that formatting keeps in it.
type Reparsed = (Tree, Vec<Range<usize>>);

/// Formats each configuration of a covering set and keeps each whitespace edit that every
/// configuration showing that whitespace makes, so conditional directive lines never change.
fn format_configurations(
    language: &str,
    source: &str,
    directives: &preprocessor::Directives,
) -> Result<String, JsError> {
    let selections = directives.format_selections().map_err(js_error)?;
    let mut structures = Vec::with_capacity(selections.len());
    let mut results = Vec::with_capacity(selections.len());
    for selection in selections {
        let excluded = directives.excluded(selection);
        let view = view(source, excluded).map_err(js_error)?;
        let (_, tree) = parse(language, view.code())?;
        let tree = tree.ok_or_else(|| JsError::new(PARSE_FAILED))?;
        let hidden = directives.hidden(selection);
        let reparse =
            |text: &str| match read_matching(language, directives, text).map_err(js_error)? {
                Some(other) => project_selection(language, &other, selection, text),
                None => Ok(None),
            };
        let structure = tree::Structure::new(&tree);
        let formatted = format_code(
            language,
            source,
            Some(tree),
            Some((&hidden, &structure)),
            reparse,
        )?;
        structures.push(structure);
        results.push((formatted, hidden));
    }
    let combined = whitespace::agree(source, &results);
    if combined != source {
        let Some(other) = read_matching(language, directives, &combined).map_err(js_error)? else {
            return Ok(source.to_owned());
        };
        for (selection, structure) in selections.iter().zip(&structures) {
            match project_selection(language, &other, selection, &combined)? {
                Some((candidate, _)) if structure.matches(&candidate) => {}
                _ => return Ok(source.to_owned()),
            }
        }
    }
    Ok(keep_crlf(true, source, combined))
}

/// The directives of `text`, a reformatted copy of the file of `directives`, or `None` if they
/// differ from `directives`.
fn read_matching<'a>(
    language: &'a str,
    directives: &preprocessor::Directives,
    text: &'a str,
) -> Result<Option<preprocessor::Directives<'a>>, String> {
    let (_, written) = parse::parse(language, text)?;
    let Some(written) = written else {
        return Ok(None);
    };
    let Ok(Some(other)) = preprocessor::read(text, language, written.root_node(), Recovery::Fail)
    else {
        return Ok(None);
    };
    Ok(directives.matches(&other).then_some(other))
}

/// Parses `text`, whose directives are `other`, in the configuration that `selection` describes.
fn project_selection(
    language: &str,
    other: &preprocessor::Directives,
    selection: &preprocessor::Selection,
    text: &str,
) -> Result<Option<Reparsed>, JsError> {
    let Ok(view) = view(text, other.excluded(selection)) else {
        return Ok(None);
    };
    let (_, tree) = parse(language, view.code())?;
    Ok(tree.map(|tree| (tree, other.hidden(selection))))
}

/// Restores CRLF in a uniformly CRLF file when kept text retains some of its CRLF line endings.
fn keep_crlf(applies: bool, source: &str, formatted: String) -> String {
    if applies
        && formatted != source
        && formatted.contains("\r\n")
        && source
            .split_inclusive('\n')
            .all(|line| !line.ends_with('\n') || line.ends_with("\r\n"))
    {
        return formatted.replace("\r\n", "\n").replace('\n', "\r\n");
    }
    formatted
}

/// Cleans whitespace, then applies layout edits that keep the tree that `reparse` gives.
fn format_code(
    language: &str,
    source: &str,
    tree: Option<Tree>,
    configuration: Option<(&[Range<usize>], &tree::Structure)>,
    reparse: impl Fn(&str) -> Result<Option<Reparsed>, JsError>,
) -> Result<String, JsError> {
    if tree.as_ref().is_some_and(lint::has_syntax_errors) {
        return Err(JsError::new(SYNTAX_ERROR));
    }
    let hidden = configuration.map_or(&[][..], |(ranges, _)| ranges);
    let formatted = format::format(language, source, tree.as_ref(), hidden);
    let Some(mut cleaned) = tree else {
        return Ok(formatted);
    };
    let original = OnceCell::new();
    let validate = |tree: Tree, text: &str| -> Result<Option<Reparsed>, JsError> {
        let expected = match configuration {
            Some((_, structure)) => structure,
            None => original.get_or_init(|| tree::Structure::new(&tree)),
        };
        drop(tree);
        Ok(reparse(text)?.filter(|(candidate, _)| expected.matches(candidate)))
    };
    let mut hidden = hidden.to_vec();
    if formatted != source {
        let Some((candidate, candidate_hidden)) = validate(cleaned, &formatted)? else {
            return Ok(source.to_owned());
        };
        cleaned = candidate;
        hidden = candidate_hidden;
    }
    let Some(styled) = layout::format_layout(language, &formatted, cleaned.root_node(), &hidden)
    else {
        return Ok(formatted);
    };
    Ok(if validate(cleaned, &styled)?.is_some() {
        styled
    } else {
        formatted
    })
}

/// `tree` is the tree of the whole `source`.
fn parse_code<'a>(
    language: &str,
    source: &'a str,
    tree: Option<Tree>,
) -> Result<(&'a str, Option<Tree>), JsError> {
    if language == "php"
        && let Some(tree) = &tree
        && let Some(offset) = format::php_halt_start(tree.root_node())
    {
        let code = &source[..offset];
        let (_, prefix) = parse(language, code)?;
        if prefix
            .as_ref()
            .is_some_and(|tree| !tree.root_node().has_error())
        {
            return Ok((code, prefix));
        }
    }
    Ok((source, tree))
}

fn parse(language: &str, source: &str) -> Result<(LanguageSpec, Option<Tree>), JsError> {
    parse::parse(language, source).map_err(js_error)
}

// Bind JavaScript built-ins directly to keep the dependency tree small.
#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_name = String)]
    type ProjectString;
    #[wasm_bindgen(method, getter, structural)]
    fn length(value: &ProjectString) -> usize;

    #[wasm_bindgen(catch, js_namespace = Array, js_name = isArray)]
    fn is_array(value: &JsValue) -> Result<bool, JsValue>;

    #[wasm_bindgen(catch, js_namespace = Object, js_name = keys)]
    fn object_keys(value: &JsValue) -> Result<Vec<JsValue>, JsValue>;

    #[wasm_bindgen(catch, js_namespace = Reflect, js_name = get)]
    fn get_property(value: &JsValue, key: &JsValue) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(js_namespace = JSON, js_name = parse)]
    fn parse_json(json: &str) -> JsValue;

    #[wasm_bindgen(catch, js_namespace = JSON, js_name = stringify)]
    fn stringify_json(value: &JsValue) -> Result<Option<String>, JsValue>;
}

fn to_js(value: &impl Serialize) -> Result<JsValue, JsError> {
    to_js_with_buffer(value, 0)
}

fn to_js_with_buffer(value: &impl Serialize, extra: usize) -> Result<JsValue, JsError> {
    let json = serde_json::to_string(value)?;
    // The decoded JSON and the JS objects built from it coexist during parsing.
    worker::response(json.len().saturating_mul(3).saturating_add(extra))?;
    Ok(parse_json(&json))
}
