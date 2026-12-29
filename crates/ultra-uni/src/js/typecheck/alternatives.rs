use std::rc::Rc;

use super::Type;

impl<'a> Type<'a> {
    pub(super) fn absent(&self) -> bool {
        matches!(self, Self::Atom("null" | "undefined" | "void"))
    }

    pub(super) fn split_boolean(&self) -> Self {
        use Type::*;
        Type::union(self.choices().iter().flat_map(|part| match part {
            Atom("boolean") => vec![Literal("boolean", "true"), Literal("boolean", "false")],
            _ => vec![part.clone()],
        }))
    }

    pub(super) fn has_only_units(&self) -> bool {
        self.choices()
            .iter()
            .all(|part| part.absent() || matches!(part, Self::Literal(..) | Self::Atom("boolean")))
    }

    pub(super) fn without_null(self) -> Self {
        self.map_alternatives(|item| {
            if item.absent() {
                Self::Atom("never")
            } else {
                item
            }
        })
    }

    pub(super) fn when(self, truth: bool) -> Self {
        use Type::*;
        self.map_alternatives(|item| match (item, truth) {
            (Atom("string"), false) => Literal("string", ""),
            (Atom("number"), false) => Literal("number", "0"),
            (Atom("boolean"), false) => Literal("boolean", "false"),
            (Atom("unknown"), true) => Opaque,
            (value, _) if value.truth().is_some_and(|known| known != truth) => Atom("never"),
            (value, _) => value,
        })
    }

    /// Whether the type is an intersection that is compatible with everything because of one part.
    pub(super) fn has_unknown_part(&self) -> bool {
        matches!(self, Self::Intersection(parts) if parts.iter().any(Self::unknown))
    }

    fn map_alternatives(self, project: impl Fn(Self) -> Self) -> Self {
        match self {
            Self::Union(items) => Self::union(items.iter().cloned().map(project)),
            other => project(other),
        }
    }

    pub(super) fn truth(&self) -> Option<bool> {
        use Type::*;
        match self {
            Literal("boolean", text) => Some(*text == "true"),
            Literal("string", text) => Some(!text.is_empty()),
            Literal("number", text) => text.parse::<f64>().ok().map(|n| n != 0.0),
            Shape(_)
            | Class(_)
            | Applied(_, _)
            | Function(_)
            | Module(_)
            | Dictionary(_)
            | Array(_)
            | Tuple(_)
            | Promise(_)
            | PromiseLike(_)
            | Generator(_)
            | Iteration(_)
            | Augmented(_)
            | Window
            | Atom("object" | "symbol") => Some(true),
            Intersection(parts) if parts.iter().any(|part| part.truth() == Some(true)) => {
                Some(true)
            }
            Union(parts) => {
                let truth = parts.first()?.truth();
                truth.filter(|_| parts.iter().all(|part| part.truth() == truth))
            }
            item if item.absent() => Some(false),
            _ => None,
        }
    }

    pub(super) fn can_be_null(&self) -> bool {
        match self {
            Self::Union(items) => items.iter().any(Self::absent),
            item => item.absent(),
        }
    }

    pub(super) fn accepts_void(&self) -> bool {
        match self {
            Self::Union(parts) => parts.iter().any(|part| matches!(part, Self::Atom("void"))),
            Self::Atom("void") => true,
            _ => false,
        }
    }

    pub(super) fn optional(self) -> Self {
        Self::union([self, Self::Atom("undefined")])
    }

    pub(super) fn alternatives(types: impl IntoIterator<Item = Self>) -> Self {
        let mut dynamic = false;
        let mut seen = Vec::new();
        let distinct = types.into_iter().filter(|ty| {
            if seen.iter().any(|prior| ty.same_evidence(prior)) {
                return false;
            }
            if seen.len() < 128 {
                seen.push(ty.clone());
            }
            true
        });
        let result = Self::union(distinct.inspect(|ty| {
            dynamic |= match ty {
                Self::Union(parts) => {
                    parts.iter().any(|part| matches!(part, Self::Opaque))
                        && (parts.iter()).all(|part| matches!(part, Self::Opaque) || part.absent())
                }
                Self::Opaque => true,
                _ => false,
            };
        }));
        if !dynamic {
            return result;
        }
        if let Self::Union(parts) = &result
            && parts
                .iter()
                .any(|ty| !matches!(ty, Self::Opaque) && !ty.absent())
        {
            Self::union(
                std::iter::once(Self::Opaque).chain(parts.iter().filter(|ty| ty.absent()).cloned()),
            )
        } else {
            result
        }
    }

