//! Prints expressions and types.

// code-gauge-allow-file fileNcss -- the parts share the state of one printer

use super::{
    output::{NOT_ONE_LINE, Printer, Space},
    tree::{Binary, Expression, Form, Length, List, field, precedence},
};
use crate::syntax::Node;

/// Up to this length, keys line up however much their lengths differ.
const SHORT_KEY: usize = 40;

/// How a list of expressions relates to the code around it.
#[derive(Clone, Copy, Default)]
pub struct ListStyle {
    /// Whether a comma follows the last item if the line ends after it.
    pub ends_with_comma: bool,
    /// Whether the lines after the first one have the indentation of the first one.
    pub is_flush: bool,
}

/// A part of an expression that follows its operand.
struct Suffix<'a> {
    form: Form<'a>,
    depth: usize,
}

/// The sizes of the keys that share a column. A size of 0 is a key that has no part in it.
#[derive(Default)]
struct KeySizes {
    last: usize,
    logarithms: f64,
    count: u32,
}

impl KeySizes {
    /// Whether a key of `size` is so much longer or shorter that it starts a new column. A long key
    /// would otherwise move the values of short ones far away.
    fn differ_from(&self, size: usize) -> bool {
        if self.last == 0 || size == 0 {
            return true;
        }
        if self.count == 0 || self.last <= SHORT_KEY && size <= SHORT_KEY {
            return false;
        }
        let mean = rough_power_of_2(self.logarithms / f64::from(self.count));
        let ratio = size as f64 / mean;
        2.5 * ratio <= 1.0 || 2.5 <= ratio
    }

    fn add(&mut self, size: usize) {
        self.last = size;
        if size > 0 {
            self.logarithms += rough_log_2(size as f64);
            self.count += 1;
        }
    }

    fn clear(&mut self) {
        self.logarithms = 0.0;
        self.count = 0;
    }
}

/// What decides the spaces in a chain of binary operators.
#[derive(Clone, Copy, Default)]
struct Mix {
    has_sums: bool,
    has_products: bool,
    /// The precedence of the tightest operator that needs a space, so that it does not join the
    /// operator after it.
    needs_space: u8,
}

impl Mix {
    fn merge(self, other: Self) -> Self {
        Self {
            has_sums: self.has_sums || other.has_sums,
            has_products: self.has_products || other.has_products,
            needs_space: self.needs_space.max(other.needs_space),
        }
    }

    /// The precedence from which on operators have no spaces around them. `depth` is 1 for a whole
    /// expression, and more inside of another one.
    fn first_tight(self, depth: usize) -> u8 {
        match (self.needs_space, self.has_sums && self.has_products, depth) {
            (1.., _, _) => self.needs_space + 1,
            (_, true, 1) => 5,
            (_, false, 1) => 6,
            _ => 4,
        }
    }
}

impl<'a> Printer<'a> {
    /// The length of `expression` on one line, or [`NOT_ONE_LINE`].
    pub fn size(&self, expression: Expression<'a>) -> usize {
        self.measure(expression.key(), |printer| {
            printer.expression(expression, 1);
        })
    }

    pub fn measure(&self, key: u64, print: impl FnOnce(&mut Self)) -> usize {
        if let Some(&size) = self.file.sizes.borrow().get(&key) {
            return size;
        }
        // Does not call this again for the same key, because code does not contain itself.
        let mut printer = self.for_measuring();
        print(&mut printer);
        let size = printer.length();
        self.file.sizes.borrow_mut().insert(key, size);
        size
    }

    /// `depth` is 1 for a whole expression, and grows where operators should look tighter.
    pub fn expression(&mut self, expression: Expression<'a>, depth: usize) {
        self.nested(|printer| {
            printer.at(expression.start());
            if let Some(binary) = expression.binary() {
                printer.binary(binary, depth);
            } else {
                printer.operand(expression, depth);
            }
        });
    }

