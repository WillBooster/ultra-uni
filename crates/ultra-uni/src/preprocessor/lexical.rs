// Ported from code-gauge (https://github.com/WillBooster/code-gauge) at e8e30d1
// (native/src/cpp.rs, native/src/cpp/identifier.rs, native/src/util.rs, and native/src/csharp.rs),
// licensed under Apache-2.0. Modified: nodes carry UTF-8 offsets instead of UTF-16 ones, and only
// the directive scanning that the configuration search needs is kept. Named universal characters
// (`\N{...}`) stay unresolved, which saves the Unicode name tables.

use regex::Regex;
use std::{borrow::Cow, cell::OnceCell, ops::Range, sync::LazyLock};
use tree_sitter::Node;

use crate::tree::walk;

/// A directive found by the lexer, which alone decides where its lines start and end.
pub struct DirectiveLine {
    /// From the `#` through the line terminator.
    pub range: Range<usize>,
    /// The start of the physical line that holds the `#`, before any indentation.
    pub line_start: usize,
    pub name: String,
    pub argument: String,
}

const CSHARP_LINE_TERMINATORS: [char; 5] = ['\n', '\r', '\u{85}', '\u{2028}', '\u{2029}'];

const UNIVERSAL: &str =
    r"\\(?:u[0-9a-fA-F]{4}|U[0-9a-fA-F]{8}|u\{[0-9a-fA-F]+\}|N\{[A-Za-z0-9\x20-]+\})";

pub fn identifier(token: &str) -> bool {
    static IDENTIFIER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\A[_\p{XID_Start}]\p{XID_Continue}*\z").unwrap());
    IDENTIFIER.is_match(token)
}

/// The identifier that universal character names spell, or `token` itself.
pub fn identifier_value(token: &str) -> Cow<'_, str> {
    if !token.contains('\\') || token.contains(['"', '\'']) || token.starts_with('/') {
        return Cow::Borrowed(token);
    }
    static ESCAPE: LazyLock<Regex> = LazyLock::new(|| Regex::new(UNIVERSAL).unwrap());
    let mut text = String::new();
    let mut end = 0;
    for m in ESCAPE.find_iter(token) {
        let escape = m.as_str();
        let digits = escape[2..].trim_start_matches('{').trim_end_matches('}');
        let value = u32::from_str_radix(digits, 16)
            .ok()
            .and_then(char::from_u32)
            .filter(|_| !escape.starts_with(r"\N{"));
        let Some(c) = value else {
            return Cow::Borrowed(token);
        };
        text.push_str(&token[end..m.start()]);
        text.push(c);
        end = m.end();
    }
    text.push_str(&token[end..]);
    if end > 0 && identifier(&text) {
        Cow::Owned(text)
    } else {
        Cow::Borrowed(token)
    }
}

/// C and C++ source with line splices removed, mapping offsets back to the physical text.
struct SplicedText {
    joined: String,
    offsets: Vec<Splice>,
}

struct Splice {
    start: usize,
    end: usize,
    joined_offset: usize,
}

impl SplicedText {
    fn new(code: &str, root: Node) -> Option<Self> {
        static LINE_SPLICE: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"\\(?:\r\n?|\n\r?)").unwrap());
        let mut matches = LINE_SPLICE.find_iter(code).peekable();
        matches.peek()?;
        let mut protected = raw_string_ranges(code, root).into_iter().peekable();
        let mut joined = String::with_capacity(code.len());
        let mut offsets = Vec::new();
        let mut previous_end = 0;
        for splice in matches {
            while protected
                .next_if(|range| range.end <= splice.start())
                .is_some()
            {}
            if protected
                .peek()
                .is_some_and(|range| range.contains(&splice.start()))
            {
                continue;
            }
            joined.push_str(&code[previous_end..splice.start()]);
            previous_end = splice.end();
            offsets.push(Splice {
                start: splice.start(),
                end: previous_end,
                joined_offset: joined.len(),
            });
        }
        joined.push_str(&code[previous_end..]);
        Some(Self { joined, offsets })
    }

    fn offset(&self, physical: usize) -> usize {
        let count = self
            .offsets
            .partition_point(|splice| splice.start <= physical);
        self.offsets[..count].last().map_or(physical, |splice| {
            splice.joined_offset + physical.saturating_sub(splice.end)
        })
    }

    fn physical_offset(&self, logical: usize) -> usize {
        self.token_offset(logical, false)
    }

    fn token_offset(&self, logical: usize, before_splices: bool) -> usize {
        let count = self.offsets.partition_point(|splice| {
            splice.joined_offset < logical || !before_splices && splice.joined_offset == logical
        });
        self.offsets[..count].last().map_or(logical, |splice| {
            splice.end + (logical - splice.joined_offset)
        })
    }
}

