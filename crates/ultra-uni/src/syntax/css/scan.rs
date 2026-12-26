//! Finds where tokens and statements end, without building nodes.

use std::cell::Cell;

use super::Dialect;

/// Where a statement ends, and what decides which kind of statement it is.
pub struct Header {
    /// The position of the `;`, `{`, or `}` that ends it, or the end of the file.
    pub end: usize,
    /// The first colon outside brackets.
    pub colon: Option<usize>,
    /// The first line break after the colon that is not in a token.
    pub line_break: Option<usize>,
    /// Whether it has a bracket or a quote that nothing closes.
    pub is_unclosed: bool,
    /// The first quote that nothing closes, and where the text that it covers ends.
    pub open_quote: Option<(char, usize)>,
}

/// The functions whose argument can be a URL without quotes. The last two are for `@document`.
pub const URL_FUNCTIONS: [&str; 3] = ["url", "url-prefix", "domain"];

pub struct Scanner<'s> {
    pub source: &'s str,
    pub dialect: Dialect,
    /// The start of an unquoted URL that nothing closes, and where the search for its end stopped.
    /// No URL between them is searched for its end, which would take quadratic time.
    unclosed_url: Cell<(usize, usize)>,
    /// Where the first `expression()` starts that nothing closes. The same holds for later ones.
    unclosed_script: Cell<usize>,
}

impl<'s> Scanner<'s> {
    pub fn new(source: &'s str, dialect: Dialect) -> Self {
        Self {
            source,
            dialect,
            unclosed_url: Cell::new((0, 0)),
            unclosed_script: Cell::new(usize::MAX),
        }
    }

    pub fn byte(&self, at: usize) -> Option<u8> {
        self.source.as_bytes().get(at).copied()
    }

    pub fn starts_with(&self, at: usize, text: &str) -> bool {
        self.source.as_bytes()[at.min(self.source.len())..].starts_with(text.as_bytes())
    }

    /// The end of the character at `at`.
    pub fn next(&self, at: usize) -> usize {
        let is_boundary = |&at: &usize| self.source.is_char_boundary(at);
        (at + 1..self.source.len())
            .find(is_boundary)
            .unwrap_or(self.source.len())
    }

    /// Whether the line at `at` is a marker of a merge conflict, which would lose its line if it
    /// were read as operators.
    pub fn is_conflict_marker(&self, at: usize) -> bool {
        let bytes = self.source.as_bytes();
        let Some(marker) = bytes.get(at..at + 7) else {
            return false;
        };
        matches!(marker[0], b'<' | b'=' | b'>' | b'|')
            && marker.iter().all(|byte| *byte == marker[0])
            && (at == 0 || bytes[at - 1] == b'\n')
            && bytes.get(at + 7).is_none_or(|&byte| is_space(byte))
    }

    pub fn space_end(&self, at: usize) -> usize {
        let is_code = |byte: &u8| !is_space(*byte);
        let rest = &self.source.as_bytes()[at..];
        at + rest.iter().position(is_code).unwrap_or(rest.len())
    }

    /// The end of the comment at `at`, as an error if nothing closes it.
    pub fn comment_end(&self, at: usize) -> Option<Result<usize, usize>> {
        let rest = &self.source[at..];
        if self.is_line_comment(at) {
            let length = rest.find(['\n', '\r', '\x0c']).unwrap_or(rest.len());
            return Some(Ok(at + length));
        }
        let inner = rest.strip_prefix("/*")?;
        Some(match inner.find("*/") {
            Some(end) => Ok(at + end + 4),
            None => Err(self.source.len()),
        })
    }

    /// Browsers know no `//` comments, but people write them in CSS too. In the middle of a word,
    /// as in a URL, the slashes are no comment there.
    pub fn is_line_comment(&self, at: usize) -> bool {
        self.starts_with(at, "//")
            && (self.dialect != Dialect::Css
                || at == 0
                || self
                    .byte(at - 1)
                    .is_some_and(|byte| is_space(byte) || b";{}/".contains(&byte)))
    }

