//! Documentation comments, whose text has a syntax with paragraphs, headings, lists, code, and
//! links: <https://go.dev/doc/comment>.

use std::ops::Range;

enum Block<'a> {
    Paragraph(String),
    Heading(&'a str),
    Code(Vec<&'a str>),
    List {
        items: Vec<Item<'a>>,
        /// Whether a blank line precedes it.
        is_apart: bool,
        /// Whether blank lines separate its items.
        is_loose: bool,
    },
}

struct Item<'a> {
    /// Empty in a bullet list.
    number: &'a str,
    paragraphs: Vec<String>,
}

/// Defines what `[text]` links to.
struct Link<'a> {
    text: &'a str,
    url: &'a str,
    is_used: bool,
}

#[derive(Clone, Copy)]
enum Kind {
    Code,
    Heading,
    List,
    Paragraph,
}

/// The lines of the comments `texts` that document a declaration, or `None` if they stay as they
/// are.
// code-gauge-allow functionNcss -- one pass over the blocks of a comment
pub fn format(texts: &[&str]) -> Option<Vec<String>> {
    if let [text] = texts
        && let Some(text) = text.strip_prefix("/*")
    {
        let text = text.strip_suffix("*/")?;
        // Comments with a column of asterisks are not documentation.
        let has_stars = text.split('\n').skip(1).enumerate().all(|(index, line)| {
            let line = line.trim_start_matches([' ', '\t']);
            line.starts_with('*') || line.is_empty() && index + 2 == text.split('\n').count()
        });
        if !text.contains('\n') || has_stars {
            return None;
        }
        let lines = format_text(&text.split('\n').collect::<Vec<_>>());
        return Some(vec![format!(
            "/*\n{}*/",
            lines
                .iter()
                .map(|line| format!("{line}\n"))
                .collect::<String>()
        )]);
    }
    let mut directives = Vec::new();
    let mut lines = Vec::new();
    for text in texts {
        let text = text.strip_prefix("//")?.trim_end_matches('\r');
        if is_directive(text) {
            directives.push(text);
        } else {
            lines.push(text.strip_prefix(' ').unwrap_or(text));
        }
    }
    if lines.is_empty() {
        return None;
    }
    let mut formatted: Vec<String> = format_text(&lines)
        .into_iter()
        .map(|line| match line.as_bytes().first() {
            None => "//".to_owned(),
            Some(b'\t') => format!("//{line}"),
            _ => format!("// {line}"),
        })
        .collect();
    if !directives.is_empty() {
        formatted.push("//".to_owned());
        formatted.extend(directives.iter().map(|text| format!("//{text}")));
    }
    Some(formatted)
}

/// Whether a comment with this text after its slashes is an instruction to a tool.
pub fn is_directive(text: &str) -> bool {
    if ["line ", "extern ", "export "]
        .iter()
        .any(|prefix| text.starts_with(prefix))
    {
        return true;
    }
    let is_word = |byte: &u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    text.split_once(':').is_some_and(|(tool, name)| {
        !tool.is_empty()
            && tool.bytes().all(|byte| is_word(&byte))
            && name.as_bytes().first().is_some_and(is_word)
    })
}

/// Whether a comment limits the builds that the file is a part of.
pub fn is_constraint(text: &str) -> bool {
    is_go_build(text) || is_plus_build(text)
}

pub fn is_go_build(text: &str) -> bool {
    text.strip_prefix("//go:build").is_some_and(ends_word)
}

/// Whether a comment is a build constraint in the syntax of old versions.
pub fn is_plus_build(text: &str) -> bool {
    text.strip_prefix("//")
        .and_then(|text| text.trim().strip_prefix("+build"))
        .is_some_and(ends_word)
}

fn ends_word(rest: &str) -> bool {
    rest.is_empty() || rest.starts_with(char::is_whitespace)
}

fn format_text(lines: &[&str]) -> Vec<String> {
    let lines = unindent(lines);
    let mut links = Vec::new();
    let blocks = read_blocks(&lines, &mut links);
    for block in &blocks {
        match block {
            Block::Paragraph(text) => mark_used_links(text, &mut links),
            Block::List { items, .. } => items
                .iter()
                .flat_map(|item| &item.paragraphs)
                .for_each(|text| mark_used_links(text, &mut links)),
            Block::Heading(_) | Block::Code(_) => {}
        }
    }
    let mut output: Vec<String> = Vec::new();
    for block in &blocks {
        let is_apart = match block {
            Block::List {
                is_apart, is_loose, ..
            } => *is_apart || *is_loose,
            _ => true,
        };
        if is_apart && !output.is_empty() {
            output.push(String::new());
        }
        print_block(block, &mut output);
    }
    // Unused links come last, which makes them easy to notice.
    for is_used in [true, false] {
        let mut links = links
            .iter()
            .filter(|link| link.is_used == is_used)
            .peekable();
        if links.peek().is_some() {
            output.push(String::new());
        }
        output.extend(links.map(|link| format!("[{}]: {}", link.text, link.url)));
    }
    output
}

