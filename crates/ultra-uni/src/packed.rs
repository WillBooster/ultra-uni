//! The Wasm build compresses the tables of each grammar in place (see the `grammar-packer`
//! crate), and they are unpacked before the first parse with it. Other builds have no entries.
//! The format is a raw LZMA stream without an end marker, which is a quarter smaller than what
//! gzip, used by registries and Cloudflare Workers, makes of the same tables.

use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use tree_sitter::{Language, Parser};

/// The address of the grammar, and the start, the packed length, and the length of its tables.
type Entry = [AtomicU32; 4];

/// `grammar-packer` overwrites the entries. The initial value keeps them out of `.bss`, which has
/// no bytes in the module.
#[unsafe(no_mangle)]
static PACKED_GRAMMARS: [Entry; 32] = [const { [const { AtomicU32::new(u32::MAX) }; 4] }; 32];

/// `grammar-packer` sets this bit in the ABI version of a grammar with packed tables, because a
/// parser that reads them may never return. `Parser::set_language` alone fails with that version.
const PACKED_VERSION: u32 = 1 << 31;

pub fn set_language(parser: &mut Parser, grammar: &Language) -> Result<(), String> {
    unpack(grammar);
    parser
        .set_language(grammar)
        .map_err(|error| error.to_string())
}

fn unpack(grammar: &Language) {
    let address = grammar.clone().into_raw() as usize as u32;
    let Some(entry) = PACKED_GRAMMARS
        .iter()
        .find(|entry| entry[0].load(Relaxed) == address)
    else {
        return;
    };
    let [start, packed, len] = [1, 2, 3].map(|field| entry[field].load(Relaxed) as usize);
    // SAFETY: the packer took this range from the linker map. Only this grammar refers to it, and
    // nothing reads the tables of a grammar before its first parse.
    let tables = unsafe { std::slice::from_raw_parts_mut(start as *mut u8, len) };
    let input = tables[..packed].to_vec();
    decode(&input, tables);
    // SAFETY: the version is the first field of a grammar, and the linker keeps it in memory that
    // a module can write.
    unsafe { *(address as usize as *mut u32) &= !PACKED_VERSION };
    entry[0].store(u32::MAX, Relaxed);
}

// The parameters `lc=0`, `lp=1`, and `pb=1` suit tables of 16-bit words.
const STATES: usize = 12;
const POSITIONS: usize = 2;
const LITERAL: usize = 0x300;
const MATCH_MIN: usize = 2;
const TOP: u32 = 1 << 24;

struct Lengths {
    choice: [u16; 2],
    low: [[u16; 8]; POSITIONS],
    mid: [[u16; 8]; POSITIONS],
    high: [u16; 256],
}

impl Lengths {
    const NEW: Self = Self {
        choice: [HALF; 2],
        low: [[HALF; 8]; POSITIONS],
        mid: [[HALF; 8]; POSITIONS],
        high: [HALF; 256],
    };

    fn read(&mut self, input: &mut Input, position: usize) -> usize {
        if input.bit(&mut self.choice[0]) == 0 {
            input.tree(&mut self.low[position])
        } else if input.bit(&mut self.choice[1]) == 0 {
            8 + input.tree(&mut self.mid[position])
        } else {
            16 + input.tree(&mut self.high)
        }
    }
}

/// An adaptive probability of a zero bit in 11-bit precision.
const HALF: u16 = 1 << 10;

struct Input<'a> {
    bytes: std::slice::Iter<'a, u8>,
    range: u32,
    code: u32,
}

impl Input<'_> {
    fn normalize(&mut self) {
        if self.range < TOP {
            self.range <<= 8;
            let byte = self.bytes.next().copied().unwrap_or(0);
            self.code = self.code << 8 | u32::from(byte);
        }
    }

    #[inline(always)]
    fn bit(&mut self, zero: &mut u16) -> usize {
        self.normalize();
        let bound = (self.range >> 11) * u32::from(*zero);
        if self.code < bound {
            self.range = bound;
            *zero += ((1 << 11) - *zero) >> 5;
            0
        } else {
            self.range -= bound;
            self.code -= bound;
            *zero -= *zero >> 5;
            1
        }
    }

    fn direct(&mut self, bits: u32) -> usize {
        (0..bits).fold(0, |value, _| {
            self.normalize();
            self.range >>= 1;
            let bit = self.code >= self.range;
            if bit {
                self.code -= self.range;
            }
            value << 1 | usize::from(bit)
        })
    }

    fn tree(&mut self, tree: &mut [u16]) -> usize {
        let mut node = 1;
        while node < tree.len() {
            node = node << 1 | self.bit(&mut tree[node]);
        }
        node - tree.len()
    }

    fn reverse_tree(&mut self, tree: &mut [u16], bits: usize) -> usize {
        let mut node = 1;
        let mut value = 0;
        for i in 0..bits {
            let bit = self.bit(&mut tree[node]);
            node = node << 1 | bit;
            value |= bit << i;
        }
        value
    }
}

