pub(crate) mod html;
mod python;
pub(crate) mod vue;

use std::cell::RefCell;

use tree_sitter::{Language, Parser, Tree};

use crate::language::{self, LanguageSpec};
use crate::syntax::SyntaxTree;

thread_local! {
    static PARSER: RefCell<Parser> = RefCell::new(Parser::new());
}

pub fn spec(language: &str) -> Result<LanguageSpec, String> {
    language::resolve(language).ok_or_else(|| format!("Unsupported language: {language}"))
}

/// The tree is `None` for a language without a grammar.
pub fn parse(language: &str, source: &str) -> Result<(LanguageSpec, Option<Tree>), String> {
    let spec = spec(language)?;
    let Some(grammar) = &spec.grammar else {
        return Ok((spec, None));
    };
    let mut tree = read(grammar, source)?;
    if language == "vue"
        && let Some(view) = vue::template_view(source, &tree)
    {
        tree = read(grammar, &view)?;
    }
    Ok((spec, Some(tree)))
}

fn read(grammar: &Language, source: &str) -> Result<Tree, String> {
    PARSER.with_borrow_mut(|parser| -> Result<Tree, String> {
        if parser.language().as_deref() != Some(grammar) {
            parser
                .set_language(grammar)
                .map_err(|error| error.to_string())?;
        }
        parser
            .parse(source)
            .ok_or_else(|| "Parsing was cancelled".to_owned())
    })
}

/// The syntax tree for a language that uses a parser other than Tree-sitter.
pub fn custom_syntax<'s>(language: &str, source: &'s str) -> Option<SyntaxTree<'s>> {
    let parser = language::resolve(language)?.parser?;
    Some(parser(source))
}

/// Runs `run` on the tree of `source`, whichever parser the language has.
pub fn with_syntax<R>(
    language: &str,
    source: &str,
    run: impl FnOnce(Option<&SyntaxTree>) -> R,
) -> Result<R, String> {
    if let Some(tree) = custom_syntax(language, source) {
        return Ok(run(Some(&tree)));
    }
    let (_, tree) = parse(language, source)?;
    Ok(match tree {
        Some(tree) => with_tree(language, source, &tree, |tree| run(Some(tree))),
        None => run(None),
    })
}

pub fn with_tree<R>(
    language: &str,
    source: &str,
    tree: &Tree,
    run: impl FnOnce(&SyntaxTree) -> R,
) -> R {
    let recovered = if language == "python" && tree.root_node().has_error() {
        python::legacy(source, tree)
    } else {
        None
    };
    let tree = recovered.as_ref().unwrap_or(tree);
    run(&SyntaxTree::from_tree_sitter(source, tree))
}