fn raw_string_ranges(code: &str, root: Node) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    if !code.contains('R') || !code.contains('"') {
        return ranges;
    }
    walk(root, |node, _| {
        let kind = node.kind();
        if !matches!(kind, "raw_string_literal" | "preproc_arg") {
            return true;
        }
        let text = &code[node.byte_range()];
        if let Some(quote) = text.find('"') {
            if kind == "raw_string_literal" {
                ranges.push(node.start_byte() + quote..node.end_byte());
            } else if text.contains('R') {
                // The grammar leaves macro replacements opaque, including any raw literals.
                ranges.push(node.byte_range());
            }
        }
        false
    });
    ranges
}

/// The source whose directives the configuration search reads.
pub struct Source<'a> {
    pub code: &'a str,
    csharp: bool,
    spliced: Option<SplicedText>,
    directives: OnceCell<Vec<DirectiveLine>>,
}

impl<'a> Source<'a> {
    /// `root` is the tree of `code` as written, which locates raw string literals for C and C++.
    pub fn new(code: &'a str, language: &str, root: Node) -> Self {
        let csharp = language == "csharp";
        Self {
            code,
            csharp,
            spliced: (!csharp).then(|| SplicedText::new(code, root)).flatten(),
            directives: OnceCell::new(),
        }
    }

    pub fn directives(&self) -> &[DirectiveLine] {
        self.directives.get_or_init(|| {
            if self.csharp {
                return csharp_directives(self.code);
            }
            let text = self.spliced.as_ref().map_or(self.code, |s| &s.joined);
            let mut headers = Tokens::directives(text);
            if let Some(s) = &self.spliced {
                for header in &mut headers {
                    header.range =
                        s.physical_offset(header.range.start)..s.physical_offset(header.range.end);
                    header.line_start = s.physical_offset(header.line_start);
                }
            }
            headers
        })
    }

    pub fn directive_token_lines(&self, span: &Range<usize>, starts: &[usize]) -> Vec<usize> {
        if !self.code[span.clone()]
            .trim_end_matches(['\r', '\n'])
            .contains('\n')
        {
            return Vec::new();
        }
        let (text, at, end) = self
            .spliced
            .as_ref()
            .map_or((self.code, span.start, span.end), |s| {
                (s.joined.as_str(), s.offset(span.start), s.offset(span.end))
            });
        Tokens::new(&text[at..end])
            .filter(|(_, t)| !t.trim().is_empty() && !t.starts_with("//") && !t.starts_with("/*"))
            // The `#` and the directive name.
            .skip(2)
            .map(|(offset, token)| {
                // A closing delimiter can start with a spliced newline. Its first physical byte
                // locates a function-like macro's replacement list in Clang.
                let real = self
                    .spliced
                    .as_ref()
                    .map_or(at + offset, |s| s.token_offset(at + offset, token == ")"));
                starts.partition_point(|p| *p <= real)
            })
            .collect()
    }

    /// The code with every directive blanked, keeping offsets and line breaks.
    pub fn declaration_layout(&self) -> String {
        let mut bytes = self.code.as_bytes().to_vec();
        for directive in self.directives() {
            for b in &mut bytes[directive.range.clone()] {
                if !matches!(*b, b'\n' | b'\r') {
                    *b = b' ';
                }
            }
        }
        String::from_utf8(bytes).unwrap()
    }
}

fn csharp_directives(code: &str) -> Vec<DirectiveLine> {
    let mut lines = Vec::new();
    let mut offset = 0;
    while offset < code.len() {
        let rest = &code[offset..];
        let content = rest.find(CSHARP_LINE_TERMINATORS).unwrap_or(rest.len());
        let terminator = if rest[content..].starts_with("\r\n") {
            2
        } else {
            rest[content..].chars().next().map_or(0, char::len_utf8)
        };
        let end = offset + content + terminator;
        let line = &code[offset..end];
        let trimmed = line.trim_start_matches('\u{feff}').trim_start();
        if let Some(tail) = trimmed.strip_prefix('#') {
            let (name, argument) =
                Tokens::directive_parts(tail.trim_end_matches(CSHARP_LINE_TERMINATORS));
            lines.push(DirectiveLine {
                range: end - trimmed.len()..end,
                line_start: offset,
                name,
                argument,
            });
        }
        offset = end;
    }
    let conditional = |word: &str| matches!(word, "if" | "elif" | "else" | "endif");
    // Without a conditional there is no configuration to analyze, so the literal filter's
    // parse is skipped.
    if !lines.iter().any(|line| conditional(&line.name)) {
        return Vec::new();
    }
    // Expose both arms to the C# lexer. Changing a marker inside a literal preserves its delimiters.
    let mut visible = code.as_bytes().to_vec();
    for line in &lines {
        if conditional(&line.name) {
            visible[line.range.start] = b'_';
        }
    }
    let visible = String::from_utf8(visible).unwrap();
    let Ok((_, Some(tree))) = crate::parse("csharp", &visible) else {
        return lines;
    };
    let root = tree.root_node();
    lines.retain(|line| !inside_literal(root, line.range.start));
    lines
}

