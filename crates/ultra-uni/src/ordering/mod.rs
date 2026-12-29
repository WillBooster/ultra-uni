mod imports;
mod package;

use tree_sitter::Tree;

use crate::{FormatOptions, js};

pub(super) fn order(
    language: &str,
    source: &str,
    tree: Option<&Tree>,
    options: FormatOptions,
) -> Option<String> {
    if options.sort_imports && js::supports(language) {
        imports::order(source, tree?)
    } else if options.sort_package_json && language == "json" {
        package::order(source)
    } else {
        None
    }
}