    // code-gauge-allow functionNcss -- one loop replaces recursion over a chain
    fn binary(&mut self, top: Binary<'a>, depth: usize) {
        // Long chains nest deeply on the left.
        let mut chain = vec![top];
        while let Some(binary) = chain[chain.len() - 1].left.binary() {
            chain.push(binary);
        }
        let mut mix = Mix::default();
        let mut mixes: Vec<Mix> = chain
            .iter()
            .rev()
            .map(|binary| {
                mix = mix.merge(own_mix(binary));
                mix
            })
            .collect();
        mixes.reverse();
        let mut depth = depth;
        let mut first_tight = Vec::with_capacity(chain.len());
        let mut depths = Vec::with_capacity(chain.len());
        for (index, binary) in chain.iter().enumerate() {
            if index > 0 && precedence(chain[index - 1].operator) != precedence(binary.operator) {
                depth += 1;
            }
            depths.push(depth);
            first_tight.push(mixes[index].first_tight(depth));
        }
        self.expression(chain[chain.len() - 1].left, depth + 1);
        for (index, binary) in chain.iter().enumerate().rev() {
            let is_spaced = precedence(binary.operator) < first_tight[index];
            if is_spaced {
                self.space(Space::Blank);
            }
            let left_line = self.is_at_line();
            let right_line = self.line_of(binary.right.start());
            self.at(binary.position);
            self.punctuation(binary.operator);
            let breaks = left_line != right_line
                && self.break_to(right_line, 1, Some(Space::Indent), true) > 0;
            if is_spaced && !breaks {
                self.space(Space::Blank);
            }
            self.expression(binary.right, depths[index] + 1);
            if breaks {
                self.space(Space::Dedent);
            }
        }
    }

    /// An expression that is not a binary one.
    // code-gauge-allow functionNcss -- one loop replaces recursion over a chain
    fn operand(&mut self, expression: Expression<'a>, depth: usize) {
        // Long chains of calls nest deeply too.
        let mut suffixes = Vec::new();
        let mut base = expression;
        let mut form = expression.form();
        let mut inner_depth = depth;
        loop {
            let (operand, depth) = match &form {
                Form::Selector { operand, .. } | Form::Assertion { operand, .. } => {
                    (*operand, inner_depth)
                }
                Form::Index { operand, .. } | Form::Slice { operand, .. } => (*operand, 1),
                Form::Call {
                    function,
                    arguments,
                    ..
                } => (
                    *function,
                    inner_depth + usize::from(arguments.items.len() > 1),
                ),
                _ => break,
            };
            let own_depth = if matches!(form, Form::Call { .. }) {
                depth
            } else {
                inner_depth
            };
            suffixes.push(Suffix {
                form,
                depth: own_depth,
            });
            inner_depth = depth;
            base = operand;
            form = base.form();
        }
        if let Form::Binary(binary) = form {
            self.binary(binary, inner_depth);
        } else {
            self.base(base, form, inner_depth);
        }
        let mut is_indented = false;
        while let Some(suffix) = suffixes.pop() {
            let is_called = matches!(
                suffixes.last(),
                Some(Suffix {
                    form: Form::Call { .. },
                    ..
                })
            );
            is_indented = self.suffix(suffix, is_called, is_indented);
        }
    }