    /// The position after the whitespace and the comments at `at`, and whether there is
    /// whitespace.
    pub fn gap_end(&self, mut at: usize) -> (usize, bool) {
        let mut has_space = false;
        loop {
            let end = self.space_end(at);
            has_space |= end > at;
            at = end;
            match (self.byte(at) == Some(b'/')).then(|| self.comment_end(at)) {
                Some(Some(Ok(end) | Err(end))) => at = end,
                _ => return (at, has_space),
            }
        }
    }

    pub fn is_interpolation(&self, at: usize) -> bool {
        match self.dialect {
            Dialect::Css => false,
            Dialect::Scss => self.starts_with(at, "#{"),
            Dialect::Less => self.starts_with(at, "@{") || self.starts_with(at, "${"),
        }
    }

    // code-gauge-allow functionNcss -- one arm per kind of token
    /// The end of the string or the interpolation at `start`, each of which can hold the other. If
    /// nothing closes it, the error is where the text that it covers ends.
    pub fn nested_end(&self, start: usize) -> Result<usize, usize> {
        let mut open: Vec<u8> = Vec::new();
        let mut at = start;
        while let Some(byte) = self.byte(at) {
            let quote = open.last().copied().filter(|close| *close != b'}');
            if byte == b'\\' {
                at = self.next((at + 1).min(self.source.len()));
                continue;
            }
            if self.is_interpolation(at) {
                open.push(b'}');
                at += 2;
                continue;
            }
            if quote.is_none()
                && byte == b'/'
                && let Some(comment) = self.comment_end(at)
            {
                at = comment?;
                continue;
            }
            match (quote, byte) {
                (Some(quote), _) if byte == quote => {
                    open.pop();
                }
                (Some(_), b'\n' | b'\r') if self.dialect != Dialect::Less => return Err(at),
                (Some(_), _) => {}
                (None, b'"' | b'\'') => open.push(byte),
                (None, b'{') => open.push(b'}'),
                (None, b'}') => {
                    open.pop();
                }
                (None, _) => {}
            }
            at += 1;
            if open.is_empty() {
                return Ok(at);
            }
        }
        Err(self.source.len())
    }

    /// Whether a hexadecimal escape ends at `at` that would take a space there as its end.
    pub fn follows_open_escape(&self, at: usize) -> bool {
        let before = &self.source.as_bytes()[..at];
        let digits = before
            .iter()
            .rev()
            .take(6)
            .take_while(|byte| byte.is_ascii_hexdigit())
            .count();
        digits > 0 && before[..at - digits].ends_with(b"\\")
    }

    /// The end of the escape at `at`. The whitespace that ends a hexadecimal escape belongs to it
    /// where the identifier goes on or where a space follows that has a meaning.
    pub fn escape_end(&self, at: usize) -> usize {
        let hex = at + 1;
        let bytes = self.source.as_bytes();
        let digits = bytes[hex.min(bytes.len())..]
            .iter()
            .take(6)
            .take_while(|byte| byte.is_ascii_hexdigit())
            .count();
        if digits == 0 {
            return if hex < bytes.len() {
                self.next(hex)
            } else {
                hex
            };
        }
        let end = hex + digits;
        let Some(space) = self.byte(end).filter(|&byte| is_space(byte)) else {
            return end;
        };
        let after = end
            + if space == b'\r' && self.byte(end + 1) == Some(b'\n') {
                2
            } else {
                1
            };
        let (code, _) = self.gap_end(after);
        match self.byte(code) {
            None | Some(b'{' | b'}' | b';' | b',' | b')' | b'!' | b'>' | b'+' | b'~') => end,
            Some(_) => after,
        }
    }

