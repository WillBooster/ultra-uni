mod csharp;
mod format;
mod language;
mod layout;
mod lint;
mod metrics;
mod rules;
mod tree;

use std::{cell::RefCell, ops::Range};

use serde::Serialize;
use tree_sitter::{Parser, SourceView, Tree};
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
    #[wasm_bindgen(unchecked_optional_param_type = "string[]")] symbols: Option<JsValue>,
) -> Result<JsValue, JsError> {
    let (spec, tree) = parse(language, source)?;
    // Line counts cover the whole written file, including directives and hidden branches.
    let lines = metrics::measure_lines(source, tree.as_ref());
    let symbols = parse_symbols(symbols)?;
    let Selection { view, hidden } = select(language, source, symbols.as_deref())?;
    // A build that hides nothing parses the same text as the written file.
    let selected = if hidden.is_empty() {
        tree
    } else {
        parse(language, view.code())?.1
    };
    to_js(&metrics::measure(
        lines,
        view.code(),
        selected.as_ref(),
        spec.profile,
    ))
}

#[wasm_bindgen(unchecked_return_type = "Diagnostic[]")]
pub fn lint(
    #[wasm_bindgen(unchecked_param_type = "Language")] language: &str,
    source: &str,
    #[wasm_bindgen(unchecked_optional_param_type = "string[]")] symbols: Option<JsValue>,
) -> Result<JsValue, JsError> {
    let symbols = parse_symbols(symbols)?;
    let Selection { view, hidden } = select(language, source, symbols.as_deref())?;
    let (code, tree) = parse_code(language, view.code())?;
    to_js(&lint::lint(language, source, code, &hidden, tree.as_ref()))
}

struct Build<'a> {
    language: &'a str,
    symbols: Option<&'a [String]>,
    /// Text that the build hides from the parser, which formatting keeps byte for byte.
    hidden: &'a [Range<usize>],
}

/// A tree of reformatted text and the ranges its build hides.
type Reparsed = (Tree, Vec<Range<usize>>);

/// Throws on syntax errors. Syntax-aware layout edits must preserve the parse tree.
/// HTML whitespace cleanup may add a trailing text node for the final newline.
#[wasm_bindgen]
pub fn format(
    #[wasm_bindgen(unchecked_param_type = "Language")] language: &str,
    source: &str,
    #[wasm_bindgen(unchecked_optional_param_type = "string[]")] symbols: Option<JsValue>,
) -> Result<String, JsError> {
    let symbols = parse_symbols(symbols)?;
    let symbols = symbols.as_deref();
    let Selection { view, hidden } = select(language, source, symbols)?;
    let (code, tree) = parse_code(language, view.code())?;
    let build = Build {
        language,
        symbols,
        hidden: &hidden,
    };
    // The selected tree keeps the original byte offsets, so it describes the original text too.
    let original = &source[..code.len()];
    let mut formatted = format_code(&build, original, tree)?;
    if (language == "csharp" || !hidden.is_empty())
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

struct Selection<'a> {
    view: SourceView<'a>,
    /// Directive lines and disabled branches with their line endings, in order and disjoint.
    hidden: Vec<Range<usize>>,
}

/// Rejects anything but an array of strings, which wasm-bindgen's `Vec<String>` conversion would
/// accept from any array-like value, such as a string.
fn parse_symbols(symbols: Option<JsValue>) -> Result<Option<Vec<String>>, JsError> {
    symbols
        .map(|symbols| {
            stringify_json(&symbols)
                .as_deref()
                .and_then(|json| serde_json::from_str(json).ok())
                .ok_or_else(|| JsError::new("symbols must be an array of strings"))
        })
        .transpose()
}

