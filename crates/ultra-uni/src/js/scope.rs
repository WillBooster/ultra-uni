//! Scopes, the symbols they declare, and the references that resolve to them.

use std::collections::HashMap;

use super::ast::{Ast, F, Id, K};

pub type SymbolId = usize;

/// How many declarations of one name to look at for each of its uses.
pub const MAX_DECLARATIONS: usize = 100;

/// What a symbol is, as bits because declarations of one name merge (e.g., a class and a namespace).
pub mod flag {
    pub const VAR: u16 = 1;
    pub const LET: u16 = 1 << 1;
    pub const CONST: u16 = 1 << 2;
    pub const FUNCTION: u16 = 1 << 3;
    pub const CLASS: u16 = 1 << 4;
    pub const IMPORT: u16 = 1 << 5;
    pub const PARAM: u16 = 1 << 6;
    pub const CATCH: u16 = 1 << 7;
    pub const INTERFACE: u16 = 1 << 8;
    pub const TYPE_ALIAS: u16 = 1 << 9;
    pub const ENUM: u16 = 1 << 10;
    pub const NAMESPACE: u16 = 1 << 11;
    pub const TYPE_PARAM: u16 = 1 << 12;
    pub const ENUM_MEMBER: u16 = 1 << 13;
    /// The name of a function or class expression, visible only inside it.
    pub const SELF_NAME: u16 = 1 << 14;
    pub const VARIABLE: u16 = VAR | LET | CONST;
    /// Names that a type position can refer to.
    const TYPES: u16 =
        CLASS | IMPORT | INTERFACE | TYPE_ALIAS | ENUM | NAMESPACE | TYPE_PARAM | ENUM_MEMBER;
    /// Names that an expression cannot refer to.
    const TYPE_ONLY: u16 = INTERFACE | TYPE_ALIAS | TYPE_PARAM;

    pub fn visible(flags: u16, access: super::Access) -> bool {
        match access {
            super::Access::Type => flags & TYPES != 0,
            super::Access::Any => true,
            super::Access::Namespace => flags & (IMPORT | NAMESPACE | ENUM) != 0,
            _ => flags & !TYPE_ONLY != 0,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Access {
    Read,
    Write,
    ReadWrite,
    Type,
    /// An exported name, which may be a value or a type.
    Any,
    /// The first name of a qualified type, as in `a.B`.
    Namespace,
    /// The name in `typeof x` of a type, which reads nothing at run time.
    TypeOf,
}

pub struct Decl {
    /// The declared name.
    pub name: Id,
    /// The declaring node, such as a `variable_declarator`, a parameter, or a function.
    pub node: Id,
}

pub struct Symbol<'a> {
    pub name: &'a str,
    pub flags: u16,
    pub scope: u32,
    pub decls: Vec<Decl>,
    pub refs: Vec<usize>,
    /// Whether anything assigns to it after its declaration.
    pub written: bool,
}

pub struct Ref {
    pub id: Id,
    pub access: Access,
    pub symbol: Option<SymbolId>,
    scope: u32,
}

struct Scope {
    /// The last node of the tree that belongs to it.
    end: Id,
    /// The last scope nested in this one; scopes are numbered in preorder.
    last: u32,
    /// The scope that `var` declarations in this one belong to.
    hoisting: u32,
    /// The scope of the nearest conditional type, which `infer` declares its names in.
    conditional: Option<u32>,
}

pub struct Scopes<'a> {
    pub symbols: Vec<Symbol<'a>>,
    pub refs: Vec<Ref>,
    ref_at: HashMap<Id, usize>,
}

impl<'a> Scopes<'a> {
    pub fn new(ast: &Ast<'a>) -> Self {
        let mut builder = Builder {
            ast,
            scopes: Vec::new(),
            open: Vec::new(),
            symbols: Vec::new(),
            by_name: HashMap::new(),
            refs: Vec::new(),
            roles: HashMap::new(),
        };
        builder.push(0, true);
        for id in 1..ast.nodes.len() {
            while builder.open.len() > 1 && id > builder.scopes[builder.current() as usize].end {
                builder.pop();
            }
            builder.visit(id);
        }
        while !builder.open.is_empty() {
            builder.pop();
        }
        builder.finish()
    }

    /// The symbol that the identifier `id` refers to.
    pub fn resolve(&self, id: Id) -> Option<SymbolId> {
        self.refs[*self.ref_at.get(&id)?].symbol
    }

