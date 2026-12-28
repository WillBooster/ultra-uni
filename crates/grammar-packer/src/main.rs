//! Compresses the tables of each grammar in a linked module. `packed.rs` of `ultra-uni` unpacks
//! them in place: the start of the memory of the tables holds the compressed bytes until then, and
//! the module has no bytes for the rest, so the memory layout stays the same.
use std::{convert::Infallible, env, fs, io::Write, ops::Range};

use lzma_rust2::{LzmaOptions, LzmaWriter};
use wasm_encoder::{
    DataSection, Module,
    reencode::{Error, Reencode},
};
use wasmparser::{DataKind, DataSectionReader, Operator, Parser, Payload};

/// Smaller tables are not worth the time to unpack them.
const MIN_LEN: usize = 4096;
/// The entry is four 32-bit words, and `packed.rs` has room for this many.
const MAX_ENTRIES: usize = 32;
/// `PACKED_VERSION` of `packed.rs`.
const PACKED_VERSION: u32 = 1 << 31;

struct Tables {
    grammar: u32,
    memory: Range<usize>,
}

struct Segment {
    start: usize,
    bytes: Vec<u8>,
}

struct Packer {
    segments: Vec<Segment>,
}

fn main() {
    let [input, map, output] = [1, 2, 3].map(|i| env::args_os().nth(i).expect("three paths"));
    let input = fs::read(input).unwrap();
    let (entries, tables) = read_map(&fs::read_to_string(map).unwrap());
    let mut segments = read_segments(&input);
    let mut words = Vec::new();
    for Tables { grammar, memory } in tables {
        if memory.len() < MIN_LEN {
            continue;
        }
        let packed = pack(bytes_at(&mut segments, memory.clone()));
        words.extend([
            grammar,
            memory.start as u32,
            packed.len() as u32,
            memory.len() as u32,
        ]);
        cut(&mut segments, memory.start + packed.len()..memory.end);
        let start = memory.start;
        bytes_at(&mut segments, start..start + packed.len()).copy_from_slice(&packed);
        // The version is the first field of a grammar.
        let version = bytes_at(&mut segments, grammar as usize..grammar as usize + 4);
        let marked = u32::from_le_bytes(version.try_into().unwrap()) | PACKED_VERSION;
        version.copy_from_slice(&marked.to_le_bytes());
    }
    assert!(!words.is_empty(), "no grammars in the linker map");
    assert!(words.len() <= 4 * MAX_ENTRIES, "too many grammars");
    let words: Vec<u8> = words.into_iter().flat_map(u32::to_le_bytes).collect();
    bytes_at(&mut segments, entries..entries + words.len()).copy_from_slice(&words);

    let mut module = Module::new();
    Packer { segments }
        .parse_core_module(&mut module, Parser::new(0), &input)
        .unwrap();
    fs::write(output, module.finish()).unwrap();
}

/// The address of `PACKED_GRAMMARS` and the tables of each grammar, which the linker places
/// together after the grammar itself. Lines have an address, an offset, and a size in hexadecimal,
/// and then `path:(section)` or a symbol.
fn read_map(map: &str) -> (usize, Vec<Tables>) {
    let mut entries = None;
    let mut tables: Vec<(&str, Tables)> = Vec::new();
    for line in map.lines() {
        let mut name = line;
        let [address, _, size] = [(); 3].map(|()| {
            let (field, rest) = name.trim_start().split_once(' ').unwrap_or_default();
            name = rest.trim_start();
            field
        });
        let (Ok(address), Ok(size)) = (
            usize::from_str_radix(address, 16),
            usize::from_str_radix(size, 16),
        ) else {
            continue;
        };
        if name == "PACKED_GRAMMARS" {
            entries = Some(address);
        }
        let Some((object, section)) = name.split_once(":(.rodata.") else {
            continue;
        };
        if section.starts_with("tree_sitter_") && section.ends_with(".language)") {
            let end = address + size;
            let grammar = address as u32;
            let memory = end..end;
            tables.push((object, Tables { grammar, memory }));
        } else if section.starts_with("ts_")
            && let Some((_, tables)) = tables.last_mut().filter(|(last, _)| *last == object)
        {
            if tables.memory.is_empty() {
                tables.memory.start = address;
            }
            assert!(address >= tables.memory.start, "tables are in order");
            tables.memory.end = address + size;
        }
    }
    let tables = tables.into_iter().map(|(_, tables)| tables).collect();
    (entries.expect("PACKED_GRAMMARS in the linker map"), tables)
}

fn read_segments(module: &[u8]) -> Vec<Segment> {
    let mut segments = Vec::new();
    for payload in Parser::new(0).parse_all(module) {
        let Payload::DataSection(section) = payload.unwrap() else {
            continue;
        };
        for data in section {
            let data = data.unwrap();
            let DataKind::Active { offset_expr, .. } = data.kind else {
                panic!("a passive data segment");
            };
            let Operator::I32Const { value } = offset_expr.get_operators_reader().read().unwrap()
            else {
                panic!("a data segment without a constant address");
            };
            segments.push(Segment {
                start: value as usize,
                bytes: data.data.to_vec(),
            });
        }
    }
    segments
}

fn bytes_at(segments: &mut [Segment], memory: Range<usize>) -> &mut [u8] {
    let segment = segments
        .iter_mut()
        .rfind(|segment| segment.start <= memory.start)
        .expect("the memory is in a segment");
    let start = memory.start - segment.start;
    &mut segment.bytes[start..start + memory.len()]
}

/// Removes the bytes of `memory`, which is in one segment.
fn cut(segments: &mut Vec<Segment>, memory: Range<usize>) {
    let index = segments
        .iter()
        .rposition(|segment| segment.start <= memory.start)
        .expect("the memory is in a segment");
    let segment = &mut segments[index];
    let bytes = segment.bytes.split_off(memory.end - segment.start);
    segment.bytes.truncate(memory.start - segment.start);
    let start = memory.end;
    segments.insert(index + 1, Segment { start, bytes });
}

fn pack(bytes: &[u8]) -> Vec<u8> {
    let mut options = LzmaOptions::with_preset(9);
    (options.lc, options.lp, options.pb) = (0, 1, 1);
    // The encoder allocates several times this size.
    options.dict_size = bytes.len().next_power_of_two() as u32;
    let mut writer = LzmaWriter::new_no_header(Vec::new(), &options, false).unwrap();
    writer.write_all(bytes).unwrap();
    writer.finish().unwrap()
}

impl Reencode for Packer {
    type Error = Infallible;

    fn data_count(&mut self, _count: u32) -> Result<u32, Error<Self::Error>> {
        Ok(self.segments.len() as u32)
    }

    fn parse_data_section(
        &mut self,
        data: &mut DataSection,
        _section: DataSectionReader<'_>,
    ) -> Result<(), Error<Self::Error>> {
        for segment in &self.segments {
            let address = wasm_encoder::ConstExpr::i32_const(segment.start as i32);
            data.active(0, &address, segment.bytes.iter().copied());
        }
        Ok(())
    }
}
