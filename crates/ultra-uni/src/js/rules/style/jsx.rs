use super::{
    ACCESS_KEY, ALT, ANCHOR, AUTOFOCUS, Ast, CAPTION, CHILDREN, COMMENT, Ctx, DANGER, DISTRACTING,
    F, HEADING, Id, K, KEY, LANG, MOUSE, REDUNDANT_ALT, SCOPE, STRING_REF, Selection, TAB_INDEX,
    TITLE, UNDEF,
};

impl Selection {
    pub(super) fn jsx(&self, ctx: &mut Ctx, id: Id) {
        let ast = ctx.ast;
        let Some(name) = ast.field(id, F::Name) else {
            return;
        };
        let tag = Tag { ast, id };
        if self.undef {
            component(ctx, name);
        }
        if self.key && tag.attr("key").is_none() && list_item(ast, tag.element()) {
            ctx.report(KEY, name, "Give this list item a stable, unique `key`");
        }
        self.props(ctx, tag);
        if ast.kind(name) == K::Ident
            && ast.text(name).starts_with(|c: char| c.is_ascii_lowercase())
        {
            self.element(ctx, tag, name);
        }
    }

    fn props(&self, ctx: &mut Ctx, tag: Tag) {
        let ast = tag.ast;
        if self.children
            && let Some(attr) = tag.attr("children")
        {
            ctx.report(
                CHILDREN,
                attr,
                "Nest children inside the element instead of passing a `children` prop",
            );
        }
        if self.danger
            && tag.attr("dangerouslySetInnerHTML").is_some()
            && (tag.attr("children").is_some() || tag.children().any(|id| renders(ast, id)))
        {
            ctx.report(
                DANGER,
                tag.id,
                "An element cannot have both children and `dangerouslySetInnerHTML`",
            );
        }
        if self.string_ref
            && let Some(attr) = tag.attr("ref")
            && tag.value(attr).is_some_and(|id| ast.kind(id) == K::Str)
        {
            ctx.report(
                STRING_REF,
                attr,
                "Use a ref object or callback instead of a string",
            );
        }
        self.focus(ctx, tag);
    }

    fn focus(&self, ctx: &mut Ctx, tag: Tag) {
        let ast = tag.ast;
        if self.autofocus
            && let Some(attr) = tag.attr("autoFocus")
            && tag
                .value(attr)
                .is_none_or(|id| !absent(ctx, id) && ast.plain_string(id) != Some("false"))
        {
            ctx.report(AUTOFOCUS, attr, "Avoid moving focus automatically");
        }
        if self.access_key
            && let Some(attr) = tag.attr("accessKey")
            && tag.value(attr).is_some_and(|id| !absent(ctx, id))
        {
            ctx.report(
                ACCESS_KEY,
                attr,
                "Avoid shortcuts that may conflict with assistive technology",
            );
        }
        if self.tab_index
            && let Some(attr) = tag.positive_tab_index()
        {
            ctx.report(
                TAB_INDEX,
                attr,
                "Keep the natural tab order with zero or a negative tab index",
            );
        }
    }

    fn element(&self, ctx: &mut Ctx, tag: Tag, name: Id) {
        let kind = tag.ast.text(name);
        if self.scope
            && kind != "th"
            && let Some(attr) = tag.attr("scope")
        {
            ctx.report(SCOPE, attr, "Use `scope` only on a table header cell");
        }
        if self.distracting && matches!(kind, "blink" | "marquee") {
            ctx.report(DISTRACTING, name, "Avoid blinking or scrolling content");
        }
        if kind == "img" && self.redundant_alt {
            redundant_alt(ctx, tag);
        }
        self.required_attributes_and_content(ctx, tag, name);
    }

    fn required_attributes_and_content(&self, ctx: &mut Ctx, tag: Tag, name: Id) {
        if tag.spread() {
            return;
        }
        if self.mouse {
            mouse(ctx, tag);
        }
        let kind = tag.ast.text(name);
        match kind {
            "html" if self.lang && !tag.text(ctx, "lang") => {
                ctx.report(LANG, name, "Specify the document language with `lang`");
            }
            "iframe" if self.title && !tag.text(ctx, "title") => {
                ctx.report(TITLE, name, "Give the frame a descriptive title");
            }
            "a" if self.anchor
                && !tag.is_prop_value()
                && !tag.text(ctx, "title")
                && !tag.label(ctx) =>
            {
                content(ctx, tag, ANCHOR);
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" if self.heading => {
                content(ctx, tag, HEADING);
            }
            "audio" | "video" if self.caption => caption(ctx, tag),
            "area" | "img" | "input" | "object" if self.alt => alt(ctx, tag, kind),
            _ => {}
        }
    }
}