    /// Whether `id` is a reference to the global `name`, which nothing in the file declares.
    pub fn is_global(&self, ast: &Ast, id: Id, name: &str) -> bool {
        ast.is_ident(id, name) && self.is_unresolved(id)
    }

    pub fn is_unresolved(&self, id: Id) -> bool {
        self.ref_at
            .get(&id)
            .is_some_and(|&index| self.refs[index].symbol.is_none())
    }

    pub fn refs_of(&self, symbol: &Symbol) -> impl Iterator<Item = &Ref> {
        symbol.refs.iter().map(|&index| &self.refs[index])
    }

    /// The initializer of a variable that has one declaration and is never assigned again.
    pub fn constant_value(&self, ast: &Ast, id: Id) -> Option<Id> {
        let symbol = &self.symbols[self.resolve(id)?];
        let [decl] = symbol.decls.as_slice() else {
            return None;
        };
        if symbol.flags & flag::VARIABLE == 0
            || ast.field_of(decl.name) != F::Name
            || symbol.written
        {
            return None;
        }
        ast.field(decl.node, F::Value)
    }
}

#[derive(Clone, Copy)]
enum Role {
    Skip,
    Target(Access),
}

struct Builder<'a, 'b> {
    ast: &'b Ast<'a>,
    scopes: Vec<Scope>,
    open: Vec<u32>,
    symbols: Vec<Symbol<'a>>,
    by_name: HashMap<(u32, &'a str), SymbolId>,
    refs: Vec<Ref>,
    /// Identifiers that their ancestors gave a meaning other than a read.
    roles: HashMap<Id, Role>,
}

impl<'a> Builder<'a, '_> {
    fn current(&self) -> u32 {
        self.open.last().copied().unwrap_or(0)
    }

    fn push(&mut self, node: Id, hoists: bool) {
        self.push_until(node, self.ast.last(node), hoists);
    }

    fn push_until(&mut self, node: Id, end: Id, hoists: bool) {
        let id = self.scopes.len() as u32;
        let hoisting = if hoists { id } else { self.hoisting_scope() };
        let conditional = if self.ast.kind(node) == K::ConditionalType {
            Some(id)
        } else {
            self.conditional_scope()
        };
        self.open.push(id);
        self.scopes.push(Scope {
            end,
            last: 0,
            hoisting,
            conditional,
        });
    }

    fn conditional_scope(&self) -> Option<u32> {
        self.scopes[*self.open.last()? as usize].conditional
    }

    fn pop(&mut self) {
        if let Some(scope) = self.open.pop() {
            self.scopes[scope as usize].last = self.scopes.len() as u32 - 1;
        }
    }

