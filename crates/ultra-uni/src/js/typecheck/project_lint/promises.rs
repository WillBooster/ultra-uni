use super::{F, Id, K, Project, Site, Type};
use crate::js::rules::{property_key, static_key};

const SINGLE: &str =
    "Await this promise, handle its rejection, or use void to discard it explicitly.";
const MANY: &str = "Use Promise.all or Promise.allSettled to wait for the promises in this array.";

impl<'a> Project<'a> {
    pub(super) fn floating_promise(&self, statement: Site) -> Option<(Id, &'static str)> {
        let ast = self.ast(statement);
        let mut first = ast.first(statement.id);
        let mut pending = Vec::new();
        while let Some(expr) = first.take().or_else(|| pending.pop()) {
            let id = ast.peel(expr);
            let site = statement.at(id);
            match ast.kind(id) {
                K::Ternary => {
                    pending.extend(ast.field(id, F::Consequence));
                    pending.extend(ast.field(id, F::Alternative));
                }
                K::Binary if matches!(ast.operator(id), "&&" | "||" | "??") => {
                    pending.extend(ast.field(id, F::Right));
                    pending.extend(ast.field(id, F::Left));
                }
                K::Sequence => {
                    let start = pending.len();
                    pending.extend(ast.children(id));
                    pending[start..].reverse();
                }
                K::Await if self.promise_array(self.first(site)?) => return Some((id, MANY)),
                K::Array
                | K::Ident
                | K::Member
                | K::Subscript
                | K::Call
                | K::New
                | K::AsExpr
                | K::TypeAssertion
                | K::Satisfies
                | K::NonNull => {
                    if self.unhandled_promise(site) {
                        return Some((id, SINGLE));
                    }
                    if self.promise_array(site) {
                        return Some((id, MANY));
                    }
                }
                _ => {}
            }
        }
        None
    }

    pub(super) fn non_thenable_operand(&self, site: Site) -> Option<Id> {
        let value = self.first(site)?;
        let ast = self.ast(value);
        let inner = value.at(ast.peel(value.id));
        let report = match ast.kind(inner.id) {
            K::Undefined => self.declaration(inner).is_none(),
            K::Object => ast.children(inner.id).all(|id| {
                property_key(ast, id)
                    .and_then(|key| static_key(ast, key))
                    .is_some_and(|name| !matches!(name.as_str(), "then" | "__proto__"))
            }),
            K::Call if self.promise_map(inner) => true,
            _ => self.infer(inner).choices().iter().all(non_thenable) && !self.promise_value(inner),
        };
        report.then_some(value.id)
    }

    fn promise_array(&self, site: Site) -> bool {
        let ast = self.ast(site);
        let site = site.at(ast.peel(site.id));
        let collection = self.infer(site).choices().iter().any(|ty| match ty {
            Type::Array(item) => promise(item),
            Type::Tuple(items) => items.iter().any(promise),
            _ => false,
        });
        collection && !self.promise_value(site)
            || self.promise_map(site)
            || ast.kind(site.id) == K::Array
                && ast
                    .children(site.id)
                    .any(|item| self.promise_value(site.at(item)))
    }

    fn promise_map(&self, site: Site) -> bool {
        let ast = self.ast(site);
        let Some((object, "map")) = ast.method_call(site.id) else {
            return false;
        };
        let Some(callback) = self
            .field(site, F::Arguments)
            .and_then(|args| self.first(args))
        else {
            return false;
        };
        matches!(self.infer(site.at(object)), Type::Array(_) | Type::Tuple(_))
            && self.async_function(callback)
    }

    fn unhandled_promise(&self, mut site: Site) -> bool {
        let ast = self.ast(site);
        while let Some((receiver, method)) = ast.method_call(site.id) {
            match method {
                "finally" => site = site.at(ast.peel(receiver)),
                "catch" | "then" => {
                    let index = usize::from(method == "then");
                    if let Some(handler) = ast
                        .field(site.id, F::Arguments)
                        .and_then(|args| ast.children(args).nth(index))
                        && self.possible_handler(site.at(handler))
                    {
                        return false;
                    }
                    break;
                }
                _ => break,
            }
        }
        self.promise_value(site)
    }

    fn possible_handler(&self, site: Site) -> bool {
        if self.ast(site).kind(site.id) == K::Undefined {
            return false;
        }
        let ty = self.infer(site);
        ty.choices().iter().any(|part| {
            part.unknown() || matches!(part, Type::Atom("unknown")) || self.callable(part).is_some()
        })
    }

