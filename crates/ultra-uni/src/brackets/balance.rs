//! Pairs the brackets of an outline and measures how badly the pairs fit the indentation.

use std::collections::VecDeque;

use super::outline::{Bracket, Line, Outline, Start};

#[derive(Clone)]
pub enum Edit {
    Insert {
        at: usize,
        bracket: char,
        /// What goes before the bracket.
        indent: Option<u32>,
    },
    Remove {
        at: usize,
    },
}

pub struct Suggestion {
    pub edit: Edit,
    /// The bracket that the inserted one pairs with.
    pub partner: Option<usize>,
}

/// How many places to judge. Each takes another pass over the lines and brackets, so a longer file
/// gets fewer of them.
const PLACES: std::ops::RangeInclusive<usize> = 16..=256;
const MOST_STEPS: usize = 1 << 21;

/// The cost of a bracket without a partner, which no indentation outweighs.
const UNPAIRED: u64 = 1 << 32;

/// One mistake can leave a few brackets without a partner. With more of them than this, the file is
/// not code with a mistake, or the parser did not understand its tokens.
const MOST_UNPAIRED: u64 = 64;

/// The most edits to try for one bracket. Each takes another parse.
const MOST_EDITS: usize = 6;

/// Edits that could balance the brackets, the most likely first, or none if they are balanced
/// or beyond repair.
pub fn suggestions(code: &str, outline: &Outline) -> Vec<Suggestion> {
    let most = MOST_STEPS / (outline.lines.len() + outline.brackets.len() + 1);
    let most = most.clamp(*PLACES.start(), *PLACES.end());
    let mut places = VecDeque::new();
    let cost = Pairing::new(code, outline, None).run(Some((&mut places, most)));
    if !(1..=MOST_UNPAIRED).contains(&(cost / UNPAIRED)) {
        return Vec::new();
    }
    let mut ranked: Vec<(u64, Place)> = places
        .into_iter()
        .map(|place| (Pairing::new(code, outline, Some(place)).run(None), place))
        .filter(|&(changed, _)| changed < cost)
        .collect();
    ranked.sort_by_key(|&(cost, place)| (cost, place.is_empty_block(outline)));
    ranked
        .into_iter()
        .take(MOST_EDITS)
        .flat_map(|(_, place)| place.edits(code, outline))
        .take(MOST_EDITS)
        .collect()
}

/// A possible mistake.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    /// The bracket at a position of the outline should be closed at an offset.
    Unclosed {
        opener: usize,
        line: usize,
        at: usize,
        code_end: usize,
    },
    /// The closing bracket at a position of the outline closes nothing.
    Surplus(usize),
}

impl Place {
    /// Whether nothing but comments would be in the brackets. Blocks that lack their end and whose
    /// content is not indented are more common than such ones.
    fn is_empty_block(self, outline: &Outline) -> bool {
        match self {
            Self::Unclosed {
                opener, code_end, ..
            } => outline.brackets[opener].at as usize + 1 == code_end,
            Self::Surplus(_) => false,
        }
    }

    fn before(open: &Open, line: &Line) -> Self {
        Self::Unclosed {
            opener: open.bracket,
            line: open.line,
            at: line.end as usize,
            code_end: line.code_end as usize,
        }
    }

    fn edits(self, code: &str, outline: &Outline) -> Vec<Suggestion> {
        match self {
            Self::Unclosed {
                opener,
                line,
                at,
                code_end,
            } => {
                let bracket = &outline.brackets[opener];
                let line_end = outline
                    .lines
                    .get(line + 1)
                    .map_or(outline.code_end, |next| next.code_end)
                    as usize;
                let edits = if bracket.text == b'{' {
                    let indent = outline.lines[line].indent;
                    closing_braces(code, at, indent, (line_end == code_end).then_some(code_end))
                } else {
                    let ends = ends_of(code, code_end).chain(ends_of(code, line_end));
                    ends.filter(|&at| at > bracket.at as usize)
                        .map(|at| Edit::insert(at, partner(bracket.text)))
                        .collect()
                };
                let partner = Some(bracket.at as usize);
                edits
                    .into_iter()
                    .map(|edit| Suggestion { edit, partner })
                    .collect()
            }
            Self::Surplus(index) => {
                let at = outline.brackets[index].at as usize;
                let opening = opening(outline, index).map(|end| Suggestion {
                    edit: Edit::insert(end, b'{'),
                    partner: Some(at),
                });
                let remove = Suggestion {
                    edit: Edit::Remove { at },
                    partner: None,
                };
                opening.into_iter().chain([remove]).collect()
            }
        }
    }
}

