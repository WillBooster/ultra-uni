use super::{F, Issue, K, Meaning, Project, Site, Type, diagnostics::issue};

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
            let Some(intrinsics) = self.jsx_intrinsics(tag) else {
                if self.options.no_implicit_any() {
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

    fn jsx_intrinsics(&self, tag: Site) -> Option<Type<'a>> {
        let names = &self.files[tag.file].names;
        let imported = names
            .lookup("JSX", Meaning::Type)
            .and_then(|site| self.imported(site));
        let runtime = self.module(tag, "react/jsx-runtime");
        let declarations = |module, name| {
            let namespace = self.exported(module, name)?.declaration()?;
            self.export(namespace, "IntrinsicElements", true)
        };
        imported
            .and_then(|(module, name)| declarations(module, name))
            .or_else(|| declarations(runtime?, "JSX"))
            .or_else(|| {
                let factory = *names.values.get("React")?;
                let (module, name) = self.imported(factory)?;
                if matches!(name, "default" | "*") {
                    declarations(module, "JSX")
                } else {
                    None
                }
            })
            .or_else(|| {
                let namespace = names
                    .namespaces
                    .get("JSX")
                    .or_else(|| self.globals.namespaces.get("JSX"))?;
                self.export(*namespace, "IntrinsicElements", true)
            })
            .map(|target| target.infer(self))
            .or_else(|| (imported.is_some() || runtime.is_some()).then_some(Type::Opaque))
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