pub(super) fn comment(ctx: &mut Ctx, id: Id) {
    let text = ctx.ast.text(id).trim_start();
    if text.starts_with("//") || text.starts_with("/*") {
        ctx.report(
            COMMENT,
            id,
            "Wrap a JSX comment in braces to avoid rendering it as text",
        );
    }
}

fn component(ctx: &mut Ctx, mut name: Id) {
    let ast = ctx.ast;
    while ast.kind(name) == K::Member {
        let Some(object) = ast.field(name, F::Object) else {
            return;
        };
        name = object;
    }
    if ctx.scopes.is_unresolved(name) && !ast.is_ident(name, "this") {
        ctx.report(UNDEF, name, "Import or declare this JSX component");
    }
}

fn list_item(ast: &Ast, id: Id) -> bool {
    let mut child = id;
    for parent in ast.near_ancestors(id) {
        match ast.kind(parent) {
            K::Array => return true,
            K::Paren | K::AsExpr | K::Satisfies | K::NonNull => {}
            K::Ternary if ast.field_of(child) != F::Condition => {}
            K::Binary if matches!(ast.operator(parent), "&&" | "||" | "??") => {}
            K::Arrow if ast.field_of(child) == F::Body => return mapped(ast, parent),
            K::Return => {
                return ast
                    .near_ancestors(parent)
                    .find(|&id| ast.is_function(id))
                    .is_some_and(|function| mapped(ast, function));
            }
            _ => return false,
        }
        child = parent;
    }
    false
}

fn mapped(ast: &Ast, function: Id) -> bool {
    let arg = ast.unpeel(function);
    let Some(args) = ast.parent(arg).filter(|&id| ast.kind(id) == K::Args) else {
        return false;
    };
    let Some((receiver, method)) = ast.parent(args).and_then(|call| ast.method_call(call)) else {
        return false;
    };
    let mut values = ast.children(args);
    match method {
        "map" | "flatMap" => values.next() == Some(arg),
        "from" if ast.is_ident(receiver, "Array") => values.nth(1) == Some(arg),
        _ => false,
    }
}

fn mouse(ctx: &mut Ctx, tag: Tag) {
    for (event, keyboard) in [("onMouseOver", "onFocus"), ("onMouseOut", "onBlur")] {
        if let Some(attr) = tag.attr(event)
            && tag.value(attr).is_some_and(|id| !absent(ctx, id))
            && !tag.has_value(ctx, keyboard)
        {
            ctx.report(
                MOUSE,
                attr,
                format!("Pair `{event}` with `{keyboard}` for keyboard users"),
            );
        }
    }
}

fn alt(ctx: &mut Ctx, tag: Tag, kind: &str) {
    if kind == "input" && tag.literal("type") != Some("image") {
        return;
    }
    if kind == "object" {
        if !tag.label(ctx) && !tag.text(ctx, "title") {
            content(ctx, tag, ALT);
        }
        return;
    }
    let has_alternative = match tag.attr("alt") {
        Some(attr) => tag.text_value(ctx, attr).is_some(),
        None => tag.label(ctx),
    };
    if has_alternative {
        return;
    }
    ctx.report(
        ALT,
        tag.id,
        "Provide alternative text or use `alt=\"\"` for a decorative image",
    );
}

fn redundant_alt(ctx: &mut Ctx, tag: Tag) {
    let Some(attr) = tag.attr("alt") else {
        return;
    };
    let Some(value) = tag.value(attr) else {
        return;
    };
    if tag.ast.is(value, &[K::Str, K::Template])
        && !tag.enabled("aria-hidden")
        && tag
            .ast
            .children(value)
            .any(|id| tag.ast.kind(id) == K::StrFragment && describes_image(tag.ast.text(id)))
    {
        ctx.report(
            REDUNDANT_ALT,
            attr,
            "Describe the subject without repeating that it is an image",
        );
    }
}

fn describes_image(text: &str) -> bool {
    text.split(|c: char| !c.is_alphanumeric()).any(|word| {
        ["image", "photo", "picture"]
            .iter()
            .any(|name| word.eq_ignore_ascii_case(name))
    })
}

fn content(ctx: &mut Ctx, tag: Tag, rule: &'static str) {
    if tag.enabled("aria-hidden")
        || tag.has_value(ctx, "children")
        || tag.has_value(ctx, "dangerouslySetInnerHTML")
        || tag.children().any(|id| accessible(ctx, id))
    {
        return;
    }
    ctx.report(rule, tag.id, "Provide content accessible to screen readers");
}