/// A `}` at `at`, on a line of its own if nothing follows it, or else at the end of the line that
/// has the `{` too, which is at `same_line`.
fn closing_braces(code: &str, at: usize, indent: u32, same_line: Option<usize>) -> Vec<Edit> {
    let rest = code[at..].trim_start_matches([' ', '\t', '\r']);
    let is_line_end = rest.is_empty() || rest.starts_with('\n');
    let brace = Edit::Insert {
        at,
        bracket: '}',
        indent: is_line_end.then_some(indent),
    };
    let others = same_line.into_iter().flat_map(|end| ends_of(code, end));
    std::iter::once(brace)
        .chain(others.map(|at| Edit::insert(at, b'}')))
        .collect()
}

/// Where a bracket can go in code that ends at `end`: also before the token that ends a statement
/// or starts its block.
fn ends_of(code: &str, end: usize) -> impl Iterator<Item = usize> {
    let before = code[..end].ends_with([';', '{', ':', ',']).then(|| end - 1);
    before.into_iter().chain([end])
}

/// The end of the line that lacks the `{` of a `}`: the line has the same indentation, and what
/// follows it is deeper.
fn opening(outline: &Outline, closing: usize) -> Option<usize> {
    let bracket = &outline.brackets[closing];
    let next = outline
        .lines
        .partition_point(|line| line.start <= bracket.at);
    let close = &outline.lines[next - 1];
    if bracket.text != b'}' || close.start != bracket.at {
        return None;
    }
    let content = outline.lines[..next - 1]
        .iter()
        .rposition(|line| line.starts_with != Start::Comment && line.indent <= close.indent)?
        + 1;
    let header = &outline.lines[content - 1];
    let first = outline.lines.get(content)?;
    let is_opening = content < next - 1 && header.indent == close.indent;
    is_opening.then_some(first.code_end as usize)
}

impl Edit {
    fn insert(at: usize, bracket: u8) -> Self {
        Self::Insert {
            at,
            bracket: bracket as char,
            indent: None,
        }
    }

    pub fn apply(&self, text: &str) -> String {
        let mut result = String::with_capacity(text.len() + self.added());
        match self {
            Self::Insert {
                at,
                bracket,
                indent,
            } => {
                // Code that a configuration hides can have a character of several bytes here.
                let at = text.floor_char_boundary(*at);
                result.push_str(&text[..at]);
                if let Some(indent) = indent {
                    result.push('\n');
                    result.extend(std::iter::repeat_n(' ', *indent as usize));
                }
                result.push(*bracket);
                result.push_str(&text[at..]);
            }
            Self::Remove { at } => {
                result.push_str(&text[..*at]);
                result.push(' ');
                result.push_str(&text[at + 1..]);
            }
        }
        result
    }

    /// How many bytes `apply` adds.
    pub fn added(&self) -> usize {
        match self {
            Self::Insert {
                bracket, indent, ..
            } => bracket.len_utf8() + indent.map_or(0, |indent| 1 + indent as usize),
            Self::Remove { .. } => 0,
        }
    }

    /// Whether what is at `offset` in the text after this edit comes from it.
    pub fn has_inserted(&self, offset: usize) -> bool {
        match self {
            Self::Insert { at, .. } => (*at..*at + self.added()).contains(&offset),
            Self::Remove { .. } => false,
        }
    }

    /// The offset in the text before this edit of `offset` in the text after it.
    pub fn before(&self, offset: usize) -> usize {
        match self {
            Self::Insert { at, .. } if offset > *at => {
                (*at).max(offset.saturating_sub(self.added()))
            }
            _ => offset,
        }
    }
}

/// The indentation at which an opening bracket can be closed: that of its line, or of the line on
/// which a statement over several lines starts.
#[derive(Clone, Copy)]
struct Anchor {
    low: u32,
    high: u32,
    /// Whether the line starts with an operator, whose operand can have an indentation of its own.
    is_hanging: bool,
}

struct Open {
    bracket: usize,
    line: usize,
    anchor: Anchor,
    content: Content,
    /// The first line since which everything is too shallow to be inside the brackets.
    shallow: Option<usize>,
    is_suggested: bool,
}

/// The lines directly inside brackets, or outside all of them.
#[derive(Default)]
struct Content {
    /// The indentation of the first line.
    first: Option<u32>,
    /// The indentation of the latest line.
    latest: Option<u32>,
    /// The indentation of the line that the latest one continues.
    continued: Option<u32>,
}