fn inside_literal(root: Node, offset: usize) -> bool {
    let mut node = root.descendant_for_byte_range(offset, offset + 1);
    while let Some(current) = node {
        match current.kind() {
            "comment"
            | "character_literal"
            | "string_literal"
            | "verbatim_string_literal"
            | "raw_string_literal"
            | "string_content"
            | "interpolation_format_clause"
            | "interpolated_string_expression" => return true,
            "interpolation" => return false,
            _ => node = current.parent(),
        }
    }
    false
}

fn is_comment(token: &str) -> bool {
    token.starts_with("//") || token.starts_with("/*")
}

fn is_trivia(token: &str) -> bool {
    token.as_bytes()[0].is_ascii_whitespace() || is_comment(token)
}

pub struct Tokens<'a> {
    source: &'a str,
    offset: usize,
}

impl<'a> Tokens<'a> {
    pub fn new(source: &'a str) -> Self {
        Self { source, offset: 0 }
    }

    fn file(source: &'a str) -> Self {
        Self {
            source,
            offset: source.len() - source.trim_start_matches('\u{feff}').len(),
        }
    }

    fn directives(code: &str) -> Vec<DirectiveLine> {
        let mut result = Vec::new();
        let mut tokens = Tokens::file(code);
        let mut at_line_start = true;
        let mut line_start = 0;
        while let Some((start, token)) = tokens.next() {
            if at_line_start && (token == "#" || token == "%:") {
                let (range, name, argument) = tokens.header(start);
                result.push(DirectiveLine {
                    range,
                    line_start,
                    name,
                    argument,
                });
                line_start = tokens.offset;
            } else if let Some(newline) = token.rfind('\n').filter(|_| is_trivia(token)) {
                at_line_start = true;
                line_start = start + newline + 1;
            } else if !is_trivia(token) {
                at_line_start = false;
            }
        }
        result
    }

    fn directive_parts(after_hash: &str) -> (String, String) {
        let (_, word, argument) = Tokens::new(after_hash).header(0);
        (word, argument)
    }

    fn header(&mut self, start: usize) -> (Range<usize>, String, String) {
        let mut parts = String::new();
        for (_, part) in self.by_ref() {
            if part == "\n" {
                break;
            }
            parts.push_str(if is_comment(part) { " " } else { part });
        }
        let parts = parts.trim_start();
        let end = Tokens::new(parts)
            .next()
            .filter(|(_, word)| identifier(word) || word.starts_with(|c: char| c.is_ascii_digit()))
            .map_or(0, |(_, word)| word.len());
        (
            start..self.offset,
            parts[..end].to_owned(),
            parts[end..].trim().to_owned(),
        )
    }
}

impl<'a> Iterator for Tokens<'a> {
    type Item = (usize, &'a str);

    fn next(&mut self) -> Option<Self::Item> {
        static TOKEN: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(
            &r#"(?xs)\A(?: //[^\n]* | /\* .*? (?: \*/ | \z ) | "(?: \\. | [^"\\\n] )* "? | (?:u8|u|U|L)? '(?: \\. | [^'\\\n] )* '? | :: | && | \|\| | == | != | >= | <= | << | >> | %:%: | %: | \#\# | [0-9][\p{XID_Continue}'.]* | (?:[_\p{XID_Start}]|@ucn)(?:\p{XID_Continue}|@ucn)* | [\x20\t\r\x0B\x0C]+ | . )"#.replace("@ucn", UNIVERSAL)
        ).unwrap()
        });
        let text = self.source.get(self.offset..)?;
        if text.is_empty() {
            return None;
        }
        let len = raw_length(text).unwrap_or_else(|| TOKEN.find(text).unwrap().end());
        let start = self.offset;
        self.offset += len;
        Some((start, &text[..len]))
    }
}

fn raw_length(text: &str) -> Option<usize> {
    let prefix = ["R\"", "u8R\"", "uR\"", "UR\"", "LR\""]
        .into_iter()
        .find(|prefix| text.starts_with(prefix))?;
    let tail = &text[prefix.len()..];
    let open = tail.bytes().take(17).position(|b| b == b'(')?;
    let delimiter = &tail[..open];
    if delimiter
        .bytes()
        .any(|b| b.is_ascii_whitespace() || matches!(b, b')' | b'\\'))
    {
        return None;
    }
    let close = format!("){delimiter}\"");
    let start = prefix.len() + open + 1;
    Some(
        text[start..]
            .find(&close)
            .map_or(text.len(), |i| start + i + close.len()),
    )
}
