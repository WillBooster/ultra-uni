//! Reads the syntax tree as the expressions that the layout distinguishes.

use crate::syntax::Node;

/// An expression or type. Some of them have no node of their own in the tree.
#[derive(Clone, Copy)]
pub enum Expression<'a> {
    Node(Node<'a>),
    /// The function of a call with type arguments: `f[int]` in `f[int](x)`.
    Instance(Node<'a>),
    /// The types of a union up to the second node: `a | b` in `a | b | c`.
    Union(Node<'a>, Node<'a>),
    /// The type of a variadic parameter with its dots.
    Variadic(Node<'a>),
    /// An embedded pointer in a struct type.
    Embedded(Node<'a>),
    /// `x.(type)` in the header of a type switch.
    TypeOf(Node<'a>),
}

pub enum Form<'a> {
    Name(&'a str),
    Literal(&'a str),
    Binary(Binary<'a>),
    Pair {
        key: Expression<'a>,
        colon: usize,
        value: Expression<'a>,
    },
    Star(Expression<'a>),
    Unary(&'static str, Expression<'a>),
    Parenthesized {
        content: Expression<'a>,
        close: usize,
    },
    Selector {
        operand: Expression<'a>,
        field: Node<'a>,
    },
    Assertion {
        operand: Expression<'a>,
        open: usize,
        target: Option<Expression<'a>>,
        close: usize,
    },
    Index {
        operand: Expression<'a>,
        indices: List<'a>,
    },
    Slice {
        operand: Expression<'a>,
        open: usize,
        bounds: Vec<Option<Expression<'a>>>,
        close: usize,
    },
    Call {
        function: Expression<'a>,
        arguments: List<'a>,
        /// Where the dots after the last argument are.
        dots: Option<usize>,
    },
    Composite {
        kind: Option<Expression<'a>>,
        elements: List<'a>,
    },
    Dots(Expression<'a>),
    Array {
        length: Length<'a>,
        element: Expression<'a>,
    },
    Struct(Node<'a>),
    Interface(Node<'a>),
    Function(Node<'a>),
    Map {
        key: Expression<'a>,
        value: Expression<'a>,
    },
    Channel {
        arrow: Option<usize>,
        receives_only: bool,
        value: Expression<'a>,
    },
}

pub enum Length<'a> {
    None,
    Dots,
    Value(Expression<'a>),
}

pub struct Binary<'a> {
    pub left: Expression<'a>,
    pub operator: &'static str,
    pub position: usize,
    pub right: Expression<'a>,
}

/// Expressions between brackets.
pub struct List<'a> {
    pub open: usize,
    pub items: Vec<Expression<'a>>,
    pub close: usize,
}

impl<'a> Expression<'a> {
    pub fn start(self) -> usize {
        match self {
            Self::Node(node)
            | Self::Instance(node)
            | Self::Union(node, _)
            | Self::Embedded(node) => node.start(),
            Self::Variadic(node) => token(node, "..."),
            Self::TypeOf(node) => field(node, "value").start(),
        }
    }

    pub fn end(self) -> usize {
        match self {
            Self::Node(node) | Self::Variadic(node) | Self::Union(_, node) => node.end(),
            Self::Instance(node) => field(node, "type_arguments").end(),
            Self::Embedded(node) => field(node, "type").end(),
            Self::TypeOf(node) => token(node, ")") + 1,
        }
    }

    /// Different for each expression of a file.
    pub fn key(self) -> u64 {
        let (node, variant) = match self {
            Self::Node(node) => (node, 0),
            Self::Instance(node) => (node, 1),
            Self::Variadic(node) => (node, 2),
            Self::Embedded(node) => (node, 3),
            Self::TypeOf(node) => (node, 4),
            Self::Union(_, last) => (last, 5),
        };
        node.index() as u64 | variant << 32
    }

    pub fn form(self) -> Form<'a> {
        match self {
            Self::Node(node) => form_of_node(node),
            Self::Instance(node) => Form::Index {
                operand: Self::Node(field(node, "function")),
                indices: list(field(node, "type_arguments")),
            },
            Self::Variadic(node) => Form::Dots(Self::Node(field(node, "type"))),
            Self::Embedded(node) => Form::Star(Self::Node(field(node, "type"))),
            Self::TypeOf(node) => Form::Assertion {
                operand: Self::Node(field(node, "value")),
                open: token(node, "("),
                target: None,
                close: token(node, ")"),
            },
            Self::Union(node, last) => {
                let bar = bar_before(last).expect("a union has a bar");
                let left = siblings_before(bar)
                    .find(|sibling| sibling.is_named() && !sibling.is_extra())
                    .expect("a union has a type before each bar");
                Form::Binary(Binary {
                    left: match bar_before(left) {
                        Some(_) => Self::Union(node, left),
                        None => Self::Node(left),
                    },
                    operator: "|",
                    position: bar.start(),
                    right: Self::Node(last),
                })
            }
        }
    }

    pub fn binary(self) -> Option<Binary<'a>> {
        if let Self::Node(node) = self
            && !matches!(
                node.kind(),
                "binary_expression" | "type_elem" | "type_constraint"
            )
        {
            return None;
        }
        match self.form() {
            Form::Binary(binary) => Some(binary),
            _ => None,
        }
    }

    /// The content of the parentheses around the whole expression, or the expression itself.
    pub fn without_parentheses(self) -> Self {
        let mut expression = self;
        while let Form::Parenthesized { content, .. } = expression.form() {
            expression = content;
        }
        expression
    }
}

impl<'a> From<Node<'a>> for Expression<'a> {
    fn from(node: Node<'a>) -> Self {
        Self::Node(node)
    }
}

fn form_of_node(node: Node) -> Form {
    let get = |name| Expression::Node(field(node, name));
    match node.kind() {
        "binary_expression" => {
            let operator = field(node, "operator");
            Form::Binary(Binary {
                left: get("left"),
                operator: static_operator(operator.kind()),
                position: operator.start(),
                right: get("right"),
            })
        }
        "type_elem" | "type_constraint" => {
            let last = node.code_children().last().expect("the node has a type");
            match bar_before(last) {
                Some(_) => Expression::Union(node, last).form(),
                None => Expression::Node(last).form(),
            }
        }
        "literal_element" => Expression::Node(only_child(node)).form(),
        "keyed_element" => Form::Pair {
            key: get("key"),
            colon: token(node, ":"),
            value: get("value"),
        },
        "pointer_type" => Form::Star(only_child(node).into()),
        "negated_type" => Form::Unary("~", only_child(node).into()),
        "unary_expression" => match field(node, "operator").kind() {
            "*" => Form::Star(get("operand")),
            operator => Form::Unary(static_operator(operator), get("operand")),
        },
        "parenthesized_expression" | "parenthesized_type" => Form::Parenthesized {
            content: only_child(node).into(),
            close: node.end() - 1,
        },
        "selector_expression" => Form::Selector {
            operand: get("operand"),
            field: field(node, "field"),
        },
        "qualified_type" => Form::Selector {
            operand: get("package"),
            field: field(node, "name"),
        },
        "type_assertion_expression" => Form::Assertion {
            operand: get("operand"),
            open: token(node, "("),
            target: Some(get("type")),
            close: node.end() - 1,
        },
        "index_expression" => Form::Index {
            operand: get("operand"),
            indices: List {
                open: token(node, "["),
                items: vec![get("index")],
                close: node.end() - 1,
            },
        },
        "generic_type" => Form::Index {
            operand: get("type"),
            indices: list(field(node, "type_arguments")),
        },
        "type_instantiation_expression" => Form::Index {
            operand: get("type"),
            indices: List {
                open: token(node, "["),
                items: node.code_children().skip(1).map(Into::into).collect(),
                close: node.end() - 1,
            },
        },
        "slice_expression" => {
            let colons = node.children().filter(|child| child.kind() == ":").count();
            let names = ["start", "end", "capacity"];
            Form::Slice {
                operand: get("operand"),
                open: token(node, "["),
                bounds: names[..=colons]
                    .iter()
                    .map(|name| node.field(name).map(Into::into))
                    .collect(),
                close: node.end() - 1,
            }
        }
        "call_expression" => {
            let mut arguments = list(field(node, "arguments"));
            let mut dots = None;
            if let Some(Expression::Node(last)) = arguments.items.last_mut()
                && last.kind() == "variadic_argument"
            {
                dots = Some(token(*last, "..."));
                *last = only_child(*last);
            }
            Form::Call {
                function: match node.field("type_arguments") {
                    Some(_) => Expression::Instance(node),
                    None => get("function"),
                },
                arguments,
                dots,
            }
        }
        "type_conversion_expression" => Form::Call {
            function: get("type"),
            arguments: List {
                open: node
                    .children()
                    .filter(|child| child.kind() == "(")
                    .map(Node::start)
                    .next()
                    .expect("a conversion has a parenthesis"),
                items: vec![get("operand")],
                close: node.end() - 1,
            },
            dots: None,
        },
        "composite_literal" => Form::Composite {
            kind: Some(get("type")),
            elements: list(field(node, "body")),
        },
        "literal_value" => Form::Composite {
            kind: None,
            elements: list(node),
        },
        "array_type" => Form::Array {
            length: Length::Value(get("length")),
            element: get("element"),
        },
        "implicit_length_array_type" => Form::Array {
            length: Length::Dots,
            element: get("element"),
        },
        "slice_type" => Form::Array {
            length: Length::None,
            element: get("element"),
        },
        "struct_type" => Form::Struct(node),
        "interface_type" => Form::Interface(node),
        "function_type" | "func_literal" => Form::Function(node),
        "map_type" => Form::Map {
            key: get("key"),
            value: get("value"),
        },
        "channel_type" => {
            let value = field(node, "value");
            let receives_only = starts_with_arrow(node) && !is_arrow_of_parent(node);
            let arrow = if starts_with_arrow(node) {
                None
            } else {
                node.children().find(|child| child.kind() == "<-")
            };
            let of_value = || (!receives_only && starts_with_arrow(value)).then(|| value.start());
            Form::Channel {
                arrow: arrow.map(Node::start).or_else(of_value),
                receives_only,
                value: value.into(),
            }
        }
        "int_literal"
        | "float_literal"
        | "imaginary_literal"
        | "rune_literal"
        | "interpreted_string_literal"
        | "raw_string_literal" => Form::Literal(node.text()),
        _ => Form::Name(node.text()),
    }
}

fn list(node: Node) -> List {
    List {
        open: node.start(),
        items: node.code_children().map(Into::into).collect(),
        close: node.end() - 1,
    }
}

pub fn field<'a>(node: Node<'a>, name: &str) -> Node<'a> {
    node.field(name).expect("the grammar requires the field")
}

pub fn only_child(node: Node) -> Node {
    node.code_children().next().expect("the node has a child")
}

fn starts_with_arrow(node: Node) -> bool {
    node.kind() == "channel_type" && node.first_child().is_some_and(|child| child.kind() == "<-")
}

/// Go gives an arrow to the leftmost `chan` that can take it, so `chan<- chan T` sends channels.
/// The grammar gives it to the second `chan`.
fn is_arrow_of_parent(node: Node) -> bool {
    let mut parent = node.parent();
    while let Some(channel) = parent.filter(|&parent| starts_with_arrow(parent)) {
        parent = channel.parent();
    }
    parent.is_some_and(|parent| {
        parent.kind() == "channel_type" && !parent.children().any(|child| child.kind() == "<-")
    })
}

fn bar_before(node: Node) -> Option<Node> {
    siblings_before(node).find(|sibling| sibling.kind() == "|")
}

pub fn siblings_before(node: Node) -> impl Iterator<Item = Node> {
    std::iter::successors(node.previous_sibling(), |node| node.previous_sibling())
}

/// Where the token `text` of `node` starts.
pub fn token(node: Node, text: &str) -> usize {
    node.children()
        .find(|child| child.kind() == text)
        .expect("the grammar requires the token")
        .start()
}

/// The same text, which is one of a few.
pub fn static_operator(text: &str) -> &'static str {
    const OPERATORS: [&str; 34] = [
        "+", "-", "*", "/", "%", "&", "|", "^", "<<", ">>", "&^", "&&", "||", "<-", "==", "<", ">",
        "!=", "<=", ">=", "!", "=", ":=", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=",
        ">>=", "&^=",
    ];
    OPERATORS
        .into_iter()
        .find(|operator| *operator == text)
        .expect("the operator is known")
}

pub fn precedence(operator: &str) -> u8 {
    match operator {
        "||" => 1,
        "&&" => 2,
        "==" | "!=" | "<" | "<=" | ">" | ">=" => 3,
        "+" | "-" | "|" | "^" => 4,
        _ => 5,
    }
}