    /// The end of the name at `at`.
    pub fn name_end(&self, mut at: usize) -> usize {
        while let Some(byte) = self.byte(at) {
            at = match byte {
                b'\\' => self.escape_end(at),
                _ if is_name(byte) => at + 1,
                _ => break,
            };
        }
        at
    }

    // code-gauge-allow functionCognitiveComplexity -- one arm per kind of token
    // code-gauge-allow functionNcss -- one arm per kind of token
    /// The end of the unquoted URL whose parenthesis is at `open`, or `None` if the parentheses
    /// hold an expression, such as a string. The flag tells whether the URL is valid.
    pub fn url_end(&self, open: usize) -> Option<(usize, bool)> {
        let (unclosed, stop) = self.unclosed_url.get();
        if (unclosed..stop).contains(&open) {
            return None;
        }
        let start = self.space_end(open + 1);
        let is_data = self.source[start..]
            .get(..5)
            .is_some_and(|scheme| scheme.eq_ignore_ascii_case("data:"));
        let mut valid = true;
        let mut depth = 0;
        let mut at = start;
        while let Some(byte) = self.byte(at) {
            match byte {
                b'"' | b'\'' if at == start => return None,
                b'\\' => {
                    at = self.next((at + 1).min(self.source.len()));
                    continue;
                }
                _ if self.is_interpolation(at) => {
                    at = self.nested_end(at).unwrap_or_else(|end| end);
                    continue;
                }
                b')' if depth == 0 => return Some((at + 1, valid)),
                b')' => depth -= 1,
                b'"' | b'\'' | b'(' if is_data => {
                    valid = false;
                    depth += usize::from(byte == b'(');
                }
                b'{' | b'}' if is_data => break,
                b'"' | b'\'' | b'(' | b'{' | b'}' => return None,
                _ if is_space(byte) => {
                    at = self.space_end(at);
                    if self.byte(at) != Some(b')') {
                        if !is_data && self.dialect != Dialect::Less {
                            return None;
                        }
                        valid = false;
                    }
                    continue;
                }
                _ => {}
            }
            at += 1;
        }
        self.unclosed_url.set((open, at));
        None
    }

    /// Whether the parenthesis at `open` follows the name `name`.
    pub fn follows_name(&self, open: usize, name: &str) -> bool {
        let before = &self.source.as_bytes()[..open];
        let Some(start) = open.checked_sub(name.len()) else {
            return false;
        };
        before[start..].eq_ignore_ascii_case(name.as_bytes())
            && (start == 0 || !is_name(before[start - 1]))
    }

    // code-gauge-allow functionCognitiveComplexity -- one arm per kind of token
    // code-gauge-allow functionNcss -- one arm per kind of token
    /// Reads the statement at `at`. Braces inside brackets belong to it only if `has_blocks`,
    /// and otherwise show that a bracket is not closed. `keeps_braces` is for the value of a custom
    /// property, which can hold blocks itself.
    pub fn header(&self, mut at: usize, has_blocks: bool, keeps_braces: bool) -> Header {
        let mut open: Vec<u8> = Vec::new();
        let mut braces = 0;
        let mut colon = None;
        let mut line_break = None;
        let mut open_quote = None;
        while let Some(byte) = self.byte(at) {
            match byte {
                b'\\' => {
                    at = self.escape_end(at);
                    continue;
                }
                b'"' | b'\'' | b'`' if let Some(end) = self.quoted_end(at) => {
                    if let Err(end) = end {
                        open_quote.get_or_insert((byte as char, end));
                    }
                    at = end.unwrap_or_else(|end| end);
                    continue;
                }
                b'/' => {
                    if let Some(Ok(end) | Err(end)) = self.comment_end(at) {
                        at = end;
                        continue;
                    }
                }
                _ if self.is_interpolation(at) => {
                    at = self.nested_end(at).unwrap_or_else(|end| end);
                    continue;
                }
                b'(' => {
                    if let Some(end) = self.opaque_call_end(at) {
                        at = end;
                        continue;
                    }
                    open.push(b')');
                }
                b'[' => open.push(b']'),
                b')' | b']' if open.last() == Some(&byte) => {
                    open.pop();
                }
                b'{' if keeps_braces || has_blocks && !open.is_empty() => {
                    open.push(b'}');
                    braces += 1;
                }
                b'{' => break,
                b'}' if braces == 0 => break,
                b'}' => {
                    while open.pop().is_some_and(|close| close != b'}') {}
                    braces -= 1;
                }
                b';' if open.is_empty() => break,
                b':' if open.is_empty() && colon.is_none() => colon = Some(at),
                b'\n' if colon.is_some() && line_break.is_none() => line_break = Some(at),
                _ => {}
            }
            at += 1;
        }
        Header {
            end: at,
            colon,
            line_break,
            is_unclosed: open_quote.is_some() || !open.is_empty(),
            open_quote,
        }
    }