fn decode(packed: &[u8], output: &mut [u8]) {
    let mut is_match = [[HALF; POSITIONS]; STATES];
    let mut is_repeat = [HALF; STATES];
    let mut is_older = [[HALF; STATES]; 3];
    let mut is_long = [[HALF; POSITIONS]; STATES];
    let mut slots = [[HALF; 64]; 4];
    let mut special = [HALF; 128];
    let mut align = [HALF; 16];
    let mut lengths = Lengths::NEW;
    let mut repeat_lengths = Lengths::NEW;
    let mut literals = [[HALF; LITERAL]; 2];
    // The first byte is always zero.
    let (code, rest) = packed[1..].split_at(4);
    let mut input = Input {
        bytes: rest.iter(),
        range: u32::MAX,
        code: code
            .iter()
            .fold(0, |code, &byte| code << 8 | u32::from(byte)),
    };
    let mut distances = [1usize; 4];
    let mut state = 0;
    let mut at = 0;
    while at < output.len() {
        let position = at % POSITIONS;
        if input.bit(&mut is_match[state][position]) == 0 {
            let literal = &mut literals[position];
            let mut symbol = 1;
            if state >= 7 {
                let mut matched = usize::from(output[at - distances[0]]);
                while symbol < 0x100 {
                    matched <<= 1;
                    let expected = matched & 0x100;
                    let bit = input.bit(&mut literal[0x100 + expected + symbol]);
                    symbol = symbol << 1 | bit;
                    if expected >> 8 != bit {
                        break;
                    }
                }
            }
            while symbol < 0x100 {
                symbol = symbol << 1 | input.bit(&mut literal[symbol]);
            }
            output[at] = symbol as u8;
            at += 1;
            state = match state {
                0..4 => 0,
                4..10 => state - 3,
                _ => state - 6,
            };
            continue;
        }
        let after_literal = state < 7;
        let length = if input.bit(&mut is_repeat[state]) == 0 {
            let length = lengths.read(&mut input, position);
            distances.rotate_right(1);
            distances[0] = 1 + distance(
                &mut input,
                &mut slots[length.min(3)],
                &mut special,
                &mut align,
            );
            state = if after_literal { 7 } else { 10 };
            length
        } else {
            let mut older = 0;
            if input.bit(&mut is_older[0][state]) == 0 {
                if input.bit(&mut is_long[state][position]) == 0 {
                    output[at] = output[at - distances[0]];
                    at += 1;
                    state = if after_literal { 9 } else { 11 };
                    continue;
                }
            } else {
                older = 1;
                while older < 3 && input.bit(&mut is_older[older][state]) == 1 {
                    older += 1;
                }
            }
            distances[..=older].rotate_right(1);
            state = if after_literal { 8 } else { 11 };
            repeat_lengths.read(&mut input, position)
        } + MATCH_MIN;
        for _ in 0..length {
            output[at] = output[at - distances[0]];
            at += 1;
        }
    }
}

fn distance(
    input: &mut Input,
    slots: &mut [u16; 64],
    special: &mut [u16; 128],
    align: &mut [u16; 16],
) -> usize {
    let slot = input.tree(slots);
    if slot < 4 {
        return slot;
    }
    let bits = slot / 2 - 1;
    let base = (2 | slot & 1) << bits;
    if slot < 14 {
        return base + input.reverse_tree(&mut special[base - slot..], bits);
    }
    base + (input.direct(bits as u32 - 4) << 4) + input.reverse_tree(align, 4)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use lzma_rust2::{LzmaOptions, LzmaWriter};

    #[test]
    fn decodes_what_the_packer_writes() {
        // Text has matches at many distances, and the numbers have literals after matches.
        let text = include_bytes!("lib.rs");
        let numbers = (0..40_000u32).flat_map(|i| (i * i / 7 % 5003).to_le_bytes());
        let bytes: Vec<u8> = text
            .iter()
            .copied()
            .chain(numbers)
            .chain([7; 999])
            .collect();
        let mut options = LzmaOptions::with_preset(9);
        (options.lc, options.lp, options.pb) = (0, 1, 1);
        let mut writer = LzmaWriter::new_no_header(Vec::new(), &options, false).unwrap();
        writer.write_all(&bytes).unwrap();
        let packed = writer.finish().unwrap();
        let mut output = vec![0; bytes.len()];
        super::decode(&packed, &mut output);
        assert!(output == bytes);
    }
}