    fn visit(&mut self, id: Id) {
        let ast = self.ast;
        // `infer` names exist in the pattern after `extends` and the type for a match.
        if ast.field_of(id) == F::Right
            && let Some(conditional) = ast.parent(id)
            && ast.kind(conditional) == K::ConditionalType
        {
            let end = ast.field(conditional, F::Consequence).unwrap_or(id);
            self.push_until(conditional, ast.last(end), false);
        }
        match ast.kind(id) {
            K::Declarator => {
                let (flags, scope) = self.variable_kind(id);
                if let Some(name) = ast.field(id, F::Name) {
                    self.declare_pattern(name, id, flags, scope);
                }
            }
            K::ForIn => {
                self.push(id, false);
                let Some(left) = ast.field(id, F::Left) else {
                    return;
                };
                match ast.field(id, F::Kind).map(|kind| ast.text(kind)) {
                    Some("var") => {
                        let scope = self.hoisting_scope();
                        self.declare_pattern(left, id, flag::VAR, scope);
                    }
                    Some("let") => self.declare_pattern(left, id, flag::LET, self.current()),
                    Some(_) => self.declare_pattern(left, id, flag::CONST, self.current()),
                    None => self.assign_pattern(left, Access::Write),
                }
            }
            K::Assign => {
                if let Some(left) = ast.field(id, F::Left) {
                    self.assign_pattern(left, Access::Write);
                }
            }
            K::AugAssign | K::Update => {
                let target = ast
                    .field(id, F::Left)
                    .or_else(|| ast.field(id, F::Argument));
                if let Some(target) = target {
                    self.assign_pattern(target, Access::ReadWrite);
                }
            }
            K::FunctionDecl | K::GeneratorDecl | K::FunctionSig => {
                self.declare_named(id, flag::FUNCTION);
                self.function(id);
            }
            K::Function | K::Generator => {
                if ast.field(id, F::Name).is_some() {
                    self.push(id, false);
                    self.declare_named(id, flag::FUNCTION | flag::SELF_NAME);
                }
                self.function(id);
            }
            K::Arrow
            | K::Method
            | K::MethodSig
            | K::FunctionType
            | K::ConstructorType
            | K::CallSig
            | K::ConstructSig => self.function(id),
            K::ClassDecl | K::AbstractClassDecl => {
                self.declare_named(id, flag::CLASS);
                self.push(id, false);
            }
            K::Class => {
                self.push(id, false);
                self.declare_named(id, flag::CLASS | flag::SELF_NAME);
            }
            K::StaticBlock => self.push(id, true),
            K::Ambient if ast.token(id, "global").is_some() => self.push(id, true),
            K::Block | K::For | K::SwitchBody | K::IndexSig => {
                self.push(id, false);
            }
            K::Catch => {
                self.push(id, false);
                if let Some(parameter) = ast.field(id, F::Parameter) {
                    self.declare_pattern(parameter, id, flag::CATCH, self.current());
                }
            }
            K::RequiredParam | K::OptionalParam if ast.parent_kind(id) == K::TupleType => {
                self.skip(ast.field(id, F::Name));
            }
            K::Ident | K::ShorthandProp | K::ShorthandPattern => {
                let access = match self.roles.get(&id) {
                    Some(Role::Skip) => return,
                    Some(Role::Target(access)) => *access,
                    None => match ast.parent_kind(id) {
                        K::JsxNamespaceName | K::MetaProperty => return,
                        K::IndexSig if ast.field_of(id) == F::Name => return,
                        K::NestedTypeId | K::NestedId => Access::Namespace,
                        _ => Access::Read,
                    },
                };
                self.refer(id, access);
            }
            K::TypeId => {
                let qualified =
                    ast.parent_kind(id) == K::NestedTypeId && ast.field_of(id) == F::Name;
                if !qualified && !self.roles.contains_key(&id) {
                    self.refer(id, Access::Type);
                }
            }
            _ => {
                self.visit_type(id);
                self.visit_module(id);
                self.visit_jsx(id);
            }
        }
    }

    // code-gauge-allow functionCognitiveComplexity -- one flat match states what each type declaration binds
    // code-gauge-allow functionNcss -- one flat match states what each type declaration binds
    fn visit_type(&mut self, id: Id) {
        let ast = self.ast;
        match ast.kind(id) {
            K::Interface => {
                self.declare_named(id, flag::INTERFACE);
                self.push(id, false);
            }
            K::TypeAlias => {
                self.declare_named(id, flag::TYPE_ALIAS);
                self.push(id, false);
            }
            K::Enum => {
                self.declare_named(id, flag::ENUM);
                self.push(id, false);
            }
            K::EnumBody => {
                for member in ast.children(id) {
                    let name = if ast.kind(member) == K::EnumAssign {
                        ast.field(member, F::Name)
                    } else {
                        Some(member)
                    };
                    if let Some(name) = name.filter(|&name| ast.kind(name) == K::PropId) {
                        self.declare(name, member, flag::ENUM_MEMBER, self.current());
                    }
                }
            }
            K::Module | K::Namespace => {
                let name = ast.field(id, F::Name).map(|name| match ast.kind(name) {
                    K::NestedId => (name..=ast.last(name)).find(|&part| ast.kind(part) == K::Ident),
                    K::Ident => Some(name),
                    _ => None,
                });
                if let Some(name) = name.flatten() {
                    self.declare(name, id, flag::NAMESPACE, self.current());
                }
                self.push(id, true);
            }
            K::TypeParam => self.declare_named(id, flag::TYPE_PARAM),
            K::InferType => {
                let scope = self.conditional_scope().unwrap_or(self.current());
                if let Some(name) = ast.first(id) {
                    self.declare(name, id, flag::TYPE_PARAM, scope);
                }
            }
            K::MappedClause => self.declare_named(id, flag::TYPE_PARAM),
            K::TypeQuery => {
                let first = std::iter::successors(ast.first(id), |&part| ast.first(part)).last();
                if let Some(name) = first.filter(|&name| ast.kind(name) == K::Ident) {
                    self.roles.insert(name, Role::Target(Access::TypeOf));
                }
            }
            _ => {}
        }
    }