    fn promise_value(&self, mut site: Site) -> bool {
        for _ in 0..32 {
            let ast = self.ast(site);
            site = site.at(ast.peel(site.id));
            if promise(&self.infer(site)) {
                return true;
            }
            if ast.kind(site.id) == K::Ident
                && let Some(value) = self.constant_value(site)
            {
                site = value;
                continue;
            }
            let Some(callee) = ast.callee(site.id) else {
                return false;
            };
            let function = site.at(callee);
            if ast.kind(site.id) == K::New {
                return self.builtin(function, "Promise");
            }
            if ast.text(callee) == "import"
                || self.async_function(function)
                || self.options.browser && self.builtin(function, "fetch")
            {
                return true;
            }
            let Some((object, name)) = ast.method_call(site.id) else {
                return false;
            };
            site = site.at(object);
            match name {
                "catch" | "then" | "finally" => {}
                "resolve" | "reject" | "all" | "allSettled" | "any" | "race" | "try" => {
                    return self.builtin(site, "Promise");
                }
                _ => return false,
            }
        }
        false
    }

    fn builtin(&self, site: Site, name: &str) -> bool {
        self.ast(site).is_ident(site.id, name)
            && self
                .declaration(site)
                .is_none_or(|decl| self.files[decl.file].path.is_empty())
    }

    fn async_function(&self, site: Site) -> bool {
        let Type::Function(function) = self.infer(site) else {
            return false;
        };
        let ast = self.ast(function);
        ast.token(function.id, "async").is_some() && ast.token(function.id, "*").is_none()
    }

    fn constant_value(&self, site: Site) -> Option<Site> {
        let decl = self.declaration(site)?;
        let ast = self.ast(decl);
        if ast.kind(decl.id) != K::Declarator
            || ast.kind(ast.field(decl.id, F::Name)?) != K::Ident
            || ast.field(decl.id, F::Type).is_some()
        {
            return None;
        }
        ast.token(ast.parent(decl.id)?, "const")?;
        self.field(decl, F::Value)
    }
}

fn promise(ty: &Type) -> bool {
    ty.choices()
        .iter()
        .any(|part| matches!(part, Type::Promise(_)))
}

fn non_thenable(ty: &Type) -> bool {
    matches!(
        ty,
        Type::Atom(
            "number" | "string" | "boolean" | "bigint" | "symbol" | "null" | "undefined" | "void"
        ) | Type::Literal(_, _)
            | Type::Tuple(_)
            | Type::Array(_)
            | Type::Function(_)
    )
}

#[cfg(test)]
mod tests {
    use super::super::*;

    #[test]
    fn a_dynamic_import_returns_a_promise() {
        let source = include_str!("../../../../../../test/fixtures/oss/hawtio-index.ts");
        assert!(warnings(source, FLOATING).contains(&22));
    }

    #[test]
    fn checks_the_guarded_hook_in_a_union_of_tuples() {
        let source = include_str!("../../../../../../test/fixtures/oss/hono-dom-render.ts");
        let files = BTreeMap::from([("render.ts".to_owned(), source.to_owned())]);
        let results = check_project(&files, ProjectOptions::default()).unwrap();
        assert!(
            results.lint["render.ts"]
                .iter()
                .any(|d| d.rule == FLOATING && d.start.line == 933)
        );
    }

    #[test]
    fn distinguishes_discarded_results_from_handled_rejections() {
        let source = r#"async function load() { return 42 }
async function run(flag: boolean, maybe: Promise<number> | undefined) {
  flag && load();
  flag ? 42 : load();
  (load(), 42);
  maybe;
  load().then(console.log);
  load().catch(undefined);
  load().finally(console.log);
  load().then(console.log, console.error);
  load().catch(console.error).finally(console.log);
  const pending = Promise.resolve();
  pending;
  void load();
  return load();
}"#;
        assert_eq!(warnings(source, FLOATING), [3, 4, 5, 6, 7, 8, 9, 13]);
    }

    #[test]
    fn checks_only_known_non_thenables() {
        let source = r#"async function run(x: unknown, possible: PromiseLike<number> | null, key: string) {
  await 42;
  await {};
  await { then() {} };
  await { [key]: () => {} };
  await possible;
  await x;
  const read = async () => 1;
  const task = read();
  await task;
  await read();
  await [read()];
  await Promise.all([read()]);
  await [1].map(async x => x);
}"#;
        assert_eq!(warnings(source, AWAIT), [2, 3, 12, 14]);
        assert_eq!(warnings(source, FLOATING), [12, 14]);
    }

    #[test]
    fn respects_shadowed_globals() {
        let source = r#"fetch('/data');
new Promise(resolve => resolve(1));
Promise.reject();
function local(fetch: () => void, Promise: { reject(): void }) {
  fetch();
  Promise.reject();
}"#;
        assert_eq!(warnings(source, FLOATING), [1, 2, 3]);
    }

    fn warnings(source: &str, rule: &str) -> Vec<u32> {
        let files = BTreeMap::from([("test.ts".to_owned(), source.to_owned())]);
        let results = check_project(&files, ProjectOptions::default()).unwrap();
        results.lint["test.ts"]
            .iter()
            .filter(|d| d.rule == rule)
            .map(|d| d.start.line)
            .collect()
    }
}
