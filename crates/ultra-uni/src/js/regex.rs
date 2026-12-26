//! A parser for JavaScript regular expressions that reports the tokens the rules need.

use std::collections::{BTreeSet, HashMap};
use std::ops::Range;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Look {
    None,
    Ahead { negative: bool },
    Behind { negative: bool },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    /// A single character, with the escape that spells it.
    Char {
        code: u32,
        escaped: bool,
    },
    /// `.`, `\d`, `\p{...}`, and the like.
    Set,
    Assertion,
    Alternative,
    Quantifier,
    Open {
        capture: Option<usize>,
        look: Look,
    },
    Close,
    ClassOpen {
        negated: bool,
    },
    ClassClose,
    BackReference {
        group: usize,
    },
}

pub struct Token {
    pub tok: Tok,
    /// The bytes of the pattern that the token spans.
    pub range: Range<usize>,
}

pub struct Regex {
    pub tokens: Vec<Token>,
}

/// Parses a pattern, or describes why JavaScript rejects it.
pub fn parse(pattern: &str, flags: &str) -> Result<Regex, String> {
    for (index, flag) in flags.char_indices() {
        if !"dgimsuvy".contains(flag) {
            return Err(format!("unknown flag `{flag}`"));
        }
        if flags[..index].contains(flag) {
            return Err(format!("flag `{flag}` is repeated"));
        }
    }
    if flags.contains('u') && flags.contains('v') {
        return Err("flags `u` and `v` cannot be combined".to_owned());
    }
    let found = group_names(pattern);
    let mut names: HashMap<&str, Option<usize>> = HashMap::new();
    for (index, name) in found.iter().enumerate() {
        if let Some(name) = name {
            names
                .entry(name)
                .and_modify(|group| *group = None)
                .or_insert(Some(index + 1));
        }
    }
    let mut parser = Parser {
        pattern,
        at: 0,
        unicode: flags.contains(['u', 'v']),
        sets: flags.contains('v'),
        tokens: Vec::new(),
        groups: found.len(),
        captures: 0,
        reuses_names: pattern.matches('(').count() <= MAX_REUSE_GROUPS
            && names.values().any(Option::is_none),
        names,
    };
    parser.run()?;
    Ok(Regex {
        tokens: parser.tokens,
    })
}

/// The check for reused group names takes quadratic time and memory.
const MAX_REUSE_GROUPS: usize = 200;

/// The name, if any, of each capturing group in order.
fn group_names(pattern: &str) -> Vec<Option<&str>> {
    let mut names = Vec::new();
    let mut in_class = false;
    let mut chars = pattern.char_indices();
    while let Some((index, c)) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            '[' => in_class = true,
            ']' => in_class = false,
            '(' if !in_class => {
                let rest = &pattern[index + 1..];
                if !rest.starts_with('?') {
                    names.push(None);
                } else if let Some(rest) = rest.strip_prefix("?<")
                    && !rest.starts_with(['=', '!'])
                {
                    names.push(group_name(rest));
                }
            }
            _ => {}
        }
    }
    names
}

/// The group name before the next `>`. Stops at a character that no name contains, so that a pattern
/// with many unfinished names takes linear time.
fn group_name(rest: &str) -> Option<&str> {
    let end = rest.find(['>', ' ', '(', ')', '-'])?;
    (end > 0 && rest[end..].starts_with('>')).then(|| &rest[..end])
}

