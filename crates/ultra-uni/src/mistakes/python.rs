use std::collections::HashSet;

use tree_sitter::Node;

use super::{File, Mistake, line_at};
use crate::tree::{code_children, walk};

/// The built-in names of every Python version, and the names that common hosts add.
const BUILTINS: &str = "ArithmeticError AssertionError AttributeError BaseException BaseExceptionGroup BlockingIOError BrokenPipeError BufferError BytesWarning ChildProcessError ConnectionAbortedError ConnectionError ConnectionRefusedError ConnectionResetError DeprecationWarning EOFError Ellipsis EncodingWarning EnvironmentError Exception ExceptionGroup False FileExistsError FileNotFoundError FloatingPointError FutureWarning GeneratorExit IOError ImportError ImportWarning IndentationError IndexError InterruptedError IsADirectoryError KeyError KeyboardInterrupt LookupError MemoryError ModuleNotFoundError NameError None NotADirectoryError NotImplemented NotImplementedError OSError OverflowError PendingDeprecationWarning PermissionError ProcessLookupError PythonFinalizationError RecursionError ReferenceError ResourceWarning RuntimeError RuntimeWarning StopAsyncIteration StopIteration SyntaxError SyntaxWarning SystemError SystemExit TabError TimeoutError True TypeError UnboundLocalError UnicodeDecodeError UnicodeEncodeError UnicodeError UnicodeTranslateError UnicodeWarning UserWarning ValueError Warning WindowsError ZeroDivisionError abs aiter all anext any ascii bin bool breakpoint bytearray bytes callable chr classmethod compile complex copyright credits delattr dict dir divmod enumerate eval exec exit filter float format frozenset getattr globals hasattr hash help hex id input int isinstance issubclass iter len license list locals map max memoryview min next object oct open ord pow print property quit range repr reversed round set setattr slice sorted staticmethod str sum super tuple type vars zip _IncompleteInputError ImportCycleError frozendict sentinel \
    apply basestring buffer cmp coerce execfile file intern long raw_input reduce reload unichr unicode xrange StandardError \
    reveal_type reveal_locals _ ngettext get_ipython display get_config In Out dbutils spark sc";

/// Code that can define names which the file does not show.
const DYNAMIC: &[&str] = &[
    "globals()",
    "exec(",
    "execfile(",
    "_convert_(",
    "locals().update",
    "__builtins__",
    "builtins.",
    "__builtin__",
];

const MUTATORS: &[&str] = &[
    "append",
    "extend",
    "insert",
    "add",
    "update",
    "setdefault",
    "pop",
    "popitem",
    "remove",
    "discard",
    "clear",
    "sort",
    "reverse",
];

/// How many nodes of a function to search for changes of its parameters.
const MAX_NODES: usize = 20_000;

pub fn check(file: File, mistakes: &mut Vec<Mistake>) {
    if file.root.has_error() {
        return;
    }
    let mut names = Names::default();
    walk(file.root, |node, _| {
        match node.kind() {
            "identifier" => names.visit(file, node),
            "function_definition" => defaults(file, node, mistakes),
            // Python 2 has other rules.
            "wildcard_import" | "print_statement" | "exec_statement" => names.unclear = true,
            _ => {}
        }
        true
    });
    names.report(file, mistakes);
}

#[derive(Default)]
struct Names<'a> {
    bound: HashSet<&'a str>,
    used: Vec<(&'a str, Node<'a>)>,
    unclear: bool,
}

impl<'a> Names<'a> {
    fn visit(&mut self, file: File<'a>, node: Node<'a>) {
        let name = file.text(node);
        match role(node) {
            Role::Use => self.used.push((name, node)),
            Role::Binding => {
                self.bound.insert(name);
            }
            Role::Label => {}
        }
    }

    /// Reports the names that nothing in the whole file binds, whatever the scope, so that no
    /// unusual order of execution can make a report wrong.
    fn report(self, file: File, mistakes: &mut Vec<Mistake>) {
        if self.unclear || DYNAMIC.iter().any(|text| file.code.contains(text)) {
            return;
        }
        let builtins: HashSet<&str> = BUILTINS.split_whitespace().collect();
        let mut seen = HashSet::new();
        let missing: Vec<_> = self
            .used
            .into_iter()
            .filter(|(name, _)| {
                !self.bound.contains(name)
                    && !builtins.contains(name)
                    && !(name.starts_with("__") && name.ends_with("__"))
            })
            .collect();
        // A program that runs a script can define names for it, as SCons, Home Assistant and
        // Snakemake do. In a module, such a statement would fail on every import.
        if missing.iter().any(|(_, node)| is_top_level(*node)) {
            return;
        }
        for (name, node) in missing {
            let line = file.code[line_at(file.code, node.start_byte())].to_ascii_lowercase();
            let accepted = [
                "noqa",
                "undefined-variable",
                "name-defined",
                "type: ignore",
                "pyright: ignore",
            ]
            .iter()
            .any(|mark| line.contains(mark));
            if accepted || is_guarded(file, node) || is_shader(file, node) || !seen.insert(name) {
                continue;
            }
            mistakes.push(Mistake {
                rule: "undefined-name",
                range: node.byte_range(),
                message: format!("Nothing in this file defines or imports `{name}`; import it, or correct the name"),
            });
        }
    }
}

/// Whether the node is outside every function and class, with their decorators.
fn is_top_level(node: Node) -> bool {
    std::iter::successors(node.parent(), Node::parent).all(|parent| {
        !matches!(
            parent.kind(),
            "function_definition" | "class_definition" | "decorated_definition" | "lambda"
        )
    })
}

#[derive(PartialEq)]
enum Role {
    Use,
    Binding,
    /// A name that another object defines, such as an attribute.
    Label,
}

