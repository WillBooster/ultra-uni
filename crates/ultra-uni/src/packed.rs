//! The Wasm build compresses the tables of each grammar in place (see the `grammar-packer`
//! crate), and they are unpacked before the first parse with it. Other builds have no entries.
//! The format is a raw LZMA stream without an end marker, which is a quarter smaller than what
//! gzip, used by registries and Cloudflare Workers, makes of the same tables.

use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use tree_sitter::{Language, Parser};

mod lzma;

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
    // SAFETY: the packer took this range from the linker's symbols. Only this grammar refers to it, and
    // nothing reads the tables of a grammar before its first parse.
    let tables = unsafe { std::slice::from_raw_parts_mut(start as *mut u8, len) };
    lzma::decode_in_place(tables, packed);
    // SAFETY: the version is the first field of a grammar, and the linker keeps it in memory that
    // a module can write.
    unsafe { *(address as usize as *mut u32) &= !PACKED_VERSION };
    entry[0].store(u32::MAX, Relaxed);
}
