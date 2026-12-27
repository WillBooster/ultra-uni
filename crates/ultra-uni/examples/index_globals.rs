use std::{collections::BTreeSet, env, fs, path::Path};
use tree_sitter::{Node, Parser};

#[derive(Default)]
struct Inventory {
    types: BTreeSet<String>,
    values: BTreeSet<String>,
}

fn main() {
    let args: Vec<_> = env::args().skip(1).collect();
    let [input, output] = args.as_slice() else {
        panic!("expected TypeScript's src/lib directory and the checker source directory")
    };
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into())
        .unwrap();
    let mut standard = Inventory::default();
    for entry in fs::read_dir(input).unwrap() {
        let file = entry.unwrap();
        let name = file.file_name();
        let name = name.to_str().unwrap();
        if name.ends_with(".d.ts") && (name.starts_with("es") || name.starts_with("decorators")) {
            standard.index(&mut parser, &file.path());
        }
    }
    let mut dom = Inventory::default();
    dom.index(&mut parser, &Path::new(input).join("dom.generated.d.ts"));
    standard.write(&Path::new(output).join("ecmascript"));
    dom.write(&Path::new(output).join("dom"));
}

impl Inventory {
    fn index(&mut self, parser: &mut Parser, path: &Path) {
        let text = fs::read_to_string(path).unwrap();
        let tree = parser.parse(&text).unwrap();
        let root = tree.root_node();
        assert!(!root.has_error(), "unable to parse {}", path.display());
        let module = root
            .named_children(&mut root.walk())
            .any(|item| matches!(item.kind(), "import_statement" | "export_statement"));
        for item in root.named_children(&mut root.walk()) {
            if item.kind() == "ambient_declaration"
                && item.child(1).is_some_and(|token| token.kind() == "global")
            {
                let body = item.named_child(0).unwrap();
                for global in body.named_children(&mut body.walk()) {
                    self.collect(global, &text);
                }
            } else if !module {
                self.collect(item, &text);
            }
        }
    }

    fn collect(&mut self, item: Node, text: &str) {
        let declaration = if item.kind() == "ambient_declaration" {
            item.named_child(0).unwrap()
        } else {
            item
        };
        let name =
            |node: Node| text[node.child_by_field_name("name").unwrap().byte_range()].to_owned();
        match declaration.kind() {
            "interface_declaration" | "type_alias_declaration" => {
                self.types.insert(name(declaration));
            }
            "function_signature" | "internal_module" => {
                self.values.insert(name(declaration));
            }
            "variable_declaration" | "lexical_declaration" => {
                for var in declaration.named_children(&mut declaration.walk()) {
                    if var.kind() == "variable_declarator" {
                        self.values.insert(name(var));
                    }
                }
            }
            "comment" => {}
            other => panic!("unrecognized declaration {other}"),
        }
    }

    fn write(&self, directory: &Path) {
        assert!(!self.types.is_empty() && !self.values.is_empty());
        fs::create_dir_all(directory).unwrap();
        write(directory, "values", self.values.iter());
        write(directory, "types", self.types.difference(&self.values));
    }
}

fn write<'a>(directory: &Path, group: &str, names: impl Iterator<Item = &'a String>) {
    let mut data = names.map(String::as_str).collect::<Vec<_>>().join("\n");
    data.push('\n');
    fs::write(directory.join(format!("{group}.txt")), data).unwrap();
}