    // code-gauge-allow functionNcss -- one flat match states what each import and export form binds
    fn visit_module(&mut self, id: Id) {
        let ast = self.ast;
        match ast.kind(id) {
            K::ImportClause | K::NamespaceImport | K::ImportRequire | K::ImportAlias => {
                if let Some(name) = ast.first(id).filter(|&name| ast.kind(name) == K::Ident) {
                    self.declare(name, id, flag::IMPORT, self.current());
                }
            }
            K::ImportSpecifier => {
                let name = ast.field(id, F::Name);
                match ast.field(id, F::Alias) {
                    Some(alias) => {
                        self.declare(alias, id, flag::IMPORT, self.current());
                        self.skip(name);
                    }
                    None => {
                        if let Some(name) = name {
                            self.declare(name, id, flag::IMPORT, self.current());
                        }
                    }
                }
            }
            K::ExportSpecifier => {
                self.skip(ast.field(id, F::Alias));
                let name = ast.field(id, F::Name);
                let from = ast
                    .ancestors(id)
                    .nth(1)
                    .is_some_and(|export| ast.field(export, F::Source).is_some());
                match name {
                    Some(name) if !from => {
                        self.roles.insert(name, Role::Target(Access::Any));
                    }
                    _ => self.skip(name),
                }
            }
            K::NamespaceExport => self.skip(ast.first(id)),
            K::ExportStatement if ast.token(id, "namespace").is_some() => self.skip(ast.first(id)),
            // `export default Name` and `export = Name` may export a type.
            K::ExportStatement => {
                let value = ast.children(id).find(|&child| ast.kind(child) == K::Ident);
                if let Some(value) = value {
                    self.roles.insert(value, Role::Target(Access::Any));
                }
            }
            _ => {}
        }
    }

    fn visit_jsx(&mut self, id: Id) {
        let ast = self.ast;
        match ast.kind(id) {
            K::JsxOpening | K::JsxSelfClosing => {
                // A name in lower case is an HTML element.
                let name = ast.field(id, F::Name).filter(|&name| {
                    ast.kind(name) != K::Ident
                        || ast.text(name).starts_with(|c: char| c.is_ascii_lowercase())
                        || ast.text(name).contains('-')
                });
                if name.is_some_and(|name| ast.kind(name) == K::Ident) {
                    self.skip(name);
                }
            }
            K::JsxClosing => {
                for part in ast.subtree(id) {
                    if ast.kind(part) == K::Ident {
                        self.roles.insert(part, Role::Skip);
                    }
                }
            }
            _ => {}
        }
    }

    fn refer(&mut self, id: Id, access: Access) {
        let scope = self.current();
        self.refs.push(Ref {
            id,
            access,
            symbol: None,
            scope,
        });
    }

    fn skip(&mut self, id: Option<Id>) {
        if let Some(id) = id {
            let name = if self.ast.kind(id) == K::Rest {
                self.ast.first(id).unwrap_or(id)
            } else {
                id
            };
            self.roles.insert(name, Role::Skip);
        }
    }

    fn variable_kind(&self, declarator: Id) -> (u16, u32) {
        let ast = self.ast;
        let Some(list) = ast.parent(declarator) else {
            return (flag::VAR, self.current());
        };
        match ast.kind(list) {
            K::VarDecl => (flag::VAR, self.hoisting_scope()),
            K::LexicalDecl
                if ast
                    .field(list, F::Kind)
                    .is_some_and(|kind| ast.text(kind) == "let") =>
            {
                (flag::LET, self.current())
            }
            _ => (flag::CONST, self.current()),
        }
    }

    fn hoisting_scope(&self) -> u32 {
        self.scopes[self.current() as usize].hoisting
    }

    fn function(&mut self, id: Id) {
        let ast = self.ast;
        self.push(id, true);
        if let Some(parameter) = ast.field(id, F::Parameter) {
            self.declare(parameter, parameter, flag::PARAM, self.current());
        }
        let Some(parameters) = ast.field(id, F::Parameters) else {
            return;
        };
        for parameter in ast.children(parameters) {
            let pattern = if ast.is(parameter, &[K::RequiredParam, K::OptionalParam]) {
                ast.field(parameter, F::Pattern)
                    .or_else(|| ast.field(parameter, F::Name))
            } else {
                Some(parameter)
            };
            if let Some(pattern) = pattern {
                self.declare_pattern(pattern, parameter, flag::PARAM, self.current());
            }
        }
    }

