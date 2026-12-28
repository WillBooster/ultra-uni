//! Compresses the tables of each grammar in a linked module. `packed.rs` of `ultra-uni` unpacks
//! them in place: the end of the memory of the tables holds the compressed bytes until then, and
//! the module has no bytes for the rest, so the memory layout stays the same.
use std::{convert::Infallible, env, fs, io::Write, ops::Range};

use lzma_rust2::{LzmaOptions, LzmaWriter};
use wasm_encoder::{
    DataSection, Module,
    reencode::{Error, Reencode},
};
use wasmparser::{
    CustomSectionReader, DataKind, DataSectionReader, KnownCustom, Linking, Operator, Parser,
    Payload, SymbolInfo,
};

#[path = "../../ultra-uni/src/packed/lzma.rs"]
mod lzma;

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
    let [input, output] = [1, 2].map(|i| env::args_os().nth(i).expect("two paths"));
    let input = fs::read(input).unwrap();
    let mut segments = read_segments(&input);
    let (entries, tables) = find_tables(&read_symbols(&input, &segments));
    let mut words = Vec::new();
    for Tables { grammar, memory } in tables {
        if memory.len() < MIN_LEN {
            continue;
        }
        let Some(packed) = pack(bytes_at(&mut segments, memory.clone())) else {
            eprintln!("The tables of the grammar at {grammar} stay unpacked");
            continue;
        };
        words.extend([
            grammar,
            memory.start as u32,
            packed.len() as u32,
            memory.len() as u32,
        ]);
        let start = memory.end - packed.len();
        cut(&mut segments, memory.start..start);
        bytes_at(&mut segments, start..memory.end).copy_from_slice(&packed);
        // The version is the first field of a grammar.
        let version = bytes_at(&mut segments, grammar as usize..grammar as usize + 4);
        let marked = u32::from_le_bytes(version.try_into().unwrap()) | PACKED_VERSION;
        version.copy_from_slice(&marked.to_le_bytes());
    }
    assert!(!words.is_empty(), "no grammars in the module");
    assert!(words.len() <= 4 * MAX_ENTRIES, "too many grammars");
    let words: Vec<u8> = words.into_iter().flat_map(u32::to_le_bytes).collect();
    bytes_at(&mut segments, entries..entries + words.len()).copy_from_slice(&words);

    let mut module = Module::new();
    Packer { segments }
        .parse_core_module(&mut module, Parser::new(0), &input)
        .unwrap();
    fs::write(output, module.finish()).unwrap();
}

/// The memory of each named datum in the order of the addresses. A module has these symbols if it is
/// linked with `--emit-relocs`.
fn read_symbols<'a>(module: &'a [u8], segments: &[Segment]) -> Vec<(&'a str, Range<usize>)> {
    let mut symbols = Vec::new();
    for payload in Parser::new(0).parse_all(module) {
        let Payload::CustomSection(section) = payload.unwrap() else {
            continue;
        };
        let KnownCustom::Linking(linking) = section.as_known() else {
            continue;
        };
        for subsection in linking {
            let Linking::SymbolTable(table) = subsection.unwrap() else {
                continue;
            };
            for symbol in table {
                let SymbolInfo::Data {
                    name,
                    symbol: Some(datum),
                    ..
                } = symbol.unwrap()
                else {
                    continue;
                };
                // Symbols of discarded data and of the linker itself have no segment.
                if let Some(segment) = segments.get(datum.index as usize) {
                    let start = segment.start + datum.offset as usize;
                    symbols.push((name, start..start + datum.size as usize));
                }
            }
        }
    }
    symbols.sort_by_key(|(_, memory)| memory.start);
    symbols
}

/// The address of `PACKED_GRAMMARS` and the tables of each grammar, which the linker places
/// together after the grammar itself.
fn find_tables(symbols: &[(&str, Range<usize>)]) -> (usize, Vec<Tables>) {
    let (_, entries) = (symbols.iter())
        .find(|(name, _)| *name == "PACKED_GRAMMARS")
        .expect("the symbol PACKED_GRAMMARS");
    let tables = (symbols.iter().enumerate())
        .filter(|(_, (name, _))| name.starts_with("tree_sitter_") && name.ends_with(".language"))
        .filter_map(|(index, (_, grammar))| {
            let mut tables = (symbols[index + 1..].iter())
                .map_while(|(name, memory)| name.starts_with("ts_").then_some(memory));
            let first = tables.next()?;
            Some(Tables {
                grammar: grammar.start as u32,
                memory: first.start..tables.last().unwrap_or(first).end,
            })
        })
        .collect();
    (entries.start, tables)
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

/// The stream of `bytes`, if it can be unpacked from the end of their memory.
fn pack(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut options = LzmaOptions::with_preset(9);
    (options.lc, options.lp, options.pb) = (0, 1, 1);
    // The encoder allocates several times this size.
    options.dict_size = bytes.len().next_power_of_two() as u32;
    let mut writer = LzmaWriter::new_no_header(Vec::new(), &options, false).unwrap();
    writer.write_all(bytes).unwrap();
    let packed = writer.finish().unwrap();
    let mut memory = vec![0; bytes.len().checked_sub(packed.len())?];
    memory.extend(&packed);
    lzma::decode_in_place(&mut memory, packed.len());
    (memory == bytes).then_some(packed)
}

impl Reencode for Packer {
    type Error = Infallible;

    fn parse_custom_section(
        &mut self,
        module: &mut Module,
        section: CustomSectionReader<'_>,
    ) -> Result<(), Error<Self::Error>> {
        // These describe the module as it was linked.
        if section.name() == "linking" || section.name().starts_with("reloc.") {
            return Ok(());
        }
        wasm_encoder::reencode::utils::parse_custom_section(self, module, section)
    }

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
