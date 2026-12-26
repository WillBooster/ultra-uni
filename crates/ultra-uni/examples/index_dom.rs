use std::{collections::BTreeSet, env, fs, path::Path};
use tree_sitter::{Node, Parser};

fn main() {
    let args: Vec<_> = env::args().skip(1).collect();
    let [input, output] = args.as_slice() else {
        panic!("expected a DOM declaration file and the output directory")
    };
    let text = fs::read_to_string(input).unwrap();
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into())
        .unwrap();
    let tree = parser.parse(&text).unwrap();
    let root = tree.root_node();
    assert!(!root.has_error(), "unable to parse DOM declarations");
    let mut types = BTreeSet::new();
    let mut values = BTreeSet::new();
    for item in root.named_children(&mut root.walk()) {
        collect(item, &text, &mut types, &mut values);
    }
    write(output, "values", values.iter());
    write(output, "types", types.difference(&values));
}

fn collect<'a>(
    item: Node,
    text: &'a str,
    types: &mut BTreeSet<&'a str>,
    values: &mut BTreeSet<&'a str>,
) {
    let declaration = if item.kind() == "ambient_declaration" {
        item.named_child(0).unwrap()
    } else {
        item
    };
    let name = |node: Node| &text[node.child_by_field_name("name").unwrap().byte_range()];
    match declaration.kind() {
        "interface_declaration" | "type_alias_declaration" => {
            types.insert(name(declaration));
        }
        "function_signature" | "internal_module" => {
            values.insert(name(declaration));
        }
        "variable_declaration" | "lexical_declaration" => {
            for var in declaration.named_children(&mut declaration.walk()) {
                if var.kind() == "variable_declarator" {
                    values.insert(name(var));
                }
            }
        }
        "comment" => {}
        other => panic!("unrecognized top-level declaration {other}"),
    }
}

fn write<'a>(directory: &str, group: &str, names: impl Iterator<Item = &'a &'a str>) {
    let mut data = names.copied().collect::<Vec<_>>().join("\n");
    data.push('\n');
    fs::write(Path::new(directory).join(format!("{group}.txt")), data).unwrap();
}