    /// Returns whether the code after it is indented, as the arguments of a method on a line of
    /// its own.
    // code-gauge-allow functionNcss -- one arm per kind of suffix
    fn suffix(&mut self, suffix: Suffix<'a>, is_called: bool, is_indented: bool) -> bool {
        let depth = suffix.depth;
        match suffix.form {
            Form::Selector { field, .. } => {
                self.punctuation(".");
                let breaks = self.is_at_line() < self.line_of(field.start());
                if breaks {
                    self.space(Space::Indent);
                    self.space(Space::Line);
                }
                self.at(field.start());
                self.name(field.text());
                if breaks && !is_called {
                    self.space(Space::Dedent);
                }
                return breaks && is_called;
            }
            Form::Assertion {
                open,
                target,
                close,
                ..
            } => {
                self.punctuation(".");
                self.at(open);
                self.punctuation("(");
                match target {
                    Some(target) => self.expression(target, 1),
                    None => self.punctuation("type"),
                }
                self.at(close);
                self.punctuation(")");
            }
            Form::Index { indices, .. } => {
                self.at(indices.open);
                self.punctuation("[");
                if let [index] = indices.items[..] {
                    self.expression(index, depth + 1);
                } else {
                    self.enclosed_list(&indices, depth + 1);
                }
                self.at(indices.close);
                self.punctuation("]");
            }
            Form::Slice {
                open,
                bounds,
                close,
                ..
            } => {
                self.at(open);
                self.punctuation("[");
                self.bounds(&bounds, depth);
                self.at(close);
                self.punctuation("]");
            }
            Form::Call {
                arguments, dots, ..
            } => {
                self.arguments(&arguments, dots, depth);
                if is_indented {
                    self.space(Space::Dedent);
                }
            }
            _ => unreachable!("other forms have no operand"),
        }
        false
    }

