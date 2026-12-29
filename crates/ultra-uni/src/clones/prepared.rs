use super::units::{Class, CloneSource, Token};
use crate::Position;

const VERSION: u32 = 1;

impl CloneSource {
    pub(crate) fn encode(&self) -> Vec<u32> {
        let mut words = Vec::with_capacity(2 + self.units.len() * 6 + self.tokens.len() * 4);
        words.extend([VERSION, self.units.len() as u32]);
        for unit in &self.units {
            words.extend([
                unit.start.line,
                unit.start.column,
                unit.end.line,
                unit.end.column,
                unit.list,
                unit.tokens.len() as u32,
            ]);
            for index in unit.tokens.clone() {
                let token = &self.tokens[index as usize];
                let class = match token.class {
                    Class::Fixed => 1,
                    Class::Name => 2,
                    Class::Literal if token.jsx_text => 4,
                    Class::Literal => 3,
                };
                words.extend([
                    class,
                    token.text as u32,
                    (token.text >> 32) as u32,
                    token.lines.0,
                ]);
                // Zero cannot start a token or a unit. Charging a word per extra line
                // prevents a corrupt packet from expanding into billions of line numbers.
                words.extend(std::iter::repeat_n(
                    0,
                    (token.lines.1 - token.lines.0) as usize,
                ));
            }
        }
        words
    }

    pub(crate) fn decode(words: &[u32]) -> Option<Self> {
        let mut words = words;
        let [VERSION, units] = take(&mut words)? else {
            return None;
        };
        let mut builder = super::units::Builder::default();
        for _ in 0..units {
            let [line, column, end_line, end_column, list, count] = take(&mut words)?;
            let start = Position { line, column };
            let end = Position {
                line: end_line,
                column: end_column,
            };
            if line == 0 || column == 0 || end_column == 0 || end < start {
                return None;
            }
            let offset = builder.source.tokens.len();
            for _ in 0..count {
                builder.source.tokens.push(decode_token(&mut words)?);
            }
            builder.add(start, end, list as usize, offset);
        }
        words.is_empty().then(|| builder.finish())
    }
}

fn decode_token(words: &mut &[u32]) -> Option<Token> {
    let [tag, low, high, first] = take(words)?;
    if first == 0 {
        return None;
    }
    let class = match tag {
        1 => Class::Fixed,
        2 => Class::Name,
        3 | 4 => Class::Literal,
        _ => return None,
    };
    let mut last = first;
    while let [0, rest @ ..] = *words {
        last = last.checked_add(1)?;
        *words = rest;
    }
    Some(Token {
        class,
        jsx_text: tag == 4,
        text: u64::from(low) | (u64::from(high) << 32),
        lines: (first, last),
    })
}

fn take<const N: usize>(words: &mut &[u32]) -> Option<[u32; N]> {
    let (chunk, rest) = words.split_first_chunk()?;
    *words = rest;
    Some(*chunk)
}
