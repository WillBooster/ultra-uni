//! Method calls: chains, arguments, and blocks.

use super::{expressions, is_suite, lists, suites};
use crate::{
    formatter::{Doc, Formatter},
    syntax::Node,
};

/// Whether `node` is a call with arguments but without parentheses around them.
pub fn is_command(node: Node) -> bool {
    node.kind() == "call"
        && node
            .field("arguments")
            .is_some_and(|arguments| !has_parentheses(arguments))
}

pub fn has_parentheses(arguments: Node) -> bool {
    arguments
        .first_child()
        .is_some_and(|child| child.kind() == "(")
}

/// The value before the period, the brackets, or the colons of `node`.
fn receiver(node: Node) -> Option<Node> {
    match node.kind() {
        "call" => node.field("receiver"),
        "element_reference" => node.field("object"),
        "scope_resolution" => node.field("scope"),
        _ => None,
    }
}

/// One link of a chain, such as `.name(argument) { block }`.
struct Link<'a> {
    node: Node<'a>,
    /// Everything up to the arguments.
    name: Doc,
    arguments: Option<Node<'a>>,
    block: Option<Node<'a>>,
    /// The first value of an argument that continues the chain, and the trailing comments.
    rest: Doc,
}

impl Link<'_> {
    /// Whether a line can start before the link. `expect(a).to` reads as one phrase, and `new`
    /// makes the value that the others are called on.
    fn has_period(&self) -> bool {
        let is_constant = |value: Node| matches!(value.kind(), "constant" | "scope_resolution");
        let makes_value = self.method() == "new" && receiver(self.node).is_some_and(is_constant);
        !makes_value
            && !self.is_expectation()
            && self.node.kind() == "call"
            && self.node.field("receiver").is_some()
            && self
                .node
                .field("operator")
                .is_some_and(|operator| operator.kind() != "::")
    }

    fn is_expectation(&self) -> bool {
        matches!(self.method(), "to" | "not_to" | "to_not")
    }

    fn method(&self) -> &str {
        self.node.field("method").map_or("", Node::text)
    }

    fn does_work(&self) -> bool {
        does_work(self.node)
    }
}

/// Whether `node` is a call with arguments or a block, rather than the name of a value.
fn does_work(node: Node) -> bool {
    node.kind() == "call"
        && (node.field("block").is_some()
            || node
                .field("arguments")
                .is_some_and(|arguments| arguments.code_children().next().is_some()))
}

/// The links of the only argument of `node` if it reads as a part of the same chain:
/// `a.b c.d e` is `a.b(c.d(e))`.
fn continuation<'a>(f: &Formatter<'a>, node: Node<'a>) -> Option<Node<'a>> {
    if !is_command(node) || node.field("receiver").is_none() || node.field("block").is_some() {
        return None;
    }
    let mut arguments = node.field("arguments")?.children();
    let (argument, None) = (arguments.next()?, arguments.next()) else {
        return None;
    };
    let is_chain = argument.kind() == "call" && argument.field("receiver").is_some();
    let is_commented = f.has_leading_comments(argument) || f.has_trailing_comments(argument);
    (is_chain && !is_commented).then_some(argument)
}

/// The links of `node` from the first one, and the value before them if it is no call.
fn links_of<'a>(f: &Formatter<'a>, node: Node<'a>) -> (Option<Node<'a>>, Vec<Node<'a>>) {
    let mut nodes = vec![node];
    let mut base = receiver(node);
    while let Some(value) = base {
        let is_link = matches!(
            value.kind(),
            "call" | "element_reference" | "scope_resolution"
        );
        if !is_link || f.has_leading_comments(value) {
            break;
        }
        base = receiver(value);
        nodes.push(value);
    }
    nodes.reverse();
    (base, nodes)
}

/// A chain of calls, from the value that the first one is called on.
struct Chain<'a> {
    base: Option<Node<'a>>,
    links: Vec<Link<'a>>,
}

