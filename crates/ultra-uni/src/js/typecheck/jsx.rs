use super::{F, Issue, K, Project, Site, Type, diagnostics::issue};

impl<'a> Project<'a> {
    pub(super) fn check_jsx(&self, tag: Site, issues: &mut Vec<Issue>) {
        let ast = self.ast(tag);
        let close = ast.kind(tag.id) == K::JsxClosing;
        if !self.options.jsx && !close {
            issues.push(issue(
                ast,
                tag.id,
                17004,
                "Cannot use JSX when JSX support is disabled.".into(),
            ));
        }
        let Some(name) = self.field(tag, F::Name) else {
            return;
        };
        let text = self.text(name);
        let props = if text.starts_with(|c: char| c.is_ascii_lowercase()) || text.contains('-') {
            let Some(intrinsics) = self.jsx_intrinsics() else {
                if self.options.strict {
                    issues.push(issue(
                        ast,
                        tag.id,
                        7026,
                        "JSX element has no type because JSX.IntrinsicElements is unavailable."
                            .into(),
                    ));
                }
                return;
            };
            self.property(&intrinsics, text)
        } else if let Type::Function(component) = self.infer(name) {
            self.parameters(component).first().map(|&p| self.infer(p))
        } else {
            None
        };
        if !close && let Some(props) = props {
            for attr in ast
                .children(tag.id)
                .filter(|&id| ast.kind(id) == K::JsxAttribute)
            {
                issues.extend(self.jsx_attribute(tag.at(attr), &props));
            }
        }
    }

    fn jsx_intrinsics(&self) -> Option<Type<'a>> {
        let namespace = self.globals.namespaces.get("JSX")?;
        Some(self.exported(*namespace, "IntrinsicElements")?.infer(self))
    }

    fn jsx_attribute(&self, attr: Site, props: &Type<'a>) -> Option<Issue> {
        let ast = self.ast(attr);
        let key = ast.first(attr.id)?;
        let name = ast.text(key);
        let target = self.property(props, name)?;
        let value = ast.children(attr.id).nth(1);
        if let Some(id) = value {
            let id = if ast.kind(id) == K::JsxExpression {
                ast.first(id)?
            } else {
                id
            };
            return self.assignment(attr.at(id), &target, key);
        }
        (!self.compatible(&Type::Literal("boolean", "true"), &target)).then(|| {
            issue(
                ast,
                key,
                2322,
                format!("Property '{name}' does not accept true."),
            )
        })
    }
}