    /// The type of a member that an intersection declares both ways.
    pub(super) fn meet(self, other: Self) -> Self {
        // Neither says what the other one lacks.
        if self.unknown() {
            return self;
        }
        if other.unknown() {
            return other;
        }
        if let (Self::Array(a), Self::Array(b)) = (&self, &other) {
            return Self::Array(Rc::new((**a).clone().meet((**b).clone())));
        }
        let mut others = (other.choices().iter())
            .filter(|part| !part.absent())
            .peekable();
        let is_narrower = others.peek().is_some() && others.all(|part| self.holds(part));
        let is_object =
            |part: &Self| part.absent() || matches!(part, Self::Shape(_) | Self::Applied(..));
        let is_wider = (self.choices().iter()).all(|part| part.absent() || other.holds(part));
        if !is_narrower && !is_wider && self.choices().iter().chain(other.choices()).all(is_object)
        {
            let shared = (self.choices().iter())
                .filter(|part| part.absent() && other.holds(part))
                .cloned()
                .collect::<Vec<_>>();
            let both = [self.without_null(), other.without_null()];
            return Self::union(std::iter::once(Self::intersection(both.into())).chain(shared));
        }
        let values = if is_narrower {
            &other
        } else if is_wider {
            &self
        } else {
            return Self::Opaque;
        };
        Self::union(
            (values.choices().iter())
                .filter(|part| !part.absent() || self.holds(part) && other.holds(part))
                .cloned(),
        )
    }

    /// Whether the part, or what it is a literal of, is one of the alternatives.
    fn holds(&self, part: &Self) -> bool {
        (self.choices().iter())
            .any(|item| item.same_evidence(part) || item.same_evidence(&part.wide()))
    }

    pub(super) fn same_evidence(&self, other: &Self) -> bool {
        use Type::*;
        match (self, other) {
            (Shape(a), Shape(b))
            | (Class(a), Class(b))
            | (Function(a), Function(b))
            | (Parameter(a), Parameter(b))
            | (Module(a), Module(b))
            | (Augmented(a), Augmented(b)) => a == b,
            (Applied(a, args), Applied(b, other_args)) => a == b && Rc::ptr_eq(args, other_args),
            (Dictionary(a), Dictionary(b))
            | (Array(a), Array(b))
            | (Promise(a), Promise(b))
            | (PromiseLike(a), PromiseLike(b)) => Rc::ptr_eq(a, b) || a.same_evidence(b),
            (Union(a), Union(b)) | (Tuple(a), Tuple(b)) | (Intersection(a), Intersection(b)) => {
                Rc::ptr_eq(a, b)
            }
            (Atom(a), Atom(b)) => a == b,
            (Literal(a, x), Literal(b, y)) => a == b && x == y,
            (Window, Window) => true,
            _ => false,
        }
    }

    pub(super) fn choices(&self) -> &[Self] {
        match self {
            Self::Union(items) => items,
            other => std::slice::from_ref(other),
        }
    }

    pub(super) fn union(types: impl IntoIterator<Item = Self>) -> Self {
        let mut combined = Vec::new();
        for ty in types {
            match ty {
                Self::Atom("any") => return Self::Atom("any"),
                Self::Atom("never") => continue,
                Self::Union(choices) => combined.extend(choices.iter().cloned()),
                other => combined.push(other),
            }
            // A sequence of conditional expressions can double the number of paths at each step.
            if combined.len() > 128 {
                return Self::Opaque;
            }
        }
        match combined.len() {
            0 => Self::Atom("never"),
            1 => combined.pop().unwrap_or(Self::Opaque),
            _ if within_branch_limit(&combined) => Self::Union(combined.into()),
            _ => Self::Opaque,
        }
    }

    pub(super) fn intersection(parts: Rc<[Self]>) -> Self {
        if within_branch_limit(&parts) {
            Self::Intersection(parts)
        } else {
            Self::Opaque
        }
    }
}

// A shared alias costs one visit per use when a guard rebuilds the alternatives.
fn within_branch_limit(parts: &[Type]) -> bool {
    fn visit(parts: &[Type], remaining: &mut usize) -> bool {
        let Some(left) = remaining.checked_sub(parts.len()) else {
            return false;
        };
        *remaining = left;
        parts.iter().all(|part| match part {
            Type::Union(items) | Type::Intersection(items) => visit(items, remaining),
            _ => true,
        })
    }
    visit(parts, &mut 512)
}

/// The parts of an intersection and of those in it, unless there are too many.
pub(super) fn flat_parts<'t, 'a>(parts: &'t [Type<'a>]) -> Option<Vec<&'t Type<'a>>> {
    let mut flat = Vec::new();
    let mut pending: Vec<_> = parts.iter().rev().collect();
    while let Some(part) = pending.pop() {
        match part {
            Type::Intersection(inner) => pending.extend(inner.iter().rev()),
            _ => flat.push(part),
        }
        if flat.len() + pending.len() > 256 {
            return None;
        }
    }
    Some(flat)
}
