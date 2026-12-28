//! The tokens that one pass over a file sees, with the structure of their brackets.

use std::ops::Range;

use super::{
    lexer::{Kind, Token},
    names::{self, Names},
};

const UNMATCHED: u32 = u32::MAX;

/// The text of a brace that is a part of the text that a macro takes, as in `SHADER(void main() {);`.
/// It is no bracket for the layout.
const LONE_BRACE: &str = "`";

/// How deep brackets can nest. The parser and the printer recurse for each level.
const MAX_NESTING: usize = 150;

/// How many code tokens a file may have for their texts to be stored. A Worker needs the memory for
/// the rest of the layout in files with more.
const MAX_TEXTS: usize = 256 * 1024;

/// What the angle brackets hold beside names, in [`View::template_end`].
#[derive(Clone, Copy, Default)]
struct Operators {
    compares: bool,
    /// `&&` or `||`.
    joins: bool,
    /// `.` or `->`.
    selects: bool,
    separates: bool,
}

pub struct View<'a> {
    pub source: &'a str,
    pub tokens: &'a [Token],
    pub names: &'a Names<'a>,
    pub cpp: bool,
    /// The visible tokens.
    pub seen: Vec<u32>,
    /// The code tokens, as positions in `seen`.
    code: Vec<u32>,
    /// The texts of the code tokens as [`View::text`] gives them, or nothing in a file with more
    /// than [`MAX_TEXTS`].
    texts: Vec<&'a str>,
    mates: Vec<u32>,
    /// Whether a semicolon is directly in the braces that this code token opens.
    has_statements: Vec<bool>,
    /// How many brackets are open at each code token.
    depths: Vec<u8>,
    /// The code tokens that open brackets which nest too deep.
    pub deep: Vec<usize>,
    /// The code tokens that are [`LONE_BRACE`]s.
    pub lone_braces: Vec<usize>,
}

impl<'a> View<'a> {
    /// `None` if the brackets do not match.
    pub fn new(
        source: &'a str,
        tokens: &'a [Token],
        names: &'a Names<'a>,
        cpp: bool,
        seen: Vec<u32>,
    ) -> Option<Self> {
        let is_code = |&position: &u32| tokens[seen[position as usize] as usize].is_code();
        let code: Vec<u32> = (0..seen.len() as u32).filter(is_code).collect();
        let mut view = Self {
            source,
            tokens,
            names,
            cpp,
            mates: vec![UNMATCHED; code.len()],
            has_statements: vec![false; code.len()],
            depths: Vec::with_capacity(code.len()),
            seen,
            code,
            texts: Vec::new(),
            deep: Vec::new(),
            lone_braces: Vec::new(),
        };
        if view.len() <= MAX_TEXTS {
            view.texts = (0..view.len()).map(|index| view.read_text(index)).collect();
        }
        let mut open: Vec<usize> = Vec::new();
        for index in 0..view.len() {
            view.depths.push(open.len().min(255) as u8);
            if view.is_lone_brace(index, open.last()) {
                view.lone_braces.push(index);
                if let Some(text) = view.texts.get_mut(index) {
                    *text = LONE_BRACE;
                }
                continue;
            }
            match view.text(index) {
                "(" | "[" | "{" => {
                    view.has_statements[index] = view.text(index) == "{"
                        && (names::starts_statement(view.text(index + 1))
                            || view.text(index + 1) == "try");
                    open.push(index);
                    if open.len() == MAX_NESTING {
                        view.deep.push(index);
                    }
                }
                ")" | "]" | "}" => view.close(&mut open, index)?,
                ";" if let Some(&start) = open.last() => view.has_statements[start] = true,
                _ => {}
            }
        }
        open.is_empty().then_some(view)
    }

    fn close(&mut self, open: &mut Vec<usize>, index: usize) -> Option<()> {
        let start = open.pop()?;
        if !matches!(
            (self.text(start), self.text(index)),
            ("(", ")") | ("[", "]") | ("{", "}")
        ) {
            return None;
        }
        self.mates[start] = index as u32;
        self.mates[index] = start as u32;
        if let Some(&outer) = open.last()
            && self.has_statements[start]
            && self.starts_with_block(outer, start)
        {
            self.has_statements[outer] = true;
        }
        Some(())
    }

