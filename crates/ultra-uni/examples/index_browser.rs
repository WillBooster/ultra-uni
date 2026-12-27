//! Extract DOM signatures from the TypeScript sources pinned in NOTICE.
//! Run with the same input and output directories as `index_globals`.

use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::Path,
};

use tree_sitter::{Node, Parser};

const TYPES: &[&str] = &[
    "Window",
    "WindowEventMap",
    "Document",
    "DocumentEventMap",
    "NodeListOf",
    "Comment",
    "Text",
    "HTMLElementEventMap",
    "HTMLElementTagNameMap",
    "HTMLElementDeprecatedTagNameMap",
    "KeyboardEvent",
    "MouseEvent",
    "PointerEvent",
    "Touch",
    "TouchList",
    "EventListenerOrEventListenerObject",
    "EventListener",
    "EventListenerObject",
    "EventListenerOptions",
    "AddEventListenerOptions",
    "FrameRequestCallback",
    "CanvasRenderingContext2D",
    "CanvasRenderingContext2DSettings",
    "CanvasGradient",
    "CanvasPattern",
    "CanvasImageSource",
    "HTMLOrSVGImageElement",
    "SVGImageElement",
    "ImageBitmap",
    "VideoFrame",
    "OffscreenCanvas",
    "ImageData",
    "TextMetrics",
    "Path2D",
    "DOMRect",
    "CSSStyleDeclaration",
    "ShadowRoot",
    "RenderingContext",
    "Console",
    "Location",
    "Storage",
];

const GLOBALS: &[&str] = &[
    "document",
    "location",
    "console",
    "localStorage",
    "sessionStorage",
    "Image",
    "requestAnimationFrame",
    "cancelAnimationFrame",
    "dispatchEvent",
    "reportError",
    "alert",
    "confirm",
    "prompt",
    "addEventListener",
    "removeEventListener",
];

fn main() {
    let args: Vec<_> = env::args().skip(1).collect();
    let [input, output] = args.as_slice() else {
        panic!("expected TypeScript's src/lib directory and the checker source directory")
    };
    let text = fs::read_to_string(Path::new(input).join("dom.generated.d.ts")).unwrap();
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into())
        .unwrap();
    let tree = parser.parse(&text).unwrap();
    let root = tree.root_node();
    assert!(!root.has_error(), "unable to parse DOM declarations");
    let types = select_types(root, &text);
    let mut declarations = String::from(
        "// Copyright (c) Microsoft Corporation. Licensed under Apache-2.0. See NOTICE.\n\
         // Modified by index_browser to select DOM declarations and omit documentation.\n",
    );
    let mut complete = BTreeSet::new();
    for item in root.named_children(&mut root.walk()) {
        if let Some(name) = type_name(item, &text) {
            if !types.contains(name) {
                continue;
            }
            if item.kind() == "interface_declaration" {
                complete.insert(name);
            }
        } else if !include_value(item, &text, &types) {
            continue;
        }
        write_declaration(&mut declarations, item, &text);
    }
    let directory = Path::new(output);
    fs::write(directory.join("browser.d.ts"), declarations).unwrap();
    let names = complete.into_iter().collect::<Vec<_>>().join("\n");
    fs::write(directory.join("browser-complete.txt"), names + "\n").unwrap();
}

fn select_types<'a>(root: Node, text: &'a str) -> BTreeSet<&'a str> {
    let mut inventory = BTreeMap::<_, Vec<_>>::new();
    for item in root.named_children(&mut root.walk()) {
        if let Some(name) = type_name(item, text) {
            inventory.entry(name).or_default().push(item);
        }
    }
    let mut selected = BTreeSet::new();
    let mut pending = TYPES.to_vec();
    while let Some(name) = pending.pop() {
        if !selected.insert(name) {
            continue;
        }
        for &part in &inventory[name] {
            if part.kind() == "interface_declaration" {
                dependencies(&mut pending, name, part, text);
            }
        }
    }
    selected
}

fn dependencies<'a>(pending: &mut Vec<&'a str>, name: &str, node: Node, text: &'a str) {
    for clause in node
        .named_children(&mut node.walk())
        .filter(|n| n.kind() == "extends_type_clause")
    {
        pending.extend(
            clause
                .named_children(&mut clause.walk())
                .map(|base| identifier(base, text)),
        );
    }
    if name.ends_with("EventMap") || name.ends_with("TagNameMap") {
        let body = node.child_by_field_name("body").unwrap();
        for field in body
            .named_children(&mut body.walk())
            .filter(|n| n.kind() == "property_signature")
        {
            let annotation = field.child_by_field_name("type").unwrap();
            pending.push(identifier(annotation.named_child(0).unwrap(), text));
        }
    }
}

fn type_name<'a>(item: Node, text: &'a str) -> Option<&'a str> {
    matches!(
        item.kind(),
        "interface_declaration" | "type_alias_declaration"
    )
    .then(|| &text[item.child_by_field_name("name").unwrap().byte_range()])
}

fn identifier<'a>(node: Node, text: &'a str) -> &'a str {
    let name = node.child_by_field_name("name").unwrap_or(node);
    assert_eq!(
        name.kind(),
        "type_identifier",
        "{}",
        &text[node.byte_range()]
    );
    &text[name.byte_range()]
}

fn include_value(item: Node, text: &str, types: &BTreeSet<&str>) -> bool {
    if item.kind() != "ambient_declaration" {
        return false;
    }
    let declaration = item.named_child(0).unwrap();
    let binding = match declaration.kind() {
        "variable_declaration" => declaration.named_child(0).unwrap(),
        "function_signature" => declaration,
        _ => return false,
    };
    let name = &text[binding.child_by_field_name("name").unwrap().byte_range()];
    types.contains(name) || GLOBALS.contains(&name)
}

fn write_declaration(output: &mut String, item: Node, text: &str) {
    let mut offset = item.start_byte();
    let mut stripped = String::new();
    let mut pending = vec![item];
    while let Some(node) = pending.pop() {
        if node.kind() == "comment" {
            stripped.push_str(&text[offset..node.start_byte()]);
            offset = node.end_byte();
        } else {
            let start = pending.len();
            pending.extend(node.named_children(&mut node.walk()));
            pending[start..].reverse();
        }
    }
    stripped.push_str(&text[offset..item.end_byte()]);
    for line in stripped
        .lines()
        .filter(|line| !line.trim_ascii().is_empty())
    {
        output.push_str(line);
        output.push('\n');
    }
}