/// The written file when `symbols` is `None`, or the build that defines `symbols`: C# project
/// symbols, or C and C++ `-D` arguments.
fn select<'a>(
    language: &str,
    source: &'a str,
    symbols: Option<&[String]>,
) -> Result<Selection<'a>, JsError> {
    let Some(symbols) = symbols else {
        return Ok(Selection {
            view: SourceView::written(source),
            hidden: Vec::new(),
        });
    };
    let symbols: Vec<&str> = symbols.iter().map(String::as_str).collect();
    // The grammar crates share the projection shape but not its types.
    macro_rules! project {
        ($grammar:ident) => {
            $grammar::configuration::select(source, Some(&symbols)).map(|projection| {
                let bodies = projection.branches.iter().filter(|branch| !branch.active);
                let bodies = bodies.map(|branch| branch.body.clone()).collect();
                (projection.view, bodies)
            })
        };
    }
    let (view, bodies): (SourceView, Vec<Range<usize>>) = match language {
        "c" => project!(tree_sitter_c),
        "cpp" => project!(tree_sitter_cpp),
        "csharp" => project!(tree_sitter_c_sharp),
        _ => {
            return Err(JsError::new(&format!(
                "Build symbols are not supported for {language}"
            )));
        }
    }
    .map_err(|error| JsError::new(&error))?;
    // The view excludes only line contents, so add the line endings and empty lines it keeps.
    let lines = view.excluded().unwrap_or_default().iter();
    let hidden = bodies
        .into_iter()
        .chain(lines.map(|line| line.start..line_end(source, line.end)))
        .collect();
    Ok(Selection {
        view,
        hidden: format::merge(hidden),
    })
}

fn line_end(source: &str, content_end: usize) -> usize {
    let rest = &source[content_end..];
    let terminator = if rest.starts_with("\r\n") {
        2
    } else {
        rest.chars()
            .next()
            .filter(|c| matches!(c, '\n' | '\r' | '\u{85}' | '\u{2028}' | '\u{2029}'))
            .map_or(0, char::len_utf8)
    };
    content_end + terminator
}

fn format_code(build: &Build, source: &str, tree: Option<Tree>) -> Result<String, JsError> {
    let language = build.language;
    if tree.as_ref().is_some_and(lint::has_syntax_errors) {
        return Err(JsError::new("Cannot format code with syntax errors"));
    }
    let formatted = format::format(language, source, tree.as_ref(), build.hidden);
    let Some(mut cleaned) = tree else {
        return Ok(formatted);
    };
    let mut hidden = build.hidden.to_vec();
    if formatted != source {
        let Some((candidate, candidate_hidden)) = build.reparse(source, &formatted)? else {
            return Ok(source.to_owned());
        };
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
        hidden = candidate_hidden;
    }
    let Some(styled) = layout::format_layout(language, &formatted, cleaned.root_node(), &hidden)
    else {
        return Ok(formatted);
    };
    Ok(match build.reparse(source, &styled)? {
        Some((candidate, _)) if tree::same_structure(&cleaned, &candidate) => styled,
        _ => formatted,
    })
}

impl Build<'_> {
    /// Parses `text` in the same build, or returns `None` if the build hides other text than in
    /// `source`.
    fn reparse(&self, source: &str, text: &str) -> Result<Option<Reparsed>, JsError> {
        let Ok(Selection { view, hidden }) = select(self.language, text, self.symbols) else {
            return Ok(None);
        };
        // Formatting appends a final LF to an unterminated file, which can follow hidden text.
        let appended = !source.ends_with('\n') && text.ends_with('\n');
        let candidate = hidden.iter().map(|range| {
            let hidden = &text[range.clone()];
            match hidden.strip_suffix('\n') {
                Some(stripped) if appended && range.end == text.len() => stripped,
                _ => hidden,
            }
        });
        if !candidate.eq(self.hidden.iter().map(|range| &source[range.clone()])) {
            return Ok(None);
        }
        let (_, tree) = parse(self.language, view.code())?;
        Ok(Some((tree.unwrap(), hidden)))
    }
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

// Binds `JSON` directly instead of via js-sys to keep the dependency tree small.
#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = JSON, js_name = parse)]
    fn parse_json(json: &str) -> JsValue;

    #[wasm_bindgen(js_namespace = JSON, js_name = stringify)]
    fn stringify_json(value: &JsValue) -> Option<String>;
}

fn to_js(value: &impl Serialize) -> Result<JsValue, JsError> {
    Ok(parse_json(&serde_json::to_string(value)?))
}
