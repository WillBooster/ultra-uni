//! Formats the files under the first argument that have a formatter, writes the results to the
//! second one, which must not exist yet, and prints a tab-separated line for each problem.

use std::{env, fs, path::Path, time::Instant};

use ultra_uni::{detect_language, formatter};

const SLOW_MILLISECONDS: u128 = 1000;

fn main() {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let [input, output] = &arguments[..] else {
        panic!("expected an input and an output directory");
    };
    let mut files = Vec::new();
    let mut directories = vec![Path::new(input).to_path_buf()];
    while let Some(directory) = directories.pop() {
        for entry in fs::read_dir(directory).expect("the directory is readable") {
            let entry = entry.expect("the entry is readable");
            let kind = entry.file_type().expect("the entry has a type");
            if kind.is_dir() {
                directories.push(entry.path());
            } else if kind.is_file() {
                files.push(entry.path());
            }
        }
    }
    fs::create_dir(output).expect("the output directory is new");
    for file in files {
        format_file(&file, Path::new(input), Path::new(output));
    }
}

fn format_file(path: &Path, input: &Path, output: &Path) {
    let relative = path.strip_prefix(input).expect("the file is in the input");
    let name = relative.display();
    let Some(language) = detect_language(&name.to_string()) else {
        return;
    };
    // Files in other encodings are not source code to these formatters.
    let Ok(source) = fs::read_to_string(path) else {
        return;
    };
    let start = Instant::now();
    let Some(result) = formatter::format(&language, &source, None) else {
        return;
    };
    let elapsed = start.elapsed().as_millis();
    if elapsed > SLOW_MILLISECONDS {
        println!("slow\t{name}\t{elapsed} ms");
    }
    let formatted = match result {
        Ok(formatted) => formatted,
        Err(rejection) => {
            println!("rejected\t{name}\t{rejection:?}");
            return;
        }
    };
    if formatter::format(&language, &formatted, None) != Some(Ok(formatted.clone())) {
        println!("unstable\t{name}\tformatting the output changes it");
    }
    let target = output.join(relative);
    fs::create_dir_all(target.parent().expect("the file has a directory"))
        .expect("the output directory is writable");
    fs::write(target, formatted).expect("the output is writable");
}
