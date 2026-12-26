//! Parses at-rules.

use super::values::{Context, Left, Mode};
use super::{Dialect, Parser, trim_end};

/// The syntax of what comes between the name of an at-rule and its block.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Prelude {
    Values(Mode),
    /// The name of a mixin or a function, whose arguments can follow after whitespace.
    Call,
    Selectors,
    /// Names between whitespace.
    Utilities,
}

impl Parser<'_> {
    // code-gauge-allow functionNcss -- one branch per kind of at-rule
    // code-gauge-allow functionCognitiveComplexity -- one branch per kind of at-rule
    /// An at-rule, or a LESS variable or the call of one.
    pub fn at_statement(&mut self) {
        let start = self.at;
        let mut name_end = self.scan.name_end(start + 1);
        while self.scan.is_interpolation(name_end) {
            let end = self.scan.nested_end(name_end).unwrap_or_else(|end| {
                self.fail_missing(end, '}');
                end
            });
            name_end = self.scan.name_end(end);
        }
        let name = self.source[start + 1..name_end].to_ascii_lowercase();
        let plain_name = name.trim_start_matches(['-']);
        let plain_name = ["webkit-", "moz-", "ms-", "o-"]
            .iter()
            .find_map(|prefix| plain_name.strip_prefix(prefix))
            .unwrap_or(plain_name);
        let is_known = is_css_at_rule(plain_name)
            && (self.dialect != Dialect::Less || !is_scss_at_rule(plain_name));
        let has_blocks = self.dialect == Dialect::Less;
        let header = self.scan.header(name_end, has_blocks, false);
        if self.dialect == Dialect::Less {
            let (colon, _) = self.scan.gap_end(name_end);
            let is_variable = self.scan.byte(colon) == Some(b':')
                && (self.scan.byte(header.end) != Some(b'{')
                    || self.scan.gap_end(colon + 1).0 == header.end);
            if is_variable {
                self.declaration(start..name_end, header.end);
                return;
            }
            if !is_known
                && matches!(self.scan.byte(name_end), Some(b'(' | b'['))
                && self.scan.byte(header.end) != Some(b'{')
            {
                self.builder.open("call", start);
                self.builder.open("selector", start);
                self.leaf("name", start..name_end);
                self.item_rest(header.end, Context::new(Mode::Script), Left::Word);
                self.builder.close(self.at);
                self.end_statement(header.end);
                return;
            }
        }
        self.builder.open("at_rule", start);
        if name.is_empty() {
            self.fail(start..start + 1, "Expected the name of an at-rule");
        }
        let kind = if is_known { "at_keyword" } else { "name" };
        self.leaf(kind, start..name_end);
        self.prelude(plain_name, header.end);
        if self.scan.byte(header.end) != Some(b'{')
            && is_known
            && needs_block(plain_name)
            && (plain_name != "mixin" || self.dialect == Dialect::Scss)
        {
            let end = trim_end(&self.source[..header.end]).len();
            self.fail_missing(end, '{');
        }
        self.end_statement(header.end);
    }

    // code-gauge-allow functionNcss -- one arm per group of at-rules
    fn prelude(&mut self, name: &str, end: usize) {
        let (start, _) = self.scan.gap_end(self.at);
        if start >= end {
            return;
        }
        self.builder.open("prelude", self.at);
        self.gap();
        let syntax = match name {
            "extend" | "nest" => Prelude::Selectors,
            "apply" => Prelude::Utilities,
            "at-root" if self.scan.byte(start) != Some(b'(') => Prelude::Selectors,
            "media" | "supports" | "container" | "custom-media" | "layer" | "import"
            | "at-root" => Prelude::Values(Mode::Query),
            // A function of CSS, whose types such as `<number>` are no comparisons.
            "function" if self.scan.starts_with(start, "--") => Prelude::Values(Mode::Raw),
            "include" | "mixin" | "function" => Prelude::Call,
            "if" | "else" | "elseif" | "while" | "for" | "each" | "return" | "use" | "forward"
            | "debug" | "warn" | "error" | "content" => Prelude::Values(Mode::Script),
            _ => Prelude::Values(Mode::Raw),
        };
        match syntax {
            Prelude::Values(mode) => self.items(end, mode),
            Prelude::Call => {
                self.builder.open("item", start);
                self.call_head(end);
                let context = Context {
                    has_arguments: self.dialect == Dialect::Scss,
                    ..Context::new(Mode::Script)
                };
                self.item_rest(end, context, Left::Word);
                self.builder.close(self.at);
                self.gap();
                // A LESS or PostCSS mixin can take a list without parentheses.
                if self.scan.byte(self.at) == Some(b',') {
                    self.token(1);
                    self.items(end, Mode::Script);
                }
            }
            Prelude::Selectors => self.selectors(end, None),
            Prelude::Utilities => self.utilities(end),
        }
        self.skip_to(end);
        self.builder.close(self.at);
    }
}

/// Whether CSS defines the at-rule or SCSS does, so that it is no LESS variable and its name has no
/// letter case.
fn is_css_at_rule(name: &str) -> bool {
    needs_block(name)
        || matches!(
            name,
            "charset"
                | "counter-style"
                | "custom-media"
                | "custom-selector"
                | "document"
                | "font-feature-values"
                | "font-palette-values"
                | "import"
                | "include"
                | "layer"
                | "namespace"
                | "plugin"
                | "position-try"
                | "property"
                | "scope"
                | "starting-style"
                | "view-transition"
                | "viewport"
        )
}

fn needs_block(name: &str) -> bool {
    matches!(
        name,
        "container"
            | "each"
            | "else"
            | "font-face"
            | "for"
            | "function"
            | "if"
            | "keyframes"
            | "media"
            | "mixin"
            | "page"
            | "supports"
            | "while"
    )
}

/// Whether only SCSS defines the at-rule, or CSS never follows its name with a parenthesis, so that
/// it is a variable in LESS code such as `@else();`.
fn is_scss_at_rule(name: &str) -> bool {
    matches!(
        name,
        "each" | "else" | "for" | "function" | "if" | "include" | "mixin" | "while"
    )
}