impl<'a> Chain<'a> {
    /// The chain that ends with `node`, together with those that continue it.
    fn new(f: &Formatter<'a>, node: Node<'a>) -> Self {
        let link = |&link: &Node<'a>| self::link(f, link, node);
        let (base, nodes) = links_of(f, node);
        let mut links: Vec<Link> = nodes.iter().map(link).collect();
        let mut last = node;
        while let Some(argument) = continuation(f, last) {
            let (base, nodes) = links_of(f, argument);
            let mut inner = nodes.iter().map(link);
            let value = match base {
                Some(base) => Some(f.node(base)),
                None => inner.next().map(|first| printed(f, &first)),
            };
            if let Some(link) = links.last_mut() {
                link.arguments = None;
                link.rest = f.concat([f.space(), value.unwrap_or(f.empty()), link.rest]);
            }
            links.extend(inner);
            last = argument;
        }
        Self { base, links }
    }

    /// Whether a comment is between two links. Those after `node`, the last one, are not.
    fn is_commented(&self, f: &Formatter<'a>, node: Node<'a>) -> bool {
        f.has_dangling_comments(node)
            || self.base.is_some_and(|base| f.has_trailing_comments(base))
            || self.links.iter().any(|link| {
                link.node.index() != node.index()
                    && (f.has_dangling_comments(link.node) || f.has_trailing_comments(link.node))
            })
    }

    /// How many links are more than names.
    fn working(&self) -> usize {
        let links = self.links.iter().filter(|link| link.does_work());
        links.count() + usize::from(self.base.is_some_and(does_work))
    }
}

/// Calls, element references, and constants that belong to one value.
// code-gauge-allow functionNcss -- the layouts of a chain in order of preference
pub fn chain<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let chain = Chain::new(f, node);
    let is_commented = chain.is_commented(f, node);
    let working = chain.working();
    let Chain { base, mut links } = chain;
    // The head stays together: names, and a first call that no value comes before.
    let mut head = match base {
        Some(base) => vec![f.node(base)],
        None => vec![printed(f, &links.remove(0))],
    };
    let starts_line = |link: &Link<'a>| {
        follows_comment(f, link) || link.has_period() && (link.does_work() || is_commented)
    };
    // The body of a heredoc would come between the two.
    let is_heredoc = base.is_some_and(|base| base.kind() == "heredoc_beginning");
    let first = links.iter().position(starts_line).filter(|_| !is_heredoc);
    let rest = links.split_off(first.unwrap_or(links.len()));
    let is_short = working < 2 || is_commented || is_heredoc;
    let phrase = links.pop_if(|link| rest.is_empty() && !is_short && link.is_expectation());
    head.extend(links.iter().map(|link| printed(f, link)));
    let head = f.concat(head);
    let Some((last, others)) = rest.split_last() else {
        // `expect(value).to eq(other)`
        let phrase = phrase.map(|link| f.next_line_if_fits(f.empty(), printed(f, &link)));
        return phrase.map_or(head, |phrase| f.concat([head, phrase]));
    };
    let lines = on_lines(f, &rest);
    if is_commented {
        return f.concat([head, lines]);
    }
    let on_line = f.concat([head, f.concat(others.iter().map(|link| printed(f, link)))]);
    let flat = f.concat([on_line, printed(f, last)]);
    if working < 2 {
        // The call opens its brackets or its block at the end of the line.
        return flat;
    }
    if others.is_empty() && last.has_period() && last.block.is_none() {
        return f.concat([head, f.next_line_if_fits(f.empty(), printed(f, last))]);
    }
    // A value with several lines, such as a block, leaves room after its last one.
    let after = f.concat(rest.iter().map(|link| printed(f, link)));
    let lines = f.concat([head, f.conditional_group([after, lines])]);
    if last.block.is_none() || others.iter().any(|link| is_multiline(f, link)) {
        return f.conditional_group([flat, lines]);
    }
    f.conditional_group([flat, f.concat([f.flat(on_line), opened(f, last)]), lines])
}

/// `links` on lines that start with a period.
fn on_lines<'a>(f: &Formatter<'a>, links: &[Link<'a>]) -> Doc {
    f.indent(f.concat(links.iter().map(|link| {
        let line = if link.has_period() || follows_comment(f, link) {
            f.hard_line()
        } else {
            f.empty()
        };
        let comments = if f.has_dangling_comments(link.node) {
            f.concat([line, f.dangling_comments(link.node)])
        } else {
            f.empty()
        };
        f.concat([comments, line, printed(f, link)])
    })))
}

