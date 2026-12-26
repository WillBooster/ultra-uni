use crate::{
    formatter::rust::{
        Layout, MAX_INDENTATION,
        lists::{ItemList, ListFormat, Tactic, Trailing, tactic_within, write},
        shape::Shape,
        text::width,
    },
    syntax::Node,
};

impl<'t> Layout<'t> {
    pub(super) fn use_declaration(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        let argument = node.field("argument")?;
        let words = self.words(node, argument.start()).join(" ");
        let line = shape.after(words.len() + 1)?.narrower(1)?;
        Some(format!("{words} {};", self.use_tree(argument, line)?))
    }

    fn use_tree(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        let has_comment = node.kind() != "use_list" && node.children().any(Node::is_extra);
        if has_comment || shape.indentation() > MAX_INDENTATION {
            return None;
        }
        let (prefix, list) = match node.kind() {
            "use_list" => (String::new(), node),
            "scoped_use_list" => {
                let path = node.field("path").map_or("", |path| self.text(path));
                let path: String = path.split_whitespace().collect();
                (path + "::", node.field("list")?)
            }
            "use_as_clause" => {
                let path: String = self.text(node.field("path")?).split_whitespace().collect();
                return Some(format!("{path} as {}", self.text(node.field("alias")?)));
            }
            _ => return Some(self.text(node).split_whitespace().collect()),
        };
        self.import_list(prefix, self.items(list)?, shape)
    }

    fn import_list(&self, prefix: String, list: ItemList<'t>, shape: Shape) -> Option<String> {
        if list.items.is_empty() && list.rest.is_empty() {
            return Some(format!("{prefix}{{}}"));
        }
        let has_nested_list = list
            .items
            .iter()
            .any(|item| matches!(item.node().kind(), "scoped_use_list" | "use_list"));
        let nested = shape.whole_line().nested().narrower(1)?;
        let entries = self.entries(&list.items, nested, |item| {
            self.use_tree(item.node(), nested)
        });
        let room = shape.width.saturating_sub(width(&prefix) + 4);
        let mut tactic = tactic_within(&entries, ",", if has_nested_list { 0 } else { room });
        if list.has_comments() {
            tactic = Tactic::Vertical;
        }
        if tactic == Tactic::Horizontal {
            let format = ListFormat::commas(tactic, Trailing::Never, nested);
            return Some(format!("{prefix}{{{}}}", write(&entries, &format)?));
        }
        if !list.has_comments() {
            tactic = Tactic::Mixed;
        }
        let mut format = ListFormat::commas(tactic, Trailing::Always, nested);
        format.splits_paths = has_nested_list;
        let mut content = write(&entries, &format)?;
        self.add_rest(&mut content, &list.rest, nested);
        Some(format!(
            "{prefix}{{{}{content}{}}}",
            nested.line_break(),
            shape.whole_line().line_break()
        ))
    }
}