    /// Whether the brace is the end or the start of an argument of a macro, where `open` is the
    /// innermost open bracket.
    fn is_lone_brace(&self, index: usize, open: Option<&usize>) -> bool {
        let is_in_macro = || {
            open.is_some_and(|&open| {
                let name = self.text(open.wrapping_sub(1));
                self.text(open) == "("
                    && (names::is_macro_name(name)
                        || name.len() == 1 && name.starts_with(char::is_uppercase))
            })
        };
        match self.text(index) {
            "{" => self.text(index + 1) == ")" && is_in_macro(),
            "}" => matches!(self.text(index - usize::from(index > 0)), "," | "(") && is_in_macro(),
            _ => false,
        }
    }

    /// Whether the braces at `outer` start with those at `inner`, which hold statements, or with a
    /// macro that takes them.
    fn starts_with_block(&self, outer: usize, inner: usize) -> bool {
        let is_macro = || {
            self.text(inner - 1) == ")"
                && self.mate(inner - 1) == outer + 2
                && self.is_name(outer + 1)
        };
        self.text(outer) == "{" && (inner == outer + 1 || is_macro())
    }

    /// The number of code tokens.
    pub fn len(&self) -> usize {
        self.code.len()
    }

    pub fn token(&self, index: usize) -> Token {
        self.tokens[self.seen[self.code[index] as usize] as usize]
    }