    fn bounds(&mut self, bounds: &[Option<Expression<'a>>], depth: usize) {
        let written = bounds.iter().flatten();
        let is_spaced = depth <= 1
            && written.clone().count() > 1
            && written.clone().any(|bound| bound.binary().is_some());
        for (index, bound) in bounds.iter().enumerate() {
            if index > 0 {
                if is_spaced && bounds[index - 1].is_some() {
                    self.space(Space::Blank);
                }
                self.punctuation(":");
                if is_spaced && bound.is_some() {
                    self.space(Space::Blank);
                }
            }
            if let Some(bound) = bound {
                self.expression(*bound, depth + 1);
            }
        }
    }

    fn arguments(&mut self, list: &List<'a>, dots: Option<usize>, depth: usize) {
        self.at(list.open);
        self.punctuation("(");
        if let Some(dots) = dots {
            let style = ListStyle::default();
            self.list(Some(list.open), &list.items, depth, style, Some(dots));
            self.at(dots);
            self.punctuation("...");
            if self.line_of(dots) < self.line_of(list.close) {
                self.punctuation(",");
                self.space(Space::Section);
            }
        } else {
            self.enclosed_list(list, depth);
        }
        self.at(list.close);
        self.punctuation(")");
    }

    /// An expression without an operand before its other parts.
    fn base(&mut self, expression: Expression<'a>, form: Form<'a>, depth: usize) {
        self.at(expression.start());
        match form {
            Form::Name(text) => self.name(text),
            Form::Literal(text) => self.literal(&normalized_number(text)),
            Form::Pair { key, colon, value } => {
                self.expression(key, 1);
                self.at(colon);
                self.punctuation(":");
                self.space(Space::Blank);
                self.expression(value, 1);
            }
            Form::Star(operand) => {
                self.punctuation("*");
                self.expression(operand, 1);
            }
            Form::Unary(operator, operand) => {
                self.punctuation(operator);
                self.expression(operand, depth);
            }
            Form::Parenthesized { content, close } => {
                if matches!(content.form(), Form::Parenthesized { .. }) {
                    self.expression(content, depth);
                    return;
                }
                self.punctuation("(");
                self.expression(content, depth.saturating_sub(1).max(1));
                self.at(close);
                self.punctuation(")");
            }
            Form::Composite { kind, elements } => self.composite(kind, &elements, depth),
            Form::Dots(element) => {
                self.punctuation("...");
                self.expression(element, 1);
            }
            Form::Array { length, element } => {
                self.punctuation("[");
                match length {
                    Length::None => {}
                    Length::Dots => self.punctuation("..."),
                    Length::Value(length) => self.expression(length, 1),
                }
                self.punctuation("]");
                self.expression(element, 1);
            }
            Form::Struct(node) => self.structure(node),
            Form::Interface(node) => self.interface(node),
            Form::Function(node) => self.function(node),
            Form::Map { key, value } => {
                self.punctuation("map");
                self.punctuation("[");
                self.expression(key, 1);
                self.punctuation("]");
                self.expression(value, 1);
            }
            Form::Channel {
                arrow,
                receives_only,
                value,
            } => {
                if receives_only {
                    self.punctuation("<-");
                    self.punctuation("chan");
                } else {
                    self.punctuation("chan");
                    if let Some(arrow) = arrow {
                        self.at(arrow);
                        self.punctuation("<-");
                    }
                }
                self.space(Space::Blank);
                self.expression(value, 1);
            }
            Form::Binary(_)
            | Form::Selector { .. }
            | Form::Assertion { .. }
            | Form::Index { .. }
            | Form::Slice { .. }
            | Form::Call { .. } => unreachable!("the callers print these"),
        }
    }

    fn function(&mut self, node: Node<'a>) {
        self.punctuation("func");
        let start = self.column - "func".len();
        self.signature(node);
        if let Some(body) = node.field("body") {
            let header = self.length_since(node.start(), start);
            self.function_body(header, Space::Blank, body);
        }
    }

    fn composite(&mut self, kind: Option<Expression<'a>>, elements: &List<'a>, depth: usize) {
        if let Some(kind) = kind {
            self.expression(kind, depth);
        }
        self.literal_depth += 1;
        self.at(elements.open);
        self.punctuation("{");
        self.enclosed_list(elements, 1);
        // Indents comments in an empty literal.
        self.space(Space::Indent);
        self.space(Space::Dedent);
        self.note_opening();
        // A line break after a comment would need a comma before it.
        self.keeps_comment_line = true;
        self.keeps_comment_space = !elements.items.is_empty();
        self.at(elements.close);
        self.punctuation("}");
        self.keeps_comment_line = false;
        self.keeps_comment_space = false;
        self.literal_depth -= 1;
    }

    fn enclosed_list(&mut self, list: &List<'a>, depth: usize) {
        let style = ListStyle {
            ends_with_comma: true,
            is_flush: false,
        };
        self.list(Some(list.open), &list.items, depth, style, Some(list.close));
    }

    /// Prints `items` with the line breaks that the source has between them. `previous` and `next`
    /// are where the tokens around the list are.
    pub fn list(
        &mut self,
        previous: Option<usize>,
        items: &[Expression<'a>],
        depth: usize,
        style: ListStyle,
        next: Option<usize>,
    ) {
        let (Some(first), Some(last)) = (items.first(), items.last()) else {
            return;
        };
        let previous_line = previous.map(|offset| self.line_of(offset));
        let first_line = self.line_of(first.start());
        let last_line = self.line_of(last.end() - 1);
        if previous_line == Some(first_line) && first_line == last_line {
            self.one_line_list(items, depth);
            return;
        }
        // Indents before the first break.
        let mut indent = (!style.is_flush).then_some(Space::Indent);
        let mut is_indented = false;
        // The item after which the line broke last.
        let mut last_break = None;
        if previous_line.is_some_and(|line| line < first_line)
            && self.break_to(first_line, 0, indent, true) > 0
        {
            is_indented = true;
            indent = None;
            last_break = Some(0);
        }
        let mut keys = KeySizes::default();
        let mut line_before = previous_line.unwrap_or(0);
        for (index, item) in items.iter().enumerate() {
            let line = self.line_of(item.start());
            let pair = match item.form_if_pair() {
                Some(Form::Pair { key, colon, value }) => Some((key, colon, value)),
                _ => None,
            };
            let size = if previous.is_none() || next.is_none() {
                0
            } else {
                match (self.size(*item), pair) {
                    (NOT_ONE_LINE.., _) => 0,
                    (_, Some((key, ..))) => self.size(key),
                    (size, None) => size,
                }
            };
            let ends_columns = keys.differ_from(size);
            let needs_break = 0 < line_before && line_before < line;
            if index > 0 {
                if !needs_break {
                    self.at(item.start());
                }
                self.punctuation(",");
                let mut breaks = 0;
                if needs_break {
                    let shares_line = last_break.map_or(0, |last| last + 1) < index;
                    breaks = self.break_to(line, 0, indent, ends_columns || shares_line);
                    if breaks > 0 {
                        is_indented = true;
                        indent = None;
                        last_break = Some(index);
                    }
                    if breaks > 1 {
                        keys.clear();
                    }
                }
                if breaks == 0 {
                    self.space(Space::Blank);
                }
            }
            match pair {
                Some((key, colon, value)) if items.len() > 1 && size > 0 && needs_break => {
                    self.expression(key, 1);
                    self.at(colon);
                    self.punctuation(":");
                    self.space(Space::Column);
                    self.expression(value, 1);
                }
                _ => self.expression(*item, depth),
            }
            keys.add(size);
            line_before = line;
        }
        let ends_line = next.is_some_and(|next| self.is_at_line() < self.line_of(next));
        let has_comma = style.ends_with_comma && ends_line;
        if has_comma {
            self.punctuation(",");
        }
        if is_indented && !style.is_flush {
            self.space(Space::Dedent);
        }
        if has_comma {
            self.space(Space::Section);
        }
    }

    fn one_line_list(&mut self, items: &[Expression<'a>], depth: usize) {
        for (index, item) in items.iter().enumerate() {
            if index > 0 {
                self.at(item.start());
                self.punctuation(",");
                self.space(Space::Blank);
            }
            self.expression(*item, depth);
        }
    }
}

impl<'a> Expression<'a> {
    fn form_if_pair(self) -> Option<Form<'a>> {
        match self {
            Self::Node(node) if node.kind() == "keyed_element" => Some(self.form()),
            _ => None,
        }
    }
}

/// What `binary` adds to the operators on its left.
fn own_mix(binary: &Binary) -> Mix {
    let own = precedence(binary.operator);
    let mut mix = Mix {
        has_sums: own == 4,
        has_products: own == 5,
        needs_space: 0,
    };
    if let Some(right) = binary.right.binary() {
        let left = right.left.binary().map(|left| own_mix(&left));
        return mix.merge(own_mix(&right)).merge(left.unwrap_or_default());
    }
    let next = match binary.right {
        Expression::Node(node) => match node.kind() {
            "unary_expression" => field(node, "operator").kind(),
            "pointer_type" => "*",
            _ => "",
        },
        _ => "",
    };
    mix.needs_space = match (binary.operator, next) {
        ("/", "*") | ("&", "&" | "^") => 5,
        ("+", "+") | ("-", "-") => 4,
        _ => 0,
    };
    mix
}

/// Numbers have lower-case letters except for their hexadecimal digits, and imaginary integers no
/// leading zeros.
pub fn normalized_number(text: &str) -> std::borrow::Cow<'_, str> {
    let bytes = text.as_bytes();
    if bytes.len() < 2 || !(bytes[0].is_ascii_digit() || bytes[0] == b'.') {
        return text.into();
    }
    let prefix = text[..2].to_ascii_lowercase();
    match prefix.as_str() {
        "0x" => (prefix + &text[2..].replace('P', "p")).into(),
        "0o" | "0b" => (prefix + &text[2..]).into(),
        _ if text.contains('E') => text.replace('E', "e").into(),
        _ if text.ends_with('i') && !text.contains(['.', 'e']) => {
            match text.trim_start_matches(['0', '_']) {
                "i" => "0i".into(),
                digits => digits.into(),
            }
        }
        _ => text.into(),
    }
}

/// Exact enough to compare lengths, and the same on every machine.
fn rough_log_2(value: f64) -> f64 {
    let exponent = value.log2().floor() as i32 + 1;
    let fraction = value / f64::from(exponent).exp2();
    f64::from(exponent) + 2.0 * (fraction - 1.0)
}

fn rough_power_of_2(value: f64) -> f64 {
    let whole = value.floor();
    (1.0 + value - whole) * whole.exp2()
}