// code-gauge-allow functionCognitiveComplexity -- one arm per kind of block
fn print_block(block: &Block, output: &mut Vec<String>) {
    match block {
        Block::Paragraph(text) => {
            output.extend(with_curly_quotes(text).split('\n').map(str::to_owned));
        }
        Block::Heading(text) => output.push(format!("# {text}")),
        Block::Code(lines) => output.extend(lines.iter().map(|line| {
            if line.is_empty() {
                String::new()
            } else {
                format!("\t{line}")
            }
        })),
        Block::List {
            items, is_loose, ..
        } => {
            for (index, item) in items.iter().enumerate() {
                if index > 0 && *is_loose {
                    output.push(String::new());
                }
                let marker = if item.number.is_empty() {
                    "  - ".to_owned()
                } else {
                    format!(" {}. ", item.number)
                };
                for (index, text) in item.paragraphs.iter().enumerate() {
                    if index > 0 {
                        output.push(String::new());
                    }
                    let text = with_curly_quotes(text).replace('\n', "\n    ");
                    let start = if index == 0 { &marker } else { "    " };
                    output.extend(format!("{start}{text}").split('\n').map(str::to_owned));
                }
            }
        }
    }
}

fn read_blocks<'a>(lines: &[&'a str], links: &mut Vec<Link<'a>>) -> Vec<Block<'a>> {
    let mut blocks = Vec::new();
    let mut previous_end = 0;
    for (range, kind) in read_ranges(lines) {
        let is_apart = previous_end < range.start;
        previous_end = range.end;
        let lines = &lines[range];
        blocks.extend(match kind {
            Kind::Code => Some(Block::Code(unindent(lines))),
            Kind::Heading => {
                let text = lines[0].strip_prefix("# ").or(lines[0].strip_prefix("#\t"));
                Some(Block::Heading(text.unwrap_or(lines[0]).trim()))
            }
            Kind::List => Some(read_list(lines, is_apart, links)),
            Kind::Paragraph => read_paragraph(lines, links).map(Block::Paragraph),
        });
    }
    blocks
}

/// The lines of each block.
// code-gauge-allow functionNcss -- where a block starts depends on how the one before it ended
// code-gauge-allow functionCognitiveComplexity -- where a block starts depends on how the one before it ended
fn read_ranges(lines: &[&str]) -> Vec<(Range<usize>, Kind)> {
    let mut ranges = Vec::new();
    let mut index = 0;
    // Lines before this one count as indented, because they start code or a list by mistake.
    let mut indented_end = 0;
    loop {
        while lines.get(index).is_some_and(|line| line.is_empty()) {
            index += 1;
        }
        if index == lines.len() {
            return ranges;
        }
        let start = index;
        let end;
        let kind;
        if index < indented_end || is_indented(lines[index]) {
            end = indented_run_end(lines, start, indented_end);
            kind = if is_list(lines[start]) {
                Kind::List
            } else {
                Kind::Code
            };
        } else {
            let paragraph_end = lines[start + 1..]
                .iter()
                .position(|line| line.is_empty() || is_indented(line))
                .map_or(lines.len(), |length| start + 1 + length);
            end = unindented_end(lines, start, paragraph_end);
            if end < paragraph_end {
                indented_end = paragraph_end;
            }
            if start == end {
                continue;
            }
            let is_heading =
                end - start == 1 && (is_heading(lines[start]) || is_old_heading(lines, start));
            kind = if is_heading {
                Kind::Heading
            } else {
                Kind::Paragraph
            };
        }
        ranges.push((start..end, kind));
        index = end;
    }
}

/// Where code or a list ends that begins at `start`.
fn indented_run_end(lines: &[&str], start: usize, indented_end: usize) -> usize {
    let mut can_list = start < indented_end && is_list(lines[start]);
    let mut end = start + 1;
    while let Some(line) = lines.get(end)
        && (line.is_empty() || end < indented_end || is_indented(line) || can_list && is_list(line))
    {
        can_list &= !line.is_empty();
        end += 1;
    }
    while end > start && lines[end - 1].is_empty() {
        end -= 1;
    }
    let closes_code = lines.get(end).is_some_and(|line| line.starts_with('}'));
    end + usize::from(closes_code)
}

