use super::{directory, normalize};
use crate::syntax::{Node, json::parse_jsonc};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Default)]
struct Settings {
    allow: Option<bool>,
    rewrite: Option<bool>,
}

impl Settings {
    fn inherit(&mut self, parent: Self) {
        self.allow = self.allow.or(parent.allow);
        self.rewrite = self.rewrite.or(parent.rewrite);
    }
}

struct Config {
    settings: Settings,
    parents: Vec<Option<String>>,
}

pub(super) fn extension_policies(sources: &HashMap<String, &str>) -> HashMap<String, bool> {
    let mut parsed = HashMap::new();
    let mut policies = HashMap::new();
    for path in sources
        .keys()
        .filter(|path| path.rsplit('/').next() == Some("tsconfig.json"))
    {
        let allow = permits(path, sources, &mut parsed);
        policies.insert(directory(path).to_owned(), allow);
    }
    policies
}

fn permits(
    path: &str,
    sources: &HashMap<String, &str>,
    parsed: &mut HashMap<String, Config>,
) -> bool {
    let mut stack = vec![(Some(path.to_owned()), 0)];
    let mut ancestors = Vec::new();
    let mut visited = HashSet::new();
    let mut settings = Settings::default();
    while let Some((next, depth)) = stack.pop() {
        let Some(key) = next else { return true };
        ancestors.truncate(depth);
        if ancestors.contains(&key) {
            return true;
        }
        if !visited.insert(key.clone()) {
            continue;
        }
        ancestors.push(key.clone());
        let config = parsed
            .entry(key.clone())
            .or_insert_with(|| parse(&key, sources));
        settings.inherit(config.settings);
        if settings.allow == Some(true) || settings.rewrite == Some(true) {
            return true;
        }
        if settings.allow.is_some() && settings.rewrite.is_some() {
            return false;
        }
        if stack.len() + config.parents.len() + visited.len() > 64 {
            return true;
        }
        stack.extend(
            config
                .parents
                .iter()
                .cloned()
                .map(|parent| (parent, depth + 1)),
        );
    }
    false
}

fn parse(path: &str, sources: &HashMap<String, &str>) -> Config {
    let tree = parse_jsonc(sources[path]);
    let root = tree.root().code_children().next();
    let options = root.and_then(|root| json_field(root, "compilerOptions"));
    let setting = |key| match json_field(options?, key)?.kind() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    };
    let settings = Settings {
        allow: setting("allowImportingTsExtensions"),
        rewrite: setting("rewriteRelativeImportExtensions"),
    };
    let resolve = |node: Node| {
        let name = serde_json::from_str::<String>(node.text()).ok()?;
        if !matches!(name.split(['/', '\\']).next(), Some("." | "..")) {
            return None;
        }
        let key = normalize(&format!("./{}/{}", directory(path), name)).ok()?;
        if sources.contains_key(&key) {
            return Some(key);
        }
        let full = format!("{key}.json");
        sources.contains_key(&full).then_some(full)
    };
    let parents = match root.and_then(|root| json_field(root, "extends")) {
        Some(node) if node.kind() == "array" => node.code_children().map(resolve).collect(),
        Some(node) => vec![resolve(node)],
        None => Vec::new(),
    };
    Config { settings, parents }
}
fn json_field<'t>(object: Node<'t>, name: &str) -> Option<Node<'t>> {
    object
        .code_children()
        .filter_map(|item| {
            let text = serde_json::from_str::<String>(item.field("key")?.text()).ok()?;
            if text == name {
                item.field("value")
            } else {
                None
            }
        })
        .last()
}