fn follows_comment<'a>(f: &Formatter<'a>, link: &Link<'a>) -> bool {
    f.has_dangling_comments(link.node)
        || receiver(link.node).is_some_and(|receiver| f.has_trailing_comments(receiver))
}

fn is_multiline<'a>(f: &Formatter<'a>, link: &Link<'a>) -> bool {
    link.block
        .is_some_and(|block| block_forms(f, block).0.is_none())
}

/// The link that `node` adds to the chain `whole`.
fn link<'a>(f: &Formatter<'a>, node: Node<'a>, whole: Node<'a>) -> Link<'a> {
    let mut name = Vec::new();
    match node.kind() {
        "scope_resolution" => {
            name.push(f.text("::"));
            name.extend(node.field("name").map(|name| f.node(name)));
        }
        "element_reference" => {
            let object = node.field("object").map(Node::index);
            let indices: Vec<Node> = node
                .code_children()
                .filter(|child| {
                    Some(child.index()) != object && child.field_name() != Some("block")
                })
                .collect();
            name.push(match indices[..] {
                [index] if is_short(index) => f.concat([f.text("["), f.node(index), f.text("]")]),
                _ => {
                    let content = lists::separated(f, &indices, false);
                    lists::enclosed(f, node, ["[", "]"], f.soft_line(), content)
                }
            });
        }
        _ => {
            name.extend(
                node.field("operator")
                    .map(|operator| f.text(operator.kind())),
            );
            name.extend(node.field("method").map(|method| f.node(method)));
        }
    }
    Link {
        node,
        name: f.concat(name),
        arguments: node.field("arguments"),
        block: node.field("block"),
        rest: if node.index() == whole.index() {
            f.empty()
        } else {
            f.trailing_comments(node)
        },
    }
}

/// Whether `index` is too short to be worth a line of its own.
fn is_short(index: Node) -> bool {
    let limit = match index.kind() {
        "string" | "unary" | "range" => 40,
        "call" | "scope_resolution" | "element_reference" => 20,
        _ => 0,
    };
    // The spaces and the last commas of a call depend on its layout.
    let characters = index.text().chars();
    let length = characters.filter(|&character| character != ',' && !character.is_whitespace());
    index.first_child().is_none() || length.take(limit).count() < limit
}

fn printed<'a>(f: &Formatter<'a>, link: &Link<'a>) -> Doc {
    with_block(f, link, link.block.map(|block| f.node(block)))
}

/// `link` with its block on several lines.
fn opened<'a>(f: &Formatter<'a>, link: &Link<'a>) -> Doc {
    with_block(f, link, link.block.map(|block| block_forms(f, block).1))
}

fn with_block<'a>(f: &Formatter<'a>, link: &Link<'a>, block: Option<Doc>) -> Doc {
    let arguments = link.arguments.map_or(f.empty(), |arguments| {
        let doc = f.node(arguments);
        if has_parentheses(arguments) {
            doc
        } else {
            f.concat([f.space(), doc])
        }
    });
    let block = block.map_or(f.empty(), |block| f.concat([f.space(), block]));
    f.concat([link.name, arguments, block, link.rest])
}