fn accessible(ctx: &Ctx, id: Id) -> bool {
    let ast = ctx.ast;
    match ast.kind(id) {
        K::JsxText => !ast.text(id).trim().is_empty(),
        K::JsxExpression => ast
            .first(id)
            .is_some_and(|id| !absent(ctx, ast.peel_types(id))),
        _ => Tag::child(ast, id).is_none_or(|child| !child.enabled("aria-hidden")),
    }
}

fn renders(ast: &Ast, id: Id) -> bool {
    match ast.kind(id) {
        K::JsxText => !ast.text(id).contains(['\n', '\r']) || !ast.text(id).trim().is_empty(),
        K::JsxExpression => ast.first(id).is_some(),
        _ => true,
    }
}

fn caption(ctx: &mut Ctx, tag: Tag) {
    if tag.enabled("muted")
        || tag.children().any(|id| {
            if tag.ast.kind(id) == K::JsxExpression {
                return accessible(ctx, id);
            }
            Tag::child(tag.ast, id).is_some_and(|child| {
                child
                    .ast
                    .field(child.id, F::Name)
                    .is_some_and(|name| child.ast.text(name) == "track")
                    && (child.spread() || child.literal("kind") == Some("captions"))
            })
        })
    {
        return;
    }
    ctx.report(
        CAPTION,
        tag.id,
        "Provide a `track` with `kind=\"captions\"` for media with sound",
    );
}

fn absent(ctx: &Ctx, id: Id) -> bool {
    ctx.ast.is(id, &[K::Null, K::False]) || ctx.is_undefined(id)
}

#[derive(Clone, Copy)]
struct Tag<'a, 's> {
    ast: &'a Ast<'s>,
    id: Id,
}

impl<'a, 's> Tag<'a, 's> {
    fn child(ast: &'a Ast<'s>, id: Id) -> Option<Self> {
        let id = match ast.kind(id) {
            K::JsxElement => ast.first(id)?,
            K::JsxSelfClosing => id,
            _ => return None,
        };
        Some(Self { ast, id })
    }

    fn element(self) -> Id {
        if self.ast.kind(self.id) == K::JsxOpening {
            self.ast.parent(self.id).unwrap_or(self.id)
        } else {
            self.id
        }
    }

    fn is_prop_value(self) -> bool {
        let ast = self.ast;
        ast.parent(ast.unpeel(self.element())).is_some_and(|id| {
            ast.kind(id) == K::JsxExpression && ast.parent_kind(id) == K::JsxAttribute
        })
    }

    fn children(self) -> impl Iterator<Item = Id> + 'a {
        self.ast.children(self.element()).filter(move |&id| {
            self.ast.kind(self.id) == K::JsxOpening
                && !self.ast.is(id, &[K::JsxOpening, K::JsxClosing])
        })
    }

    fn spread(self) -> bool {
        self.ast
            .children(self.id)
            .any(|id| self.ast.kind(id) == K::JsxExpression)
    }

    fn attr(self, name: &str) -> Option<Id> {
        self.ast.children(self.id).find(|&id| {
            self.ast.kind(id) == K::JsxAttribute
                && self
                    .ast
                    .first(id)
                    .is_some_and(|key| self.ast.text(key) == name)
        })
    }

    fn value(self, attr: Id) -> Option<Id> {
        let value = self.ast.children(attr).nth(1)?;
        if self.ast.kind(value) == K::JsxExpression {
            self.ast.first(value).map(|id| self.ast.peel_types(id))
        } else {
            Some(value)
        }
    }

    fn literal(self, name: &str) -> Option<&'s str> {
        self.ast.plain_string(self.value(self.attr(name)?)?)
    }

    fn enabled(self, name: &str) -> bool {
        self.attr(name).is_some_and(|attr| {
            self.value(attr).is_none_or(|id| {
                self.ast.kind(id) == K::True || self.ast.plain_string(id) == Some("true")
            })
        })
    }

    fn positive_tab_index(self) -> Option<Id> {
        let attr = self.attr("tabIndex").or_else(|| self.attr("tabindex"))?;
        let value = self.value(attr)?;
        let number = self
            .ast
            .signed_number(value)
            .or_else(|| self.ast.plain_string(value)?.trim().parse().ok())?;
        (number > 0.0 && number.is_finite()).then_some(attr)
    }

    fn has_value(self, ctx: &Ctx, name: &str) -> bool {
        self.attr(name)
            .and_then(|attr| self.value(attr))
            .is_some_and(|id| !absent(ctx, id))
    }

    fn text(self, ctx: &Ctx, name: &str) -> bool {
        self.attr(name)
            .and_then(|attr| self.text_value(ctx, attr))
            .is_some_and(|id| {
                self.ast
                    .plain_string(id)
                    .is_none_or(|text| !text.trim().is_empty())
            })
    }

    fn text_value(self, ctx: &Ctx, attr: Id) -> Option<Id> {
        self.value(attr)
            .filter(|&id| !absent(ctx, id) && !self.ast.is(id, &[K::Number, K::True]))
    }

    fn label(self, ctx: &Ctx) -> bool {
        self.text(ctx, "aria-label") || self.text(ctx, "aria-labelledby")
    }
}

