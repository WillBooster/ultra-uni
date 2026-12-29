mod imports;
mod package;

use crate::{FormatOptions, js};

pub(super) fn order(language: &str, source: &str, options: FormatOptions) -> Option<String> {
    if options.sort_imports && js::supports(language) {
        let (_, tree) = crate::parse::parse(language, source).ok()?;
        imports::order(source, &tree?)
    } else if options.sort_package_json && language == "json" {
        package::order(source)
    } else {
        None
    }
}
