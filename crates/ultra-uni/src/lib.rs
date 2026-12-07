mod csharp;
mod format;
mod language;
mod layout;
mod lint;
mod metrics;
mod rules;
mod tree;

use std::cell::RefCell;

use serde::Serialize;
use tree_sitter::{Parser, Tree};
use wasm_bindgen::prelude::*;

use crate::language::{LANGUAGE_IDS, LanguageSpec};

#[wasm_bindgen(typescript_custom_section)]
const TYPES: &str = r#"
export type Language =
  | 'c' | 'cpp' | 'csharp' | 'css' | 'dart' | 'haskell' | 'html' | 'java' | 'javascript' | 'jsp'
  | 'kotlin' | 'php' | 'python' | 'ruby' | 'rust' | 'text' | 'tsx' | 'typescript' | 'zig';

export interface Metrics {
  lines: { total: number; code: number; comment: number; blank: number };
  /** The complexity metrics are omitted for languages without functions or control flow (CSS, HTML, JSP, and text). */
  functionCount?: number;
  cyclomaticComplexity?: number;
  cognitiveComplexity?: number;
  maxNestingDepth?: number;
}

export interface Position {
  line: number;
  /** Counted in UTF-16 code units, like JavaScript string indices. */
  column: number;
}

export interface Diagnostic {
  rule: 'syntax-error' | 'trailing-whitespace' | 'unreachable-code' | 'debugger' | 'bare-except'
    | 'duplicate-case' | 'duplicate-key' | 'duplicate-attribute' | 'empty-conditional' | 'with-statement' | 'sparse-array';
  message: string;
  start: Position;
  end: Position;
}
"#;

#[wasm_bindgen(js_name = supportedLanguages, unchecked_return_type = "Language[]")]
pub fn supported_languages() -> Vec<String> {
    LANGUAGE_IDS.iter().map(|&id| id.to_owned()).collect()
}

/// Parses `source` and returns its syntax tree as an S-expression.
#[wasm_bindgen(js_name = syntaxTree)]
pub fn syntax_tree(
    // Any string, as before `Language` existed, so existing typed callers still compile.
    #[wasm_bindgen(unchecked_param_type = "Language | (string & {})")] language: &str,
    source: &str,
) -> Result<String, JsError> {
    let (_, tree) = parse(language, source)?;
    let tree = tree.ok_or_else(|| JsError::new(&format!("{language} has no syntax tree")))?;
    Ok(tree.root_node().to_sexp())
}

#[wasm_bindgen(unchecked_return_type = "Metrics")]
pub fn measure(
    #[wasm_bindgen(unchecked_param_type = "Language")] language: &str,
    source: &str,
) -> Result<JsValue, JsError> {
    let (spec, tree) = parse(language, source)?;
    to_js(&metrics::measure(source, tree.as_ref(), spec.profile))
}

#[wasm_bindgen(unchecked_return_type = "Diagnostic[]")]
pub fn lint(
    #[wasm_bindgen(unchecked_param_type = "Language")] language: &str,
    source: &str,
) -> Result<JsValue, JsError> {
    let (code, tree) = parse_code(language, source)?;
    to_js(&lint::lint(language, code, tree.as_ref(), source.len()))
}

/// Throws on syntax errors. Syntax-aware layout edits must preserve the parse tree.
/// HTML whitespace cleanup may add a trailing text node for the final newline.
#[wasm_bindgen]
pub fn format(
    #[wasm_bindgen(unchecked_param_type = "Language")] language: &str,
    source: &str,
) -> Result<String, JsError> {
    let (code, tree) = parse_code(language, source)?;
    let mut formatted = format_code(language, code, tree)?;
    if language == "csharp"
        && formatted != source
        && formatted.contains("\r\n")
        && source
            .split_inclusive('\n')
            .all(|line| !line.ends_with('\n') || line.ends_with("\r\n"))
    {
        formatted = formatted.replace("\r\n", "\n").replace('\n', "\r\n");
    }
    formatted.push_str(&source[code.len()..]);
    Ok(formatted)
}

fn format_code(language: &str, source: &str, tree: Option<Tree>) -> Result<String, JsError> {
    if tree.as_ref().is_some_and(lint::has_syntax_errors) {
        return Err(JsError::new("Cannot format code with syntax errors"));
    }
    let formatted = format::format(language, source, tree.as_ref());
    let Some(mut cleaned) = tree else {
        return Ok(formatted);
    };
    if formatted != source {
        let (_, candidate) = parse(language, &formatted)?;
        let candidate = candidate.unwrap();
        // HTML represents the final newline after a tag as a separate text node.
        let valid = if language == "html" {
            !lint::has_syntax_errors(&candidate)
        } else {
            tree::same_structure(&cleaned, &candidate)
        };
        if !valid {
            return Ok(source.to_owned());
        }
        cleaned = candidate;
    }
    let Some(styled) = layout::format_layout(language, &formatted, cleaned.root_node()) else {
        return Ok(formatted);
    };
    let (_, candidate) = parse(language, &styled)?;
    Ok(if tree::same_structure(&cleaned, &candidate.unwrap()) {
        styled
    } else {
        formatted
    })
}

fn parse_code<'a>(language: &str, source: &'a str) -> Result<(&'a str, Option<Tree>), JsError> {
    let (_, tree) = parse(language, source)?;
    if language == "php"
        && let Some(tree) = &tree
        && let Some(offset) = format::php_halt_start(tree.root_node(), source)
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

thread_local! {
    static PARSER: RefCell<Parser> = RefCell::new(Parser::new());
}

fn parse(language: &str, source: &str) -> Result<(LanguageSpec, Option<Tree>), JsError> {
    let spec = language::resolve(language)
        .ok_or_else(|| JsError::new(&format!("Unsupported language: {language}")))?;
    let Some(grammar) = &spec.grammar else {
        return Ok((spec, None));
    };
    let tree = PARSER.with_borrow_mut(|parser| -> Result<Tree, JsError> {
        if parser.language().as_deref() != Some(grammar) {
            parser.set_language(grammar)?;
        }
        parser
            .parse(source)
            .ok_or_else(|| JsError::new("Parsing was cancelled"))
    })?;
    Ok((spec, Some(tree)))
}

// Binds `JSON.parse` directly instead of via js-sys to keep the dependency tree small.
#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = JSON, js_name = parse)]
    fn parse_json(json: &str) -> JsValue;
}

fn to_js(value: &impl Serialize) -> Result<JsValue, JsError> {
    Ok(parse_json(&serde_json::to_string(value)?))
}