struct Pairing<'o> {
    code: &'o [u8],
    outline: &'o Outline,
    change: Option<Place>,
    open: Vec<Open>,
    /// The number of open `(`, `[`, and `{`.
    counts: [usize; 3],
    top_level: Content,
    cost: u64,
    places: VecDeque<Place>,
    most_places: usize,
}

impl<'o> Pairing<'o> {
    fn new(code: &'o str, outline: &'o Outline, change: Option<Place>) -> Self {
        Self {
            code: code.as_bytes(),
            outline,
            change,
            open: Vec::new(),
            counts: [0; 3],
            top_level: Content::default(),
            cost: 0,
            places: VecDeque::new(),
            most_places: 0,
        }
    }

    /// The cost of the pairs, and in `places` what could reduce it.
    fn run(mut self, places: Option<(&mut VecDeque<Place>, usize)>) -> u64 {
        self.most_places = places.as_ref().map_or(0, |(_, most)| *most);
        let outline = self.outline;
        for (index, line) in outline.lines.iter().enumerate() {
            self.close_before(line.start as usize);
            self.start_line(index, line);
            let mut anchor = self.line_anchor(line);
            let end = outline
                .lines
                .get(index + 1)
                .map_or(outline.brackets.len(), |next| next.first_bracket as usize);
            let start = line.first_bracket as usize;
            for (position, bracket) in outline.brackets.iter().enumerate().take(end).skip(start) {
                self.close_before(bracket.at as usize);
                if is_open(bracket.text) {
                    self.counts[slot(bracket.text)] += 1;
                    self.open.push(Open {
                        bracket: position,
                        line: index,
                        anchor,
                        content: Content::default(),
                        shallow: None,
                        is_suggested: false,
                    });
                } else if self.change != Some(Place::Surplus(position))
                    && let Some(opener) = self.close(index, line, position, bracket)
                    && opener.line != index
                {
                    anchor = opener.anchor;
                }
            }
        }
        self.close_before(usize::MAX);
        while let Some(opener) = self.open.pop() {
            self.cost += UNPAIRED;
            self.suggest_closing(&opener, None);
        }
        if let Some((places, _)) = places {
            *places = self.places;
        }
        self.cost
    }

    /// Applies the change once the pass reaches its place.
    fn close_before(&mut self, offset: usize) {
        let Some(Place::Unclosed { opener, at, .. }) = self.change else {
            return;
        };
        if offset < at {
            return;
        }
        self.change = None;
        while self.open.last().is_some_and(|open| open.bracket >= opener) {
            let popped = self.pop();
            if popped.bracket != opener {
                self.cost += UNPAIRED;
            }
        }
    }

    fn start_line(&mut self, index: usize, line: &Line) {
        if matches!(line.starts_with, Start::Close | Start::Literal) {
            return;
        }
        let Some(open) = self.open.last_mut() else {
            if line.starts_with != Start::Comment {
                self.cost += self.top_level.add(line, self.code);
            }
            return;
        };
        let mut place = open
            .may_be_empty(line, self.outline)
            .then(|| Place::before(open, line));
        let is_evidence = open.is_left_by(index, line, self.outline);
        if line.starts_with != Start::Comment {
            self.cost += open.content.add(line, self.code);
        } else if open.content.first.is_none() && line.indent > open.anchor.high {
            open.content.first = Some(line.indent);
        }
        if is_evidence {
            self.cost += 1;
            if !std::mem::replace(&mut open.is_suggested, true) {
                place = Some(open.unclosed(self.outline, None));
            }
        }
        if let Some(place) = place {
            self.suggest(place);
        }
    }

    fn line_anchor(&self, line: &Line) -> Anchor {
        let content = self
            .open
            .last()
            .map_or(&self.top_level, |open| &open.content);
        Anchor {
            low: content.continued.unwrap_or(line.indent).min(line.indent),
            high: line.indent,
            is_hanging: line.starts_with == Start::Operator,
        }
    }

    /// Pairs a closing bracket and returns the bracket that it closes.
    fn close(
        &mut self,
        index: usize,
        line: &Line,
        position: usize,
        bracket: &Bracket,
    ) -> Option<Open> {
        let kind = slot(bracket.text);
        if self.counts[kind] == 0 {
            self.cost += UNPAIRED;
            self.suggest(Place::Surplus(position));
            if let Some(open) = self.open.last() {
                let place = open.unclosed(self.outline, Some(bracket));
                self.suggest(place);
            }
            return None;
        }
        let mut opener = self.pop();
        while slot(self.outline.brackets[opener.bracket].text) != kind {
            self.cost += UNPAIRED;
            self.suggest(Place::Surplus(position));
            self.suggest_closing(&opener, Some(bracket));
            opener = self.pop();
        }
        let is_first = line.starts_with == Start::Close && line.start == bracket.at;
        if is_first && opener.line != index && !opener.fits(line.indent, bracket.text) {
            self.cost += 1;
            self.suggest_closing(&opener, Some(bracket));
            self.suggest(Place::Surplus(position));
        }
        Some(opener)
    }