/// Where the paragraph ends in `start..end`. If an indented line follows without a blank line, the
/// last lines can belong to that.
fn unindented_end(lines: &[&str], start: usize, end: usize) -> usize {
    if lines
        .get(end)
        .is_none_or(|line| line.is_empty() || is_list(line))
    {
        return end;
    }
    if is_list(lines[end - 1]) {
        let items = lines[start..end].iter().rev();
        return end - items.take_while(|line| is_list(line)).count();
    }
    end - usize::from(lines[end - 1].ends_with(['{', '\\']))
}

fn is_indented(line: &str) -> bool {
    line.starts_with([' ', '\t'])
}

fn is_heading(line: &str) -> bool {
    (line.starts_with("# ") || line.starts_with("#\t")) && line.trim() != "#"
}

/// Whether the line is a heading of the syntax before Go 1.19: a short text between blank lines
/// that looks like no sentence.
fn is_old_heading(lines: &[&str], index: usize) -> bool {
    let is_between_blanks = index > 0
        && lines[index - 1].is_empty()
        && lines.get(index + 1).is_some_and(|line| line.is_empty())
        && lines.get(index + 2).is_some_and(|line| !is_indented(line));
    let line = lines[index].trim();
    let ends_words = |text: &str, starts: &[&str]| {
        text.is_empty() || starts.iter().any(|start| text.starts_with(start))
    };
    is_between_blanks
        && line.starts_with(char::is_uppercase)
        && line.ends_with(|c: char| c.is_alphabetic() || c.is_numeric())
        && !line.contains(|c: char| ";:!?+*/=[]{}_^°&§~%#@<\">\\".contains(c))
        && line
            .split('\'')
            .skip(1)
            .all(|rest| rest == "s" || rest.starts_with("s "))
        && line
            .split('.')
            .skip(1)
            .all(|rest| !ends_words(rest, &[" "]))
}

/// The text of a paragraph, or `None` if it only defines links.
fn read_paragraph<'a>(lines: &[&'a str], links: &mut Vec<Link<'a>>) -> Option<String> {
    let definitions: Option<Vec<Link>> = lines.iter().map(|line| read_link(line)).collect();
    let Some(definitions) = definitions else {
        return Some(lines.join("\n"));
    };
    links.extend(definitions);
    None
}

fn read_link(line: &str) -> Option<Link<'_>> {
    let (text, url) = line.strip_prefix('[')?.split_once("]:")?;
    if !is_indented(url) || url.len() < 2 {
        return None;
    }
    let url = url[1..].trim();
    let (scheme, _) = url.split_once("://")?;
    is_scheme(scheme).then_some(Link {
        text,
        url,
        is_used: false,
    })
}

fn read_list<'a>(lines: &[&'a str], is_apart: bool, links: &mut Vec<Link<'a>>) -> Block<'a> {
    let is_numbered = read_marker(lines[0]).is_some_and(|(number, _)| !number.is_empty());
    let mut items: Vec<Item> = Vec::new();
    let mut is_loose = false;
    let mut paragraph: Vec<&str> = Vec::new();
    let mut end_paragraph = |items: &mut Vec<Item<'a>>, paragraph: &mut Vec<&'a str>| {
        if let Some(item) = items.last_mut()
            && !paragraph.is_empty()
        {
            item.paragraphs.extend(read_paragraph(paragraph, links));
        }
        paragraph.clear();
    };
    for line in lines {
        let mut text = *line;
        if let Some((number, rest)) = read_marker(line)
            && number.is_empty() != is_numbered
        {
            end_paragraph(&mut items, &mut paragraph);
            items.push(Item {
                number,
                paragraphs: Vec::new(),
            });
            text = rest;
        }
        let text = text.trim();
        if text.is_empty() {
            is_loose = true;
            end_paragraph(&mut items, &mut paragraph);
        } else {
            paragraph.push(text);
        }
    }
    end_paragraph(&mut items, &mut paragraph);
    is_loose |= items.iter().any(|item| item.paragraphs.len() != 1);
    Block::List {
        items,
        is_apart,
        is_loose,
    }
}

fn is_list(line: &str) -> bool {
    read_marker(line).is_some()
}

/// The number of a list item, which is empty for a bullet, and its text.
fn read_marker(line: &str) -> Option<(&str, &str)> {
    let line = line.trim();
    let (number, rest) = if let Some(rest) = line.strip_prefix(['•', '*', '+', '-']) {
        ("", rest)
    } else {
        let rest = line.trim_start_matches(|c: char| c.is_ascii_digit());
        let number = &line[..line.len() - rest.len()];
        if number.is_empty() {
            return None;
        }
        (number, rest.strip_prefix(['.', ')'])?)
    };
    (is_indented(rest) && !rest.trim().is_empty()).then_some((number, rest))
}

