mod imports;
mod package;

use crate::{FormatOptions, js};

pub(super) enum Sorted {
    Imports(String),
    Manifest(String),
}

pub(super) fn order(language: &str, source: &str, options: FormatOptions) -> Option<Sorted> {
    if options.sort_imports && js::supports(language) {
        let (_, tree) = crate::parse::parse(language, source).ok()?;
        imports::order(source, &tree?).map(Sorted::Imports)
    } else if options.sort_package_json && matches!(language, "json" | "jsonc") {
        package::order(source).map(Sorted::Manifest)
    } else {
        None
    }
}
