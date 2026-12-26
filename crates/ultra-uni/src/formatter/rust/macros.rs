use super::{Layout, shape::Shape};
use crate::syntax::Node;

impl<'t> Layout<'t> {
    /// Preserve the tokens inside a macro, whose grammar belongs to the macro.
    pub fn opaque_macro(&self, node: Node<'t>, shape: Shape) -> String {
        self.brace_macro(node, shape)
            .unwrap_or_else(|| self.verbatim(&[node], shape.indentation()))
    }

    /// `name! { ... }`, whose content stays as written.
    pub fn brace_macro(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        if node.kind() != "macro_invocation" || node.children().any(Node::is_extra) {
            return None;
        }
        let arguments = node.children().last()?;
        if arguments.first_child()?.kind() != "{" {
            return None;
        }
        let name: String = self.text(node.field("macro")?).split_whitespace().collect();
        let content = self.verbatim(&[arguments], shape.indentation());
        Some(format!("{name}! {content}"))
    }
}