    /// The text of a code token, or nothing past the end. Brackets in the spelling for keyboards
    /// without them have the usual one, and a lone brace has [`LONE_BRACE`].
    pub fn text(&self, index: usize) -> &'a str {
        match self.texts.get(index) {
            Some(text) => text,
            None if index < self.len() && self.texts.is_empty() => self.read_text(index),
            None => "",
        }
    }

    fn read_text(&self, index: usize) -> &'a str {
        if self.lone_braces.binary_search(&index).is_ok() {
            return LONE_BRACE;
        }
        usual_spelling(self.written(index))
    }

    pub fn written(&self, index: usize) -> &'a str {
        self.token(index).text(self.source)
    }

    pub fn kind(&self, index: usize) -> Kind {
        if index < self.len() {
            self.token(index).kind
        } else {
            Kind::Raw
        }
    }

    pub fn is_word(&self, index: usize) -> bool {
        self.kind(index) == Kind::Word
    }

    /// Whether the token is a word other than a keyword.
    pub fn is_name(&self, index: usize) -> bool {
        let text = self.text(index);
        self.is_word(index)
            && (!names::is_reserved(text) || !self.cpp && names::is_only_reserved_in_cpp(text))
    }

    /// The position of a code token in `seen`, or the end past the last one.
    pub fn position(&self, index: usize) -> usize {
        self.code
            .get(index)
            .map_or(self.seen.len(), |&position| position as usize)
    }

    /// The comments and directives before a code token, as positions in `seen`.
    pub fn trivia(&self, index: usize) -> std::ops::Range<usize> {
        let start = match index.checked_sub(1) {
            Some(before) => self.position(before) + 1,
            None => 0,
        };
        start..self.position(index)
    }

    pub fn seen_token(&self, position: usize) -> Token {
        self.tokens[self.seen[position] as usize]
    }

    /// Whether the token is nested too deep to be laid out.
    pub fn is_deep(&self, index: usize) -> bool {
        !self.deep.is_empty() && index < self.len() && self.depth(index) > MAX_NESTING
    }

    /// The bracket that matches the one at `index`.
    pub fn mate(&self, index: usize) -> usize {
        self.mates.get(index).map_or(index, |&mate| mate as usize)
    }

    pub fn depth(&self, index: usize) -> usize {
        self.depths[index].into()
    }

    pub fn has_statements(&self, open: usize) -> bool {
        self.has_statements[open]
    }

    /// The end of the code in another language that starts at `index`, if any.
    pub fn foreign_end(&self, index: usize) -> Option<usize> {
        self.asm_end(index).or_else(|| self.objective_c_end(index))
    }

    /// The end of the class of Objective-C that starts at `index`, if any.
    fn objective_c_end(&self, index: usize) -> Option<usize> {
        let keyword = self.text(index + 1);
        if self.text(index) != "@"
            || !matches!(keyword, "interface" | "implementation" | "protocol")
        {
            return None;
        }
        let end = (index..self.len()).find_map(|at| match self.text(at) {
            "@" if self.text(at + 1) == "end" => Some(at + 2),
            // `@protocol Name;`
            ";" if keyword == "protocol" && at < index + 4 => Some(at + 1),
            _ => None,
        });
        Some(end.unwrap_or(self.len()))
    }

    /// The end of the assembly code of Microsoft's compiler that starts at `index`, if any. Its
    /// line breaks separate the instructions.
    fn asm_end(&self, index: usize) -> Option<usize> {
        let keyword = self.text(index);
        let next = self.text(index + 1);
        if !names::is_asm(keyword) || matches!(next, "(" | "volatile" | "goto" | "inline" | "") {
            return None;
        }
        if next == "{" {
            return Some(self.mate(index + 1) + 1);
        }
        if keyword == "asm" || keyword == "__asm__" || next == "__volatile__" {
            return None;
        }
        (index + 1..=self.len()).find(|&at| {
            at == self.len() || self.token(at).newlines > 0 || matches!(self.text(at), "}" | ";")
        })
    }

    /// Whether a line break, a comment, or a directive is before the token.
    pub fn starts_line(&self, index: usize) -> bool {
        index >= self.len() || self.token(index).newlines > 0 || !self.trivia(index).is_empty()
    }

    /// Whether no whitespace is between the token and the next one.
    pub fn touches_next(&self, index: usize) -> bool {
        index + 1 < self.len() && self.token(index).end == self.token(index + 1).start
    }

    /// The end of the bracket or template argument list at `index`, or `index` itself.
    pub fn skip(&self, index: usize) -> usize {
        self.skip_before(index, usize::MAX)
    }

    /// Whether a bracket in the range opens the level that is too deep to be laid out.
    pub fn has_deep(&self, range: Range<usize>) -> bool {
        let first = self.deep.partition_point(|&at| at < range.start);
        self.deep.get(first).is_some_and(|&at| at < range.end)
    }

    /// Whether an attribute or a word such as `constexpr` is at `index`, after the captures of a
    /// lambda.
    pub fn starts_lambda_specifier(&self, index: usize) -> bool {
        self.is_word(index) || self.text(index) == "[" && self.text(index + 1) == "["
    }

    /// The end of the bracket at `index`, or `index` itself.
    pub fn mate_or(&self, index: usize) -> usize {
        match self.text(index) {
            "(" | "[" | "{" => self.mate(index),
            _ => index,
        }
    }

    /// Like [`View::skip`] for code that ends at `limit`.
    pub fn skip_before(&self, index: usize, limit: usize) -> usize {
        match self.text(index) {
            "(" | "[" | "{" => self.mate(index),
            "<" => self.template_end(index, limit).unwrap_or(index),
            _ => index,
        }
    }

    /// The `>` that closes the template argument list that `open` starts, if it is one. The code
    /// around it ends at `limit`, where the `>` of an outer list can be.
    // code-gauge-allow functionCognitiveComplexity -- one scan, whose arms update the same depth
    // code-gauge-allow functionNcss -- one scan, whose arms update the same depth
    pub fn template_end(&self, open: usize, limit: usize) -> Option<usize> {
        const LONGEST: usize = 2000;
        if !self.cpp || open == 0 {
            return None;
        }
        let name = self.text(open - 1);
        let is_certain = self.names_template(open - 1);
        let is_call_operator = name == ")" && open > 2 && self.text(open - 3) == "operator";
        if !self.is_word(open - 1) && !matches!(name, "]" | "operator") && !is_call_operator {
            return None;
        }
        let mut depth = 0;
        let mut index = open;
        let mut content = Operators::default();
        while index < self.len() && index - open < LONGEST {
            match self.text(index) {
                "<" if index > open && self.ends_number(index - 1) => {}
                "<" => depth += 1,
                ">" if self.text(index + 1) == "=" && self.touches_next(index) => {}
                ">" => {
                    depth -= 1;
                    if depth == 0 {
                        return self
                            .closes_template(open, index, limit, is_certain, content)
                            .then_some(index);
                    }
                }
                "(" | "[" | "{" => index = self.mate(index),
                ")" | "]" | "}" | ";" => return None,
                "," if depth == 1 => content.separates = true,
                "||" | "&&" if !self.is_reference(index) => content.joins = true,
                "->" | "." => content.selects = true,
                // The conditional expression around `a < b : a > c`.
                ":" if !content.compares => return None,
                "=" | "==" | "<=" | "!=" | "+=" | "-=" | "?" | "<<" => {
                    content.compares = true;
                }
                _ => {}
            }
            index += 1;
        }
        None
    }

    /// Whether the `>` at `index` closes a list, judged by what follows and by the
    /// operators in the list, which make a comparison more likely.
    fn closes_template(
        &self,
        open: usize,
        index: usize,
        limit: usize,
        is_certain: bool,
        content: Operators,
    ) -> bool {
        if index + 1 >= limit.min(self.len()) || self.lacks_operand(index + 1) {
            return true;
        }
        let is_shift =
            self.text(index + 1) == ">" && self.touches_next(index) && index + 1 != limit;
        // `c<T>>` cannot end an operand, and `a < b.c > (d)` would compare a truth value.
        // `f(x < low, y > high)`
        let compares_twice =
            content.separates && self.starts_operand(index + 1) && self.is_in_expression(open);
        let is_nested = self.text(index - 1) == ">";
        let compares = content.compares || content.selects && content.separates;
        let is_list = !compares_twice && !content.joins && (is_nested || !compares);
        (is_certain || is_list && !is_shift) && self.can_follow_template(index + 1, is_certain)
    }

    /// Whether a value, which no template argument list can precede in an expression, is at `index`.
    fn starts_operand(&self, index: usize) -> bool {
        match self.text(index) {
            "(" => !self.touches_next(index - 1),
            "-" | "+" | "!" | "~" => self.touches_next(index),
            _ => self.is_name(index),
        }
    }

    /// Whether the token is in the arguments of a call or in a braced list, and not in the
    /// parameters of a function.
    fn is_in_expression(&self, index: usize) -> bool {
        let Some(open) = self.outer_bracket(index) else {
            return false;
        };
        match self.text(open) {
            "[" => true,
            "(" => {
                let mut name = open.wrapping_sub(1);
                if !self.is_name(name) {
                    return false;
                }
                while name > 1 && matches!(self.text(name - 1), "::" | "." | "->") {
                    name -= 2;
                }
                let before = name.checked_sub(1).map_or("", |at| self.text(at));
                let is_constructor = matches!(before, ";" | "{" | "}" | ":" | "")
                    && (matches!(self.text(self.mate(open) + 1), "{" | ":" | "")
                        || !self
                            .outer_bracket(name)
                            .is_some_and(|open| self.has_code(open)));
                !is_constructor
                    && (!self.is_word(name.wrapping_sub(1)) || before == "return")
                    && !matches!(before, "*" | "&" | "&&" | ">" | "~")
            }
            _ => !self.has_statements[open] && self.is_list(open),
        }
    }

    /// Whether the braces at `open` are the body of a function or of a statement.
    fn has_code(&self, open: usize) -> bool {
        self.text(open) == "{"
            && !self.is_list(open)
            && self.introduction(open).all(|text| !is_scope(text))
    }

    /// Whether the braces at `open` hold values.
    fn is_list(&self, open: usize) -> bool {
        let before = open.checked_sub(1).map_or("", |at| self.text(at));
        !matches!(
            before,
            ")" | ";" | "{" | "}" | "" | "else" | "do" | "try" | "const"
        ) && self.introduction(open).all(|text| !is_scope(text))
    }

    /// The tokens before `open` in its statement, the last one first.
    fn introduction(&self, open: usize) -> impl Iterator<Item = &'a str> {
        const LONGEST: usize = 100;
        (0..open)
            .rev()
            .take(LONGEST)
            .map(|at| self.text(at))
            .take_while(|text| !matches!(*text, ";" | "{" | "}"))
    }

    /// The bracket around the token at `index`, unless it is far away.
    fn outer_bracket(&self, index: usize) -> Option<usize> {
        const LONGEST: usize = 500;
        let mut at = index;
        for _ in 0..LONGEST {
            at = at.checked_sub(1)?;
            match self.text(at) {
                "(" | "[" | "{" => return Some(at),
                ")" | "]" | "}" => at = self.mate(at),
                _ => {}
            }
        }
        None
    }

    /// Whether the name at `index` can only be that of a template.
    fn names_template(&self, index: usize) -> bool {
        let name = self.text(index);
        name == "template"
            || name.ends_with("_cast")
            || self.names.is_template(name)
            || self.names_type(index)
            || index > 0 && self.text(index - 1) == "template"
            || index > 1 && self.text(index - 1) == "::" && self.text(index - 2) == "std"
    }

    /// Whether the token cannot follow the `>` of a comparison, which needs an operand.
    fn lacks_operand(&self, index: usize) -> bool {
        match self.text(index) {
            "," | ")" | "]" | "{" | "}" | ";" | "..." => true,
            "::" => self.touches_next(index - 1),
            "(" => self.text(index + 1) == ")",
            // An unnamed parameter such as `Enable<A == B> * = nullptr`.
            "*" | "&" | "&&" => matches!(self.text(index + 1), "=" | "," | ">" | ")" | "..."),
            _ => false,
        }
    }

    /// Whether the token ends a value such as `sizeof(a)`, so that a `<` after it compares.
    fn ends_number(&self, index: usize) -> bool {
        self.kind(index) == Kind::Number
            || self.text(index) == ")" && {
                let open = self.mate(index);
                open == 0 || self.text(open - 1) != "operator"
            }
    }

    /// Whether the name that ends at `index` can only be that of a type.
    fn names_type(&self, index: usize) -> bool {
        let mut start = index;
        while start > 1 && self.text(start - 1) == "::" {
            start -= 2;
        }
        let before = |offset: usize| start.checked_sub(offset).map_or("", |at| self.text(at));
        match before(1) {
            "typename" | "struct" | "class" | "public" | "private" | "protected" => true,
            "=" => before(3) == "using",
            ":" => matches!(before(3), "struct" | "class"),
            _ => false,
        }
    }

    /// Whether `&&` ends a type instead of joining two conditions.
    fn is_reference(&self, index: usize) -> bool {
        matches!(self.text(index + 1), ">" | "," | ")" | "...")
    }

    fn can_follow_template(&self, index: usize, is_certain: bool) -> bool {
        is_certain
            || !matches!(self.kind(index), Kind::Number | Kind::Text)
                && !(matches!(self.text(index), "=" | "-" | "!" | "~" | "+")
                    && self.touches_next(index - 1))
    }
}