    fn pop(&mut self) -> Open {
        let open = self.open.pop().expect("a bracket is open");
        self.counts[slot(self.outline.brackets[open.bracket].text)] -= 1;
        open
    }

    fn suggest_closing(&mut self, opener: &Open, before: Option<&Bracket>) {
        let place = opener.unclosed(self.outline, before);
        self.suggest(place);
    }

    fn suggest(&mut self, place: Place) {
        if self.most_places == 0
            || self
                .places
                .iter()
                .rev()
                .take(4)
                .any(|&other| other == place)
        {
            return;
        }
        if self.places.len() == self.most_places {
            // The mistake can be anywhere, but rather at the start or at the end of what does not
            // fit than in the middle of a file with an unusual layout.
            self.places.remove(self.most_places / 2);
        }
        self.places.push_back(place);
    }
}

impl Open {
    /// Whether the line, which is the first one after the bracket, could also follow an empty block. A
    /// block whose content is not indented looks the same, so this costs nothing.
    fn may_be_empty(&self, line: &Line, outline: &Outline) -> bool {
        line.starts_with == Start::Item
            && self.content.first.is_none()
            && line.indent <= self.anchor.high
            && outline.brackets[self.bracket].ends_line
    }

    /// Whether the line, which is directly inside the brackets, shows that they should be closed.
    fn is_left_by(&mut self, index: usize, line: &Line, outline: &Outline) -> bool {
        let ends_line = outline.brackets[self.bracket].ends_line;
        let is_shallow = if ends_line {
            self.content.first.is_some_and(|first| line.indent < first)
        } else {
            line.indent <= self.anchor.high
        };
        if !is_shallow {
            self.shallow = None;
            self.is_suggested = false;
        } else if line.starts_with != Start::Label {
            self.shallow.get_or_insert(index);
        }
        is_shallow
            && match line.starts_with {
                Start::Item => true,
                Start::Operator => ends_line,
                _ => false,
            }
    }

    /// Closes the bracket where the lines became too shallow for it, or else before `bracket` or at
    /// the end of the file.
    fn unclosed(&self, outline: &Outline, before: Option<&Bracket>) -> Place {
        if let Some(line) = self.shallow {
            return Place::before(self, &outline.lines[line]);
        }
        let (at, code_end) = match before {
            Some(bracket) => {
                let next = outline
                    .lines
                    .partition_point(|line| line.start <= bracket.at);
                let line = &outline.lines[next - 1];
                if line.start == bracket.at {
                    return Place::before(self, line);
                }
                (bracket.at, bracket.at)
            }
            None => (outline.end, outline.code_end),
        };
        Place::Unclosed {
            opener: self.bracket,
            line: self.line,
            at: at as usize,
            code_end: code_end as usize,
        }
    }

    fn fits(&self, indent: u32, close: u8) -> bool {
        (self.anchor.low..=self.anchor.high).contains(&indent)
            || close != b'}' && self.content.first == Some(indent)
            || self.anchor.is_hanging
                && indent > self.anchor.high
                && self.content.first.is_some_and(|first| indent < first)
    }
}

impl Content {
    /// Adds a line and returns its cost.
    fn add(&mut self, line: &Line, code: &[u8]) -> u64 {
        let before = code[..line.code_end as usize].last();
        let latest = self.latest.replace(line.indent);
        if self.first.is_none() && line.starts_with != Start::Label {
            self.first = Some(line.indent);
        }
        let Some(latest) = latest else {
            return 0;
        };
        if matches!(before, Some(b';' | b'{' | b'}' | b',' | b':')) {
            self.continued = None;
            let is_finished = matches!(before, Some(b';' | b'}'));
            return u64::from(is_finished && line.indent > latest);
        }
        if line.indent > latest {
            self.continued.get_or_insert(latest);
        } else if self.continued.is_some_and(|start| line.indent <= start) {
            self.continued = None;
        }
        0
    }
}

fn is_open(bracket: u8) -> bool {
    matches!(bracket, b'(' | b'[' | b'{')
}

fn slot(bracket: u8) -> usize {
    match bracket {
        b'(' | b')' => 0,
        b'[' | b']' => 1,
        _ => 2,
    }
}

fn partner(open: u8) -> u8 {
    match open {
        b'(' => b')',
        b'[' => b']',
        _ => b'}',
    }
}