struct Parser<'a> {
    pattern: &'a str,
    at: usize,
    unicode: bool,
    /// The `v` flag, which nests character classes.
    sets: bool,
    tokens: Vec<Token>,
    groups: usize,
    /// The capturing groups opened so far.
    captures: usize,
    /// Whether to check that groups with the same name are in different alternatives.
    reuses_names: bool,
    /// The number of each named group, or nothing for a name of several groups.
    names: HashMap<&'a str, Option<usize>>,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<char> {
        self.pattern[self.at..].chars().next()
    }

    fn eat(&mut self, text: &str) -> bool {
        let found = self.pattern[self.at..].starts_with(text);
        if found {
            self.at += text.len();
        }
        found
    }

    fn push(&mut self, tok: Tok, start: usize) {
        self.tokens.push(Token {
            tok,
            range: start..self.at,
        });
    }

    // code-gauge-allow functionNcss -- one flat match states what each character of a pattern begins or ends
    fn run(&mut self) -> Result<(), String> {
        // For each open group: whether a quantifier may follow it, and the names that its current
        // alternative and its earlier alternatives define.
        let mut open: Vec<(bool, Names)> = Vec::new();
        let mut names = Names::default();
        let mut quantifiable = false;
        while let Some(c) = self.peek() {
            let start = self.at;
            self.at += c.len_utf8();
            let mut repeatable = true;
            match c {
                '\\' => {
                    let tok = self.escape(false)?;
                    repeatable = tok != Tok::Assertion;
                    self.push(tok, start);
                }
                '[' => self.class(start)?,
                '(' => {
                    let (look, capture) = self.open_group(&mut names)?;
                    let inner = names.nested();
                    open.push((
                        look.may_repeat(self.unicode),
                        std::mem::replace(&mut names, inner),
                    ));
                    self.push(Tok::Open { capture, look }, start);
                    repeatable = false;
                }
                ')' => {
                    let Some((after, mut outer)) = open.pop() else {
                        return Err("unmatched `)`".to_owned());
                    };
                    outer.current.extend(names.current);
                    outer.current.extend(names.earlier);
                    names = outer;
                    self.push(Tok::Close, start);
                    repeatable = after;
                }
                '|' => {
                    let current = std::mem::replace(&mut names.current, names.outer.clone());
                    names.earlier.extend(current);
                    self.push(Tok::Alternative, start);
                    repeatable = false;
                }
                '^' | '$' => {
                    self.push(Tok::Assertion, start);
                    repeatable = false;
                }
                '.' => self.push(Tok::Set, start),
                '*' | '+' | '?' | '{' if c != '{' || self.braces()? => {
                    if !quantifiable {
                        return Err(format!("nothing to repeat before `{c}`"));
                    }
                    self.eat("?");
                    self.push(Tok::Quantifier, start);
                    repeatable = false;
                }
                '{' if self.unicode => return Err("incomplete quantifier `{`".to_owned()),
                ']' | '}' if self.unicode => return Err(format!("lone `{c}`")),
                _ => self.push(
                    Tok::Char {
                        code: c as u32,
                        escaped: false,
                    },
                    start,
                ),
            }
            quantifiable = repeatable;
        }
        match open.is_empty() {
            true => Ok(()),
            false => Err("unterminated group".to_owned()),
        }
    }

    /// Reads what follows `(` and returns the number of the group if it captures.
    fn open_group(&mut self, names: &mut Names<'a>) -> Result<(Look, Option<usize>), String> {
        for (prefix, look) in [
            ("?=", Look::Ahead { negative: false }),
            ("?!", Look::Ahead { negative: true }),
            ("?<=", Look::Behind { negative: false }),
            ("?<!", Look::Behind { negative: true }),
        ] {
            if self.eat(prefix) {
                return Ok((look, None));
            }
        }
        if self.eat("?<") {
            let name = self.group_name()?;
            if self.reuses_names && !names.current.insert(name) {
                return Err(format!("group name `{name}` is repeated"));
            }
        } else if self.eat("?") {
            while self.peek().is_some_and(|c| "ims-".contains(c)) {
                self.at += 1;
            }
            let closed = self.eat(":");
            return closed
                .then_some((Look::None, None))
                .ok_or_else(|| "invalid group".to_owned());
        }
        self.captures += 1;
        Ok((Look::None, Some(self.captures)))
    }

    fn group_name(&mut self) -> Result<&'a str, String> {
        let pattern = self.pattern;
        let name = group_name(&pattern[self.at..]).ok_or("invalid group name")?;
        self.at += name.len() + 1;
        Ok(name)
    }

    /// Reads `n}`, `n,}`, or `n,m}` after `{`. Leaves the position alone if the text is no quantifier.
    fn braces(&mut self) -> Result<bool, String> {
        let rest = &self.pattern[self.at..];
        let digits = |from: usize| {
            let count = rest[from..].bytes().take_while(u8::is_ascii_digit).count();
            &rest[from..from + count]
        };
        let low = digits(0);
        let high = rest[low.len()..]
            .starts_with(',')
            .then(|| digits(low.len() + 1));
        let length = low.len() + high.map_or(0, |high| high.len() + 1);
        if low.is_empty() || !rest[length..].starts_with('}') {
            return Ok(false);
        }
        self.at += length + 1;
        let number = |text: &str| text.parse::<u64>().unwrap_or(u64::MAX);
        match high {
            Some(high) if !high.is_empty() && number(high) < number(low) => {
                Err(format!("numbers out of order in `{{{}}}`", &rest[..length]))
            }
            _ => Ok(true),
        }
    }

    // code-gauge-allow functionCognitiveComplexity -- the range checks depend on the previous class member in the same loop
    // code-gauge-allow functionNcss -- the range checks depend on the previous class member in the same loop
    fn class(&mut self, start: usize) -> Result<(), String> {
        let negated = self.eat("^");
        self.push(Tok::ClassOpen { negated }, start);
        let mut depth = 1;
        // The start of a range `a-`, once its hyphen has been read.
        let mut low: Option<Option<u32>> = None;
        let mut previous: Option<Option<u32>> = None;
        while let Some(c) = self.peek() {
            let start = self.at;
            self.at += c.len_utf8();
            let tok = match c {
                ']' => {
                    self.push(Tok::ClassClose, start);
                    depth -= 1;
                    if depth == 0 {
                        return Ok(());
                    }
                    continue;
                }
                '[' if self.sets => {
                    let negated = self.eat("^");
                    self.push(Tok::ClassOpen { negated }, start);
                    depth += 1;
                    continue;
                }
                '\\' => self.escape(true)?,
                _ => Tok::Char {
                    code: c as u32,
                    escaped: false,
                },
            };
            let code = match tok {
                Tok::Char { code, .. } => Some(code),
                _ => None,
            };
            self.push(tok, start);
            if self.sets {
                continue;
            }
            if let Some(low) = low.take() {
                match (low, code) {
                    (Some(low), Some(high)) if high < low => {
                        return Err(format!(
                            "range out of order in character class at `{}`",
                            &self.pattern[start..self.at]
                        ));
                    }
                    (None, _) | (_, None) if self.unicode => {
                        return Err("a character class range needs characters as bounds".to_owned());
                    }
                    _ => {}
                }
                previous = None;
            } else if c == '-' && previous.is_some() && self.peek() != Some(']') {
                low = previous.take();
            } else {
                previous = Some(code);
            }
        }
        Err("unterminated character class".to_owned())
    }

    /// Reads what follows a backslash.
    // code-gauge-allow functionCognitiveComplexity -- one flat match states the meaning of each escape
    // code-gauge-allow functionNcss -- one flat match states the meaning of each escape
    fn escape(&mut self, in_class: bool) -> Result<Tok, String> {
        let Some(c) = self.peek() else {
            return Err("`\\` at the end of the pattern".to_owned());
        };
        self.at += c.len_utf8();
        let character = |code| {
            Ok(Tok::Char {
                code,
                escaped: true,
            })
        };
        match c {
            'd' | 'D' | 's' | 'S' | 'w' | 'W' => Ok(Tok::Set),
            'p' | 'P' | 'q' if self.unicode => {
                let rest = &self.pattern[self.at..];
                match rest.strip_prefix('{').and_then(|rest| rest.split_once('}')) {
                    Some((name, _)) => self.at += name.len() + 2,
                    None => return Err(format!("invalid property name after `\\{c}`")),
                }
                Ok(Tok::Set)
            }
            'b' if in_class => character(8),
            'b' | 'B' if !in_class => Ok(Tok::Assertion),
            'n' => character(10),
            'r' => character(13),
            't' => character(9),
            'v' => character(11),
            'f' => character(12),
            'c' => match self.peek() {
                Some(letter) if letter.is_ascii_alphabetic() => {
                    self.at += 1;
                    character(letter as u32 % 32)
                }
                _ if self.unicode => Err("invalid control escape".to_owned()),
                _ => character('\\' as u32),
            },
            'k' if !in_class && (self.unicode || !self.names.is_empty()) => self.named_reference(),
            'x' => match self.hexadecimal(2) {
                Some(code) => character(code),
                None if self.unicode => Err("invalid escape `\\x`".to_owned()),
                None => character('x' as u32),
            },
            'u' => self.unicode_escape(),
            '0' if !self.peek().is_some_and(|c| c.is_ascii_digit()) => character(0),
            '0'..='9' => self.decimal_escape(c, in_class),
            _ if self.unicode
                && !"^$\\.*+?()[]{}|/".contains(c)
                && !(in_class && (c == '-' || self.sets && c.is_ascii_punctuation())) =>
            {
                Err(format!("invalid escape `\\{c}`"))
            }
            _ => character(c as u32),
        }
    }

    fn named_reference(&mut self) -> Result<Tok, String> {
        if !self.eat("<") {
            return Err("invalid named reference".to_owned());
        }
        let name = self.group_name()?;
        match self.names.get(name) {
            Some(&Some(group)) => Ok(Tok::BackReference { group }),
            // Whichever group took part in the match counts.
            Some(None) => Ok(Tok::Set),
            None => Err(format!("no group is named `{name}`")),
        }
    }

    fn unicode_escape(&mut self) -> Result<Tok, String> {
        let character = |code| {
            Ok(Tok::Char {
                code,
                escaped: true,
            })
        };
        if self.unicode && self.eat("{") {
            let rest = &self.pattern[self.at..];
            let digits = rest.split_once('}').map_or("", |(digits, _)| digits);
            let code = u32::from_str_radix(digits, 16)
                .ok()
                .filter(|&code| code <= 0x10_FFFF);
            let Some(code) = code else {
                return Err("invalid Unicode escape".to_owned());
            };
            self.at += digits.len() + 1;
            return character(code);
        }
        match self.hexadecimal(4) {
            Some(high @ 0xD800..=0xDBFF) if self.unicode => {
                let resume = self.at;
                if self.eat("\\u")
                    && let Some(low @ 0xDC00..=0xDFFF) = self.hexadecimal(4)
                {
                    return character(0x10000 + ((high - 0xD800) << 10) + (low - 0xDC00));
                }
                self.at = resume;
                character(high)
            }
            Some(code) => character(code),
            None if self.unicode => Err("invalid Unicode escape".to_owned()),
            None => character('u' as u32),
        }
    }

    /// Reads a back-reference or an octal escape after its first digit `c`.
    fn decimal_escape(&mut self, c: char, in_class: bool) -> Result<Tok, String> {
        let character = |code| {
            Ok(Tok::Char {
                code,
                escaped: true,
            })
        };
        let start = self.at - 1;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.at += 1;
        }
        let group = self.pattern[start..self.at]
            .parse::<usize>()
            .unwrap_or(usize::MAX);
        if c != '0' && !in_class && group <= self.groups {
            return Ok(Tok::BackReference { group });
        }
        if self.unicode {
            return Err(format!("no group `{}`", &self.pattern[start..self.at]));
        }
        // An octal escape has up to three digits.
        self.at = start + 1;
        if c > '7' {
            return character(c as u32);
        }
        let mut code = c as u32 - '0' as u32;
        while let Some(digit @ '0'..='7') = self.peek()
            && code * 8 + (digit as u32 - '0' as u32) <= 0o377
        {
            code = code * 8 + (digit as u32 - '0' as u32);
            self.at += 1;
        }
        character(code)
    }

    fn hexadecimal(&mut self, digits: usize) -> Option<u32> {
        let text = self.pattern.get(self.at..self.at + digits)?;
        let code = text
            .bytes()
            .all(|b| b.is_ascii_hexdigit())
            .then(|| u32::from_str_radix(text, 16).ok())??;
        self.at += digits;
        Some(code)
    }
}

impl Look {
    /// Whether a quantifier may follow the group.
    fn may_repeat(&self, unicode: bool) -> bool {
        match self {
            Self::None => true,
            Self::Ahead { .. } => !unicode,
            Self::Behind { .. } => false,
        }
    }
}

/// The group names around one position. Alternatives of a group may reuse a name.
#[derive(Default)]
struct Names<'a> {
    outer: BTreeSet<&'a str>,
    current: BTreeSet<&'a str>,
    earlier: BTreeSet<&'a str>,
}

impl Names<'_> {
    /// The names inside a new group, which cannot define those of an enclosing alternative again.
    fn nested(&self) -> Self {
        let outer: BTreeSet<_> = self.outer.union(&self.current).copied().collect();
        Self {
            current: outer.clone(),
            outer,
            ..Self::default()
        }
    }
}