/// What an identifier does. A place that is not known to read a name counts as a binding.
fn role(node: Node) -> Role {
    let mut child = node;
    while let Some(parent) = child.parent() {
        let is = |field: &str| parent.child_by_field_name(field) == Some(child);
        return match parent.kind() {
            "attribute" if is("attribute") => Role::Label,
            "keyword_argument" if is("name") => Role::Label,
            "tuple" | "list" | "parenthesized_expression" | "list_splat" | "expression_list" => {
                child = parent;
                continue;
            }
            "assignment" | "augmented_assignment" | "for_statement" | "for_in_clause"
                if is("left") =>
            {
                Role::Binding
            }
            "named_expression" | "default_parameter" | "typed_default_parameter" if is("name") => {
                Role::Binding
            }
            "function_definition" | "class_definition" if is("name") => Role::Binding,
            "attribute"
            | "keyword_argument"
            | "assignment"
            | "augmented_assignment"
            | "for_statement"
            | "for_in_clause"
            | "named_expression"
            | "default_parameter"
            | "typed_default_parameter"
            | "call"
            | "argument_list"
            | "subscript"
            | "slice"
            | "binary_operator"
            | "comparison_operator"
            | "boolean_operator"
            | "not_operator"
            | "unary_operator"
            | "return_statement"
            | "expression_statement"
            | "if_statement"
            | "elif_clause"
            | "while_statement"
            | "if_clause"
            | "decorator"
            | "assert_statement"
            | "raise_statement"
            | "conditional_expression"
            | "await"
            | "interpolation"
            | "pair"
            | "set"
            | "list_comprehension"
            | "set_comprehension"
            | "dictionary_comprehension"
            | "generator_expression"
            | "dictionary_splat"
            | "yield"
            | "type"
            | "block" => Role::Use,
            "lambda" if is("body") => Role::Use,
            "with_item" if is("value") => Role::Use,
            "except_clause" if is("value") => Role::Use,
            _ => Role::Binding,
        };
    }
    Role::Binding
}

/// Whether the name is in a function that a decorator translates to another language.
fn is_shader(file: File, node: Node) -> bool {
    std::iter::successors(node.parent(), Node::parent)
        .filter(|parent| parent.kind() == "decorated_definition")
        .any(|parent| {
            code_children(parent)
                .iter()
                .any(|it| it.kind() == "decorator" && file.text(*it).contains("shader"))
        })
}

/// Whether the code expects that the name can be missing.
fn is_guarded(file: File, node: Node) -> bool {
    std::iter::successors(node.parent(), Node::parent)
        .filter(|parent| parent.kind() == "try_statement")
        .any(|parent| {
            code_children(parent).iter().any(|clause| {
                clause.kind() == "except_clause"
                    && clause.child_by_field_name("value").is_none_or(|value| {
                        ["NameError", "Exception"]
                            .iter()
                            .any(|it| file.text(value).contains(it))
                    })
            })
        })
}

/// Reports a mutable default value that the function changes and returns. One that it only changes
/// can keep state between calls on purpose.
fn defaults(file: File, function: Node, mistakes: &mut Vec<Mistake>) {
    let (Some(parameters), Some(body)) = (
        function.child_by_field_name("parameters"),
        function.child_by_field_name("body"),
    ) else {
        return;
    };
    for parameter in code_children(parameters) {
        let (Some(name), Some(value)) = (
            parameter.child_by_field_name("name"),
            parameter.child_by_field_name("value"),
        ) else {
            continue;
        };
        let name = file.text(name);
        let lower = name.to_ascii_lowercase();
        // A cache is shared between calls on purpose, and a private name keeps callers from it.
        let is_cache = name.starts_with('_')
            || ["cache", "memo", "seen", "state"]
                .iter()
                .any(|word| lower.contains(word));
        let is_mutable = matches!(value.kind(), "list" | "dictionary" | "set")
            || matches!(file.text(value), "list()" | "dict()" | "set()");
        if is_mutable
            && !is_cache
            && body.descendant_count() <= MAX_NODES
            && changes_and_returns(file, body, name)
        {
            mistakes.push(Mistake {
                rule: "mutable-argument-default",
                range: value.byte_range(),
                message: format!("Calls share this default value, which the function changes and returns; default `{name}` to `None` and create the value in the body"),
            });
        }
    }
}

fn changes_and_returns(file: File, body: Node, name: &str) -> bool {
    let mut changed = false;
    let mut returned = false;
    let mut replaced = false;
    walk(body, |node, _| {
        if node.kind() == "identifier" && file.text(node) == name {
            match role(node) {
                Role::Binding => replaced = true,
                Role::Use => {
                    changed |= is_changed(file, node);
                    returned |= node
                        .parent()
                        .is_some_and(|it| it.kind() == "return_statement");
                }
                Role::Label => {}
            }
        }
        !replaced
    });
    changed && returned && !replaced
}

fn is_changed(file: File, node: Node) -> bool {
    let Some(parent) = node.parent() else {
        return false;
    };
    let is_target = |target: Node| {
        target.parent().is_some_and(|owner| {
            matches!(owner.kind(), "assignment" | "augmented_assignment")
                && owner.child_by_field_name("left") == Some(target)
                || owner.kind() == "delete_statement"
        })
    };
    match parent.kind() {
        "attribute" => {
            let method = parent
                .child_by_field_name("attribute")
                .map_or("", |it| file.text(it));
            MUTATORS.contains(&method)
                && parent.parent().is_some_and(|call| {
                    call.kind() == "call" && call.child_by_field_name("function") == Some(parent)
                })
        }
        "subscript" => parent.child_by_field_name("value") == Some(node) && is_target(parent),
        _ => false,
    }
}