#[cfg(test)]
mod tests {
    use crate::{lint, parse};
    use serde_json::json;

    #[test]
    fn lets_a_host_component_supply_its_anchors_content() {
        let source = include_str!("../../../../../../test/fixtures/oss/nono-not-found.tsx");
        let rules = json!({(super::ANCHOR): "error"});
        assert!(!findings("tsx", source, rules).contains(&(12, super::ANCHOR)));
    }

    #[test]
    fn allows_jsx_components_accessed_through_this() {
        let source = include_str!("../../../../../../test/fixtures/oss/gpmdp-SettingsProvider.js");
        let rules = json!({(super::UNDEF): "error"});
        assert!(!findings("javascript", source, rules).contains(&(50, super::UNDEF)));
    }

    #[test]
    fn checks_only_selected_rules_and_respects_directives() {
        let source = r#"export const view =
  // oxlint-disable-next-line jsx-a11y/alt-text
  <img autoFocus />;
export const icon = <img autoFocus />;
"#;
        let rules = json!({"jsx-a11y/alt-text": "error", "jsx-a11y/no-autofocus": "off"});
        assert_eq!(findings("javascript", source, rules), [(4, super::ALT)]);
        assert!(findings("tsx", source, json!({})).is_empty());
    }

    #[test]
    fn allows_dynamic_accessibility_attributes_and_hidden_content() {
        let source = r#"export const view = props => <>
  <img {...props} />
  <html {...props} />
  <iframe title={props.title} />
  <img alt="" />
  <input type="text" />
  <h1 aria-hidden />
  <a aria-label="Home" />
  <a><span aria-hidden="true">Icon</span></a>
  <h2>{/* title */}</h2>
  <a>{props.children}</a>
  <audio muted />
  <video><track kind="captions" /></video>
  <video><track kind="subtitles" /></video>
  <div onMouseOver={props.focus} {...props} />
  <div onMouseOver={props.focus} onFocus={props.focus} />
  <button tabIndex={-1} autoFocus={false} />
</>;"#;
        assert_eq!(
            findings("tsx", source, all()),
            [
                (9, super::ANCHOR),
                (10, super::HEADING),
                (14, super::CAPTION)
            ]
        );
    }

    #[test]
    fn distinguishes_list_items_from_nested_or_unrelated_elements() {
        let source = r#"import { Item } from './item';
export const view = (data, Panel) => <>
  {data.map(x => <Panel.Item key={x.id}><Item /></Panel.Item>)}
  {data.map(x => x && <Item value={x} />)}
  {data.flatMap(x => { if (x) return <Item />; return []; })}
  {Array.from(data, x => x ? <Item /> : <Item key="fallback" />)}
  {data.filter(x => <Item value={x} />)}
  {data.map(x => () => <Item value={x} />)}
  {[<Item />, <Item key="ok" />]}
  <Missing.Icon />
  <my-button />
  <div dangerouslySetInnerHTML={data}>{/* no child */}</div>
</>;"#;
        assert_eq!(
            findings("tsx", source, all()),
            [
                (4, super::KEY),
                (5, super::KEY),
                (6, super::KEY),
                (9, super::KEY),
                (10, super::UNDEF)
            ]
        );
    }

    fn all() -> serde_json::Value {
        let rules: serde_json::Map<_, _> = super::super::OPTIONAL_RULES
            .iter()
            .filter(|rule| rule.starts_with("jsx-a11y/") || rule.starts_with("react/"))
            .map(|rule| (rule.to_string(), json!("warning")))
            .collect();
        rules.into()
    }

    fn findings(
        language: &str,
        source: &str,
        rules: serde_json::Value,
    ) -> Vec<(u32, &'static str)> {
        let options: lint::Options = serde_json::from_value(json!({"rules": rules})).unwrap();
        options.validate().unwrap();
        let tree = parse::parse(language, source).unwrap().1;
        lint::lint(language, source, source, &[], tree, &options)
            .into_iter()
            .map(|d| (d.start.line, d.rule))
            .collect()
    }
}
