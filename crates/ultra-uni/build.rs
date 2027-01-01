// Lexer patterns ported from code-gauge (Apache-2.0). See src/preprocessor/lexical.rs.
// Precompiling them keeps the regex compiler and unused Unicode tables out of Wasm.
use regex_automata::dfa::{StartKind, dense, regex::Regex, sparse};
use std::{env, fs, path::Path};

const UNIVERSAL: &str =
    r"\\(?:u[0-9a-fA-F]{4}|U[0-9a-fA-F]{8}|u\{[0-9a-fA-F]+\}|N\{[A-Za-z0-9\x20-]+\})";

fn main() {
    #[cfg(feature = "native")]
    napi_build::setup();
    println!("cargo:rerun-if-changed=build.rs");
    let token = r#"(?xs)\A(?: //[^\n]* | /\* .*? (?: \*/ | \z ) | "(?: \\. | [^"\\\n] )* "? | (?:u8|u|U|L)? '(?: \\. | [^'\\\n] )* '? | :: | && | \|\| | == | != | >= | <= | << | >> | %:%: | %: | \#\# | [0-9][\p{XID_Continue}'.]* | (?:[_\p{XID_Start}]|@ucn)(?:\p{XID_Continue}|@ucn)* | [\x20\t\r\x0B\x0C]+ | . )"#.replace("@ucn", UNIVERSAL);
    prefix("identifier", r"\A[_\p{XID_Start}]\p{XID_Continue}*\z");
    prefix("token", &token);
    search("splice", r"\\(?:\r\n?|\n\r?)");
    search("escape", UNIVERSAL);
}

fn prefix(name: &str, pattern: &str) {
    let mut config = dense::DFA::config()
        .minimize(true)
        .start_kind(StartKind::Anchored);
    let full = dense::Builder::new()
        .configure(config.clone())
        .build(pattern)
        .unwrap();
    write_sparse(name, &full.to_sparse().unwrap());

    // A dense table for the full token pattern exceeds 1 MiB. Keep only
    // ASCII transitions in the fast table and retry the same pattern on quit.
    for byte in 128..=255 {
        config = config.quit(byte, true);
    }
    let fast = dense::Builder::new()
        .configure(config)
        .build(pattern)
        .unwrap();
    let (bytes, padding) = if big_endian() {
        fast.to_bytes_big_endian()
    } else {
        fast.to_bytes_little_endian()
    };
    write(&format!("{name}-ascii"), &bytes[padding..]);
}

fn search(name: &str, pattern: &str) {
    let regex = Regex::new_sparse(pattern).unwrap();
    write_sparse(name, regex.forward());
    write_sparse(&format!("{name}-rev"), regex.reverse());
}

fn write_sparse(name: &str, dfa: &sparse::DFA<Vec<u8>>) {
    let bytes = if big_endian() {
        dfa.to_bytes_big_endian()
    } else {
        dfa.to_bytes_little_endian()
    };
    write(name, &bytes);
}

fn big_endian() -> bool {
    env::var("CARGO_CFG_TARGET_ENDIAN").unwrap() == "big"
}

fn write(name: &str, bytes: &[u8]) {
    let out = env::var_os("OUT_DIR").unwrap();
    fs::write(Path::new(&out).join(name), bytes).unwrap();
}