/// `lines` without their common indentation and the blank lines around them.
fn unindent<'a>(lines: &[&'a str]) -> Vec<&'a str> {
    let lines = trim_blank(lines);
    let Some(first) = lines.first() else {
        return Vec::new();
    };
    let indentation =
        |line: &'a str| &line[..line.len() - line.trim_start_matches([' ', '\t']).len()];
    let mut shared = indentation(first);
    for line in lines.iter().filter(|line| !line.is_empty()) {
        let length = shared
            .bytes()
            .zip(indentation(line).bytes())
            .take_while(|(a, b)| a == b)
            .count();
        shared = &shared[..length];
    }
    let lines: Vec<&str> = lines
        .iter()
        .map(|line| line.strip_prefix(shared).unwrap_or(line))
        .map(|line| if line.trim().is_empty() { "" } else { line })
        .collect();
    trim_blank(&lines).to_vec()
}

fn trim_blank<'l, 'a>(mut lines: &'l [&'a str]) -> &'l [&'a str] {
    while let [first, rest @ ..] = lines
        && first.is_empty()
    {
        lines = rest;
    }
    while let [rest @ .., last] = lines
        && last.is_empty()
    {
        lines = rest;
    }
    lines
}

fn mark_used_links(text: &str, links: &mut [Link]) {
    let mut name: Option<String> = None;
    for c in text.chars() {
        match c {
            '[' => name = Some(name.take().unwrap_or_default()),
            ']' => {
                let used = name
                    .take()
                    .and_then(|name| links.iter_mut().find(|link| link.text == name));
                if let Some(link) = used {
                    link.is_used = true;
                }
            }
            _ => {
                if let Some(name) = &mut name {
                    name.push(if matches!(c, '\n' | '\t') { ' ' } else { c });
                }
            }
        }
    }
}

/// Two backquotes or two single quotes stand for quotation marks, except in URLs and in the code
/// fences of Markdown.
fn with_curly_quotes(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let is_inside_word = output.ends_with(|c: char| c.is_alphanumeric() || c == '_');
        let length = if c.is_alphabetic() && !is_inside_word {
            url_length(rest).unwrap_or(c.len_utf8())
        } else if rest.starts_with("```") {
            rest.len() - rest.trim_start_matches('`').len()
        } else if rest.starts_with("``") || rest.starts_with("''") {
            output.push(if c == '`' { '“' } else { '”' });
            rest = &rest[2..];
            continue;
        } else {
            c.len_utf8()
        };
        output.push_str(&rest[..length]);
        rest = &rest[length..];
    }
    output
}

/// The longest text in the brackets of a link.
const BRACKET_LIMIT: usize = 1000;

/// The length of the URL that `text` starts with.
// code-gauge-allow functionNcss -- one scan over a link
fn url_length(text: &str) -> Option<usize> {
    let (scheme, rest) = text.split_at(text.find(|c: char| !c.is_ascii_lowercase())?);
    let rest = rest.strip_prefix("://").filter(|_| is_scheme(scheme))?;
    let start = text.len() - rest.len();
    let is_mark = |c: char| ".,:;?!".contains(c);
    let is_host = |c: char| c.is_ascii_alphanumeric() || "_@-.[]:".contains(c);
    let host = &rest[..rest.find(|c| !is_host(c)).unwrap_or(rest.len())];
    let host = host.trim_end_matches(is_mark);
    if host.is_empty() || host.starts_with(is_mark) {
        return None;
    }
    let host_end = start + host.len();
    let mut end = host_end;
    let mut open = Vec::new();
    for (index, c) in text
        .char_indices()
        .skip_while(|&(index, _)| index < host_end)
    {
        match c {
            _ if is_mark(c) => continue,
            '(' => open.push(')'),
            '{' => open.push('}'),
            '[' => open.push(']'),
            ')' | '}' | ']' => {
                if open.pop() != Some(c) {
                    break;
                }
            }
            _ if c.is_ascii_alphanumeric() || "$'*+&#=@~_/-%".contains(c) => {}
            _ => break,
        }
        if open.is_empty() {
            end = index + 1;
        } else if index - end > BRACKET_LIMIT {
            // Each link in the text after the bracket would otherwise search it again.
            break;
        }
    }
    Some(end)
}

fn is_scheme(text: &str) -> bool {
    matches!(
        text,
        "file" | "ftp" | "gopher" | "http" | "https" | "mailto" | "nntp"
    )
}