    fn declare_named(&mut self, id: Id, flags: u16) {
        let name = self.ast.field(id, F::Name);
        if let Some(name) = name.filter(|&name| self.ast.is(name, &[K::Ident, K::TypeId])) {
            self.declare(name, id, flags, self.current());
        }
    }

    fn declare_pattern(&mut self, pattern: Id, node: Id, flags: u16, scope: u32) {
        for name in pattern_names(self.ast, pattern) {
            self.declare(name, node, flags, scope);
        }
    }

    fn assign_pattern(&mut self, pattern: Id, access: Access) {
        let pattern = self.ast.peel_types(pattern);
        for name in pattern_names(self.ast, pattern) {
            self.roles.insert(name, Role::Target(access));
        }
    }

    fn declare(&mut self, name: Id, node: Id, flags: u16, scope: u32) {
        self.roles.insert(name, Role::Skip);
        let text = self.ast.text(name);
        let id = *self
            .by_name
            .entry((scope, text))
            .or_insert(self.symbols.len());
        if id == self.symbols.len() {
            self.symbols.push(Symbol {
                name: text,
                flags: 0,
                scope,
                decls: Vec::new(),
                refs: Vec::new(),
                written: false,
            });
        }
        self.symbols[id].flags |= flags;
        self.symbols[id].decls.push(Decl { name, node });
    }

    /// Resolves the references of each name and access in the order of their scopes, with the
    /// declarations around the current one on a stack, so that none looks at a closed scope.
    fn finish(mut self) -> Scopes<'a> {
        let mut declared: HashMap<&str, Vec<SymbolId>> = HashMap::new();
        for (id, symbol) in self.symbols.iter().enumerate() {
            declared.entry(symbol.name).or_default().push(id);
        }
        for ids in declared.values_mut() {
            ids.sort_by_key(|&id| self.symbols[id].scope);
        }
        let mut uses: HashMap<(&str, Access), Vec<usize>> = HashMap::new();
        for (index, reference) in self.refs.iter().enumerate() {
            let name = self.ast.text(reference.id);
            if declared.contains_key(name) {
                uses.entry((name, reference.access))
                    .or_default()
                    .push(index);
            }
        }
        for ((name, access), mut indexes) in uses {
            indexes.sort_by_key(|&index| self.refs[index].scope);
            let mut visible = declared[name]
                .iter()
                .copied()
                .filter(|&id| flag::visible(self.symbols[id].flags, access))
                .collect::<Vec<_>>()
                .into_iter()
                .peekable();
            let mut open: Vec<SymbolId> = Vec::new();
            for index in indexes {
                let scope = self.refs[index].scope;
                while let Some(id) = visible.next_if(|&id| self.symbols[id].scope <= scope) {
                    self.close_before(&mut open, self.symbols[id].scope);
                    open.push(id);
                }
                self.close_before(&mut open, scope);
                if let Some(&id) = open.last() {
                    self.symbols[id].refs.push(index);
                    self.symbols[id].written |= matches!(access, Access::Write | Access::ReadWrite);
                    self.refs[index].symbol = Some(id);
                }
            }
        }
        for symbol in &mut self.symbols {
            symbol.refs.sort_unstable();
        }
        let refs = self.refs.iter().enumerate();
        Scopes {
            ref_at: refs
                .map(|(index, reference)| (reference.id, index))
                .collect(),
            symbols: self.symbols,
            refs: self.refs,
        }
    }

    fn close_before(&self, open: &mut Vec<SymbolId>, scope: u32) {
        while open
            .last()
            .is_some_and(|&id| self.scopes[self.symbols[id].scope as usize].last < scope)
        {
            open.pop();
        }
    }
}

/// The names that a binding or assignment pattern binds.
pub fn pattern_names(ast: &Ast, pattern: Id) -> Vec<Id> {
    let mut names = Vec::new();
    let mut id = pattern;
    while id <= ast.last(pattern) {
        let skipped = id != pattern
            && match ast.parent_kind(id) {
                K::AssignPattern | K::ObjectAssignPattern => ast.field_of(id) == F::Right,
                _ => false,
            }
            || matches!(
                ast.kind(id),
                K::Computed | K::TypeAnnotation | K::Decorator | K::Member | K::Subscript | K::Call
            );
        if skipped {
            id = ast.last(id) + 1;
            continue;
        }
        if ast.is(id, &[K::Ident, K::ShorthandPattern]) {
            names.push(id);
        }
        id += 1;
    }
    names
}