/// The text of a token, where brackets in the spelling for keyboards without them have the usual
/// one.
fn usual_spelling(text: &str) -> &str {
    match text {
        "<:" => "[",
        ":>" => "]",
        "<%" => "{",
        "%>" => "}",
        text => text,
    }
}

fn is_scope(word: &str) -> bool {
    matches!(
        word,
        "class" | "struct" | "union" | "enum" | "namespace" | "extern"
    )
}

impl View<'_> {
    /// The end of the comments that end the line of the code token before `index`.
    pub fn trailing_end(&self, index: usize) -> usize {
        let trivia = self.trivia(index);
        if index == 0 {
            return trivia.start;
        }
        let mut end = trivia.start;
        while end < trivia.end {
            let token = self.seen_token(end);
            // A comment on a line of its own before a semicolon shares the line of the code, as it
            // does in the output.
            let is_only = trivia.len() == 1
                && token.kind == Kind::BlockComment
                && self.precedes_closer(index);
            if !token.is_comment() || token.newlines > 0 && !is_only {
                break;
            }
            end += 1;
        }
        if end == trivia.end && self.precedes_closer(index) {
            return end;
        }
        let ends_block = end == trivia.end
            && self.text(index) == "}"
            && matches!(self.text(index - 1), ";" | "}");
        let ends_line = end > trivia.start
            && (ends_block
                || self.seen_token(end - 1).kind == Kind::LineComment
                || end == self.seen.len()
                || self.seen_token(end).newlines > 0);
        if ends_line { end } else { trivia.start }
    }

    /// Whether the comments before the token belong to the code before them, because the token
    /// closes or separates something and is on their line.
    pub fn precedes_closer(&self, index: usize) -> bool {
        index > 0
            && index < self.len()
            && (self.token(index).newlines == 0 || self.follows_inline_comments(index))
            && matches!(self.text(index), ")" | "]" | "}" | "," | ";" | ">")
            && !matches!(
                self.text(index - 1),
                "(" | "[" | "{" | "<" | "," | ";" | "}"
            )
            && !self.is_empty_body(index)
    }

    /// Whether the bracket that closes a list is on a new line after comments that are not, such as
    /// the name of an unused parameter. The list can be joined into one line then.
    fn follows_inline_comments(&self, index: usize) -> bool {
        matches!(self.text(index), ")" | "]" | "}" | ">")
            && self.trivia(index).all(|position| {
                let token = self.seen_token(position);
                token.kind == Kind::BlockComment && token.newlines == 0
            })
    }

    /// Whether the token is the semicolon in `while (is_busy());`, which is printed on its own line.
    fn is_empty_body(&self, index: usize) -> bool {
        self.text(index) == ";"
            && (self.text(index - 1) == "else"
                || self.text(index - 1) == ")"
                    && self.mate(index - 1).checked_sub(1).is_some_and(|before| {
                        matches!(
                            self.text(before),
                            "if" | "for" | "while" | "switch" | "constexpr"
                        )
                    }))
    }
}