    /// The end of the string, or of the JavaScript in LESS, at `at`, as an error if nothing closes
    /// it.
    fn quoted_end(&self, at: usize) -> Option<Result<usize, usize>> {
        match self.byte(at)? {
            b'"' | b'\'' => Some(self.nested_end(at)),
            _ if self.dialect == Dialect::Less => {
                Some(self.script_end(at).ok_or(self.source.len()))
            }
            _ => None,
        }
    }

    /// The end of the JavaScript between backticks at `at`, which LESS evaluates.
    pub fn script_end(&self, at: usize) -> Option<usize> {
        let length = self.source[at + 1..].find('`')?;
        Some(at + length + 2)
    }

    /// The end of the call whose parenthesis is at `open`, if its argument has another syntax.
    fn opaque_call_end(&self, open: usize) -> Option<usize> {
        let is_url = URL_FUNCTIONS
            .iter()
            .any(|name| self.follows_name(open, name));
        if is_url && let Some((end, _)) = self.url_end(open) {
            return Some(end);
        }
        self.expression_end(open)
    }

    /// The end of `expression()` whose parenthesis is at `open`. Its argument is JavaScript, which
    /// old versions of Internet Explorer ran.
    pub fn expression_end(&self, open: usize) -> Option<usize> {
        if open >= self.unclosed_script.get() || !self.follows_name(open, "expression") {
            return None;
        }
        let end = self.brackets_end(open);
        if end == self.source.len() && !self.source.ends_with(')') {
            self.unclosed_script.set(open);
            return None;
        }
        Some(end)
    }

    /// The end of a variable of PostCSS inside a name, such as `$(color)`.
    pub fn variable_end(&self, at: usize) -> Option<usize> {
        if self.dialect != Dialect::Css || !self.starts_with(at, "$(") {
            return None;
        }
        let end = self.name_end(at + 2);
        (end > at + 2 && self.byte(end) == Some(b')')).then_some(end + 1)
    }

    /// The position after the bracket that closes the one at `open`, whatever they hold.
    pub fn brackets_end(&self, open: usize) -> usize {
        let opening = self.byte(open);
        let closing = Some(if opening == Some(b'{') { b'}' } else { b')' });
        let mut depth = 0;
        let mut at = open;
        while let Some(byte) = self.byte(at) {
            match byte {
                b'"' | b'\'' => {
                    at = self.nested_end(at).unwrap_or_else(|end| end);
                    continue;
                }
                b'/' => {
                    if let Some(Ok(end) | Err(end)) = self.comment_end(at) {
                        at = end;
                        continue;
                    }
                }
                _ if Some(byte) == opening => depth += 1,
                _ if Some(byte) == closing && depth == 1 => return at + 1,
                _ if Some(byte) == closing => depth -= 1,
                _ => {}
            }
            at += 1;
        }
        at
    }
}

pub fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | b'\x0c')
}

pub fn is_name(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_') || !byte.is_ascii()
}