/// The arguments of a call, with or without parentheses.
// code-gauge-allow functionCognitiveComplexity -- the layouts of arguments in order of preference
// code-gauge-allow functionNcss -- the layouts of arguments in order of preference
pub fn arguments<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    if lists::keeps_lines(f, node) {
        return suites::written(f, node);
    }
    let elements: Vec<Node> = node.code_children().collect();
    let has_parentheses = has_parentheses(node);
    let block = node.parent().and_then(|call| call.field("block"));
    if block.is_some_and(|block| suites::has_line_directive(f, block, node.start())) {
        let content = f.join(
            f.text(", "),
            elements.iter().map(|&element| f.node(element)),
        );
        let [open, close] = if has_parentheses {
            ["(", ")"]
        } else {
            ["", ""]
        };
        return f.flat(f.concat([f.text(open), content, f.text(close)]));
    }
    let is_commented = !f.comments_in(node.range()).is_empty();
    let hugged = elements
        .split_last()
        .filter(|(last, others)| {
            !is_commented && opens_line(**last) && !others.iter().any(|other| is_open(*other))
        })
        .map(|(last, others)| {
            let others = others
                .iter()
                .map(|&other| f.concat([f.node(other), f.text(", ")]));
            (f.flat(f.concat(others)), opened_argument(f, *last))
        });
    if has_parentheses {
        let content = if elements.is_empty() {
            f.empty()
        } else {
            lists::separated(f, &elements, lists::allows_last_comma(&elements))
        };
        let on_lines = lists::enclosed(f, node, ["(", ")"], f.soft_line(), content);
        return match hugged {
            Some((others, last)) => {
                let hugged = f.concat([f.text("("), others, last, f.text(")")]);
                f.conditional_group([on_lines, hugged, on_lines])
            }
            None => on_lines,
        };
    }
    let Some((&first, rest)) = elements.split_first() else {
        return f.empty();
    };
    if rest.is_empty() {
        return f.node(first);
    }
    // Equal elements form a column. Options belong to the call, below its first argument.
    let on_lines = if rest.iter().all(|other| other.kind() == first.kind()) {
        lists::aligned(f, &elements)
    } else {
        let rest = lists::separated(f, rest, false);
        f.group(f.concat([
            f.node(first),
            f.text(","),
            f.indent(f.concat([f.line(), rest])),
        ]))
    };
    match hugged {
        Some((others, last)) => f.conditional_group([on_lines, f.concat([others, last]), on_lines]),
        None => on_lines,
    }
}

/// Whether `node`, the last argument, can open its brackets at the end of the line of the call.
fn opens_line(node: Node) -> bool {
    match node.kind() {
        "array" | "hash" => node.code_children().next().is_some(),
        "lambda" => true,
        _ => false,
    }
}

/// Whether `node` has brackets like those that the last argument would open.
fn is_open(node: Node) -> bool {
    opens_line(node) || node.kind() == "pair" && node.field("value").is_some_and(opens_line)
}

fn opened_argument<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    if node.kind() == "lambda" {
        expressions::lambda(f, node, true)
    } else {
        f.node(node)
    }
}

/// A block on one line, if it can be there, and on several.
pub fn block_forms<'a>(f: &Formatter<'a>, node: Node<'a>) -> (Option<Doc>, Doc) {
    let parameters = node
        .field("parameters")
        .map(|parameters| f.concat([f.space(), f.node(parameters)]));
    let parameters = parameters.unwrap_or(f.empty());
    let body = node.field("body");
    let statements = body.map_or(0, |body| body.code_children().count());
    let is_do = node.kind() == "do_block";
    let is_apart =
        !f.comments_in(node.range()).is_empty() || body.is_some_and(suites::has_statement_lines);
    let on_line = (!is_do && statements < 2 && !is_apart).then(|| {
        let content = match body {
            Some(body) => f.concat([f.space(), f.node(body)]),
            None => f.empty(),
        };
        let is_empty = body.is_none() && node.field("parameters").is_none();
        let end = f.text(if is_empty { "}" } else { " }" });
        f.concat([f.text("{"), parameters, content, end])
    });
    let on_line = on_line.filter(|&doc| !f.forces_break(doc));
    let [open, close] = if is_do || takes_do(node) {
        ["do", "end"]
    } else {
        ["{", "}"]
    };
    let header = f.concat([f.text(open), parameters]);
    let on_lines = suites::section(f, node, header, body);
    let on_lines = f.concat([on_lines, f.hard_line(), f.text(close)]);
    (on_line, on_lines)
}

pub fn block<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let (on_line, on_lines) = block_forms(f, node);
    match on_line {
        Some(on_line) => f.conditional_group([on_line, on_lines]),
        None => on_lines,
    }
}

/// Whether `do` and `end` around `block` would belong to the same call as the braces do: the call
/// is a statement, or its value is assigned by one, and no argument comes between the two.
fn takes_do(block: Node) -> bool {
    let Some(call) = block.parent().filter(|call| call.kind() == "call") else {
        return false;
    };
    if is_command(call) {
        return false;
    }
    let mut node = call;
    loop {
        let Some(parent) = node.parent() else {
            return false;
        };
        match parent.kind() {
            kind if is_suite(kind) => return true,
            "assignment" | "operator_assignment" => node = parent,
            "if_modifier" | "unless_modifier" if node.field_name() == Some("body") => {
                node = parent;
            }
            _ => return false,
        }
    }
}
