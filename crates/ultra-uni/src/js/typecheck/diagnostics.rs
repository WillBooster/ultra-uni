use super::{Access, Ast, F, Id, Issue, K, Project, Site, Type};
use Type::*;

impl<'a> Project<'a> {
    // code-gauge-allow functionNcss -- one table selects each syntax kind's applicable check
    pub(super) fn diagnose(&self, file: usize) -> Vec<Issue> {
        let input = &self.files[file];
        let ast = &input.ast;
        let mut result = Vec::new();
        for id in 0..ast.nodes.len() {
            let site = Site { file, id };
            let problem = match ast.kind(id) {
                K::ImportStatement | K::ExportStatement | K::ImportType => self.check_module(site),
                K::ImportSpecifier => self.check_import(site),
                K::Declarator | K::Field => self.check_declaration(site),
                K::Assign => self.check_assignment(site),
                K::Call | K::New => self.check_call(site),
                K::Member => self.check_access(site),
                K::Return => self.check_return(site),
                K::Yield => self.check_yield(site),
                K::Binary => self.check_arithmetic(site),
                K::Arrow => self.check_arrow(site),
                K::RequiredParam | K::OptionalParam if self.options.strict => {
                    self.implicit_any(site)
                }
                _ => None,
            };
            result.extend(problem);
        }
        self.check_names(file, &mut result);
        if self.options.strict {
            self.check_initialization(file, &mut result);
        }
        result
    }

    fn check_names(&self, file: usize, result: &mut Vec<Issue>) {
        let input = &self.files[file];
        let ast = &input.ast;
        let Some(scopes) = &input.scopes else { return };
        for reference in &scopes.refs {
            let id = reference.id;
            if reference.symbol.is_some()
                || ast.nodes[id].ambient
                || !ast.is(id, &[K::Ident, K::TypeId])
            {
                continue;
            }
            result.extend(self.check_name(Site { file, id }, reference.access));
        }
    }

    fn check_initialization(&self, file: usize, result: &mut Vec<Issue>) {
        let input = &self.files[file];
        let ast = &input.ast;
        let Some(scopes) = &input.scopes else { return };
        for symbol in &scopes.symbols {
            let [decl] = symbol.decls.as_slice() else {
                continue;
            };
            let id = decl.node;
            if !uninitialized_local(ast, id)
                || self.compatible(&Atom("undefined"), &self.infer(Site { file, id }))
            {
                continue;
            }
            let Some(owner) = execution_scope(ast, id) else {
                continue;
            };
            let uses = || {
                scopes
                    .refs_of(symbol)
                    .filter(|r| execution_scope(ast, r.id) == Some(owner))
            };
            let first_write = uses()
                .filter(|r| matches!(r.access, Access::Write | Access::ReadWrite))
                .map(|r| r.id)
                .min()
                .unwrap_or(usize::MAX);
            for reference in uses().filter(|r| {
                r.access == Access::Read
                    && (id..first_write).contains(&r.id)
                    && !asserted(ast, r.id)
            }) {
                result.push(issue(
                    ast,
                    reference.id,
                    2454,
                    format!("Variable '{}' is used before being assigned.", symbol.name),
                ));
            }
        }
    }

    fn check_name(&self, site: Site, access: Access) -> Option<Issue> {
        let ast = self.ast(site);
        let id = site.id;
        let name = ast.text(id);
        if is_builtin(name, self.options.browser) {
            return None;
        }
        if access == Access::Namespace && self.globals.lookup(name, true).is_none() {
            return Some(issue(
                ast,
                id,
                2503,
                format!("Cannot find namespace '{name}'."),
            ));
        }
        let value = matches!(
            access,
            Access::Read | Access::Write | Access::ReadWrite | Access::TypeOf
        );
        if self.globals.values.contains_key(name) {
            return None;
        }
        let type_name = self.globals.types.contains_key(name)
            || matches!(
                name,
                "IteratorResult" | "IteratorReturnResult" | "IteratorYieldResult"
            );
        if !value && type_name {
            return None;
        }
        if type_name {
            return Some(issue(
                ast,
                id,
                2693,
                format!("'{name}' is a type and cannot be used as a value."),
            ));
        }
        Some(self.unresolved(site, name))
    }

    fn unresolved(&self, site: Site, name: &str) -> Issue {
        let ast = self.ast(site);
        if matches!(
            name,
            "process" | "Buffer" | "require" | "__dirname" | "__filename" | "module" | "global"
        ) {
            return issue(
                ast,
                site.id,
                2591,
                format!(
                    "Cannot find name '{name}'. Include the corresponding Node.js declarations."
                ),
            );
        }
        if name.len() >= 6 {
            for (length, _) in name.char_indices().rev().take(name.len() / 3) {
                let prefix = &name[..length];
                if self.globals.types.contains_key(prefix) {
                    return issue(
                        ast,
                        site.id,
                        2552,
                        format!("Cannot find name '{name}'. Did you mean '{prefix}'?"),
                    );
                }
            }
        }
        issue(ast, site.id, 2304, format!("Cannot find name '{name}'."))
    }

    fn check_module(&self, site: Site) -> Option<Issue> {
        let ast = self.ast(site);
        let source = ast.field(site.id, F::Source)?;
        let specifier = ast.plain_string(source)?;
        let module = self.module_candidate(site, specifier);
        if self.files[site.file].esm
            && specifier.starts_with('.')
            && let Some((code, suffix)) = missing_extension(specifier, module.map(|(_, ext)| ext))
        {
            return Some(issue(
                ast,
                source,
                code,
                format!("Relative ECMAScript imports require an explicit file extension.{suffix}"),
            ));
        }
        if module.is_some() {
            return None;
        }
        Some(issue(
            ast,
            source,
            if specifier.starts_with("node:") {
                2591
            } else if ast.kind(site.id) == K::ImportStatement
                && !ast
                    .children(site.id)
                    .any(|id| ast.kind(id) == K::ImportClause)
            {
                2882
            } else {
                2307
            },
            format!("Cannot find module '{specifier}' or its type declarations."),
        ))
    }

    fn check_import(&self, site: Site) -> Option<Issue> {
        let ast = self.ast(site);
        let (module, name) = self.imported(site)?;
        if self.exported(module, name).is_some() || self.ast(module).kind(module.id) == K::Module {
            return None;
        }
        if !self.files[module.file].module && self.files[module.file].checked {
            return None;
        }
        let at = ast.field(site.id, F::Name)?;
        Some(issue(
            ast,
            at,
            2305,
            format!("Module has no exported member '{name}'."),
        ))
    }

    fn check_declaration(&self, site: Site) -> Option<Issue> {
        let expected = self.field(site, F::Type)?;
        let value = self.field(site, F::Value)?;
        let name = self.field(site, F::Name)?;
        let target = self.infer(expected);
        let target = if self.ast(site).token(site.id, "?").is_some() {
            target.optional()
        } else {
            target
        };
        self.assignment(value, &target, name.id)
    }

    fn check_assignment(&self, site: Site) -> Option<Issue> {
        let left = self.field(site, F::Left)?;
        let right = self.field(site, F::Right)?;
        if let Some(decl) = self.declaration(left) {
            let ast = self.ast(decl);
            if self.ast(left).kind(left.id) == K::Ident
                && ast.is(
                    decl.id,
                    &[K::FunctionDecl, K::GeneratorDecl, K::FunctionSig],
                )
            {
                return Some(issue(
                    self.ast(site),
                    left.id,
                    2630,
                    format!(
                        "Cannot assign to '{}' because it is a function.",
                        self.text(left)
                    ),
                ));
            }
            if ast.kind(decl.id) == K::Declarator
                && ast
                    .parent(decl.id)
                    .is_some_and(|id| ast.token(id, "const").is_some())
            {
                return Some(issue(
                    self.ast(site),
                    left.id,
                    2588,
                    format!(
                        "Cannot assign to '{}' because it is a constant.",
                        self.text(left)
                    ),
                ));
            }
        }
        self.assignment(right, &self.expression(left), left.id)
    }

    fn check_arithmetic(&self, site: Site) -> Option<Issue> {
        let ast = self.ast(site);
        if !matches!(
            ast.operator(site.id),
            "*" | "/" | "-" | "%" | "**" | ">>" | "<<" | ">>>" | "^" | "&" | "|"
        ) {
            return None;
        }
        let valid = Type::union([Atom("number"), Atom("bigint")]);
        for (field, code) in [(F::Left, 2362), (F::Right, 2363)] {
            let operand = self.field(site, field)?;
            let ty = self.infer(operand);
            if !self.compatible(&ty, &valid) {
                return Some(issue(
                    ast,
                    operand.id,
                    code,
                    format!("Type '{}' is not a numeric operand.", ty.label(self)),
                ));
            }
        }
        None
    }

    fn check_yield(&self, site: Site) -> Option<Issue> {
        let ast = self.ast(site);
        if ast.token(site.id, "*").is_some() {
            return None;
        }
        let function = ast
            .near_ancestors(site.id)
            .find(|&id| ast.is_function(id))?;
        let Generator(types) = self.infer(self.annotation(site.at(function))?) else {
            return None;
        };
        let value = self.first(site)?;
        if let Union(options) = self.infer(value)
            && options.iter().any(|ty| matches!(ty, Atom("void")))
            && !matches!(
                types[0],
                Opaque | Atom("void" | "any" | "unknown") | Union(_)
            )
        {
            return Some(self.mismatch(value, value.id, &types[0]));
        }
        self.assignment(value, &types[0], value.id)
    }

    fn check_return(&self, site: Site) -> Option<Issue> {
        let ast = self.ast(site);
        let function = ast
            .near_ancestors(site.id)
            .find(|&id| ast.is_function(id))?;
        let value = self.first(site)?;
        let annotation = self.annotation(site.at(function))?;
        self.return_value(
            site.at(function),
            annotation,
            value,
            ast.tokens(site.id).next()?,
        )
    }

    fn check_arrow(&self, site: Site) -> Option<Issue> {
        let annotation = self.annotation(site)?;
        let body = self.field(site, F::Body)?;
        if self.ast(site).kind(body.id) == K::Block {
            return None;
        }
        self.return_value(site, annotation, body, body.id)
    }

    fn return_value(&self, function: Site, annotation: Site, value: Site, at: Id) -> Option<Issue> {
        let ast = self.ast(function);
        let mut target = self.infer(annotation);
        if ast.is(function.id, &[K::Generator, K::GeneratorDecl])
            && let Generator(types) = &target
        {
            target = types[1].clone();
        }
        if ast.token(function.id, "async").is_some() {
            target = target.awaited();
            let actual = self.infer(value).awaited();
            if self.compatible(&actual, &target) {
                return self.extra_property(value, &target);
            }
            return Some(issue(
                ast,
                at,
                2322,
                format!(
                    "The awaited return type '{}' is not assignable to '{}'.",
                    actual.label(self),
                    target.label(self)
                ),
            ));
        }
        self.assignment(value, &target, at)
    }

    fn assignment(&self, value: Site, expected: &Type<'a>, at: Id) -> Option<Issue> {
        let ast = self.ast(value);
        let actual = self.infer(value);
        if self.compatible(&actual, expected) {
            return self.extra_property(value, expected);
        }
        if ast.kind(value.id) == K::Array {
            if let Some(issue) = self.array_error(value, expected) {
                return Some(issue);
            }
        }
        if ast.kind(value.id) == K::Object
            && let Shape(target) | Applied(target, _) = expected
        {
            if let Some(issue) = self.shape_error(value, at, expected, target) {
                return Some(issue);
            }
        }
        Some(self.mismatch(value, at, expected))
    }

    pub(super) fn extra_property(&self, value: Site, expected: &Type<'a>) -> Option<Issue> {
        let ast = self.ast(value);
        if ast.kind(value.id) != K::Object {
            return None;
        }
        let (Shape(target) | Applied(target, _)) = expected else {
            return None;
        };
        let shape = self.ast(*target);
        let body = shape.field(target.id, F::Body).unwrap_or(target.id);
        if !shape.children(body).any(|id| {
            shape.is(
                id,
                &[K::PropertySignature, K::Field, K::MethodSig, K::Method],
            )
        }) {
            return None;
        }
        for property in ast.children(value.id) {
            let Some(key) = ast.field(property, F::Key) else {
                continue;
            };
            if ast.kind(key) != K::PropId {
                continue;
            }
            if self.property(expected, ast.text(key)).is_none() {
                return Some(issue(
                    ast,
                    key,
                    2353,
                    format!(
                        "Unknown property '{}' in an object of type '{}'.",
                        ast.text(key),
                        expected.label(self)
                    ),
                ));
            }
        }
        None
    }

    fn array_error(&self, value: Site, expected: &Type<'a>) -> Option<Issue> {
        let ast = self.ast(value);
        for (index, child) in ast.children(value.id).enumerate() {
            let target = match expected {
                Array(item) => Some(item.as_ref()),
                Tuple(items) => items.get(index),
                _ => None,
            };
            if let Some(target) = target
                && !self.compatible(&self.infer(value.at(child)), target)
            {
                return Some(self.mismatch(value.at(child), child, target));
            }
        }
        None
    }

    fn shape_error(
        &self,
        value: Site,
        at: Id,
        expected: &Type<'a>,
        target: &Site,
    ) -> Option<Issue> {
        let ast = self.ast(value);
        let actual = self.infer(value);
        let shape = self.ast(*target);
        let body = shape.field(target.id, F::Body).unwrap_or(target.id);
        for field in shape.children(body) {
            let Some(key) = self.structural_key(target.at(field)) else {
                continue;
            };
            if self.property(&actual, key).is_none() && shape.token(field, "?").is_none() {
                return Some(issue(
                    ast,
                    at,
                    2741,
                    format!(
                        "Property '{key}' is missing but required in '{}'.",
                        expected.label(self)
                    ),
                ));
            }
        }
        for member in ast.children(value.id) {
            let Some(key) = ast.field(member, F::Key) else {
                continue;
            };
            if let Some(name) = self.member_name(value.at(member))
                && let Some(target) = self.property(expected, name)
                && !self.compatible(&self.infer(value.at(member)), &target)
            {
                return Some(self.mismatch(value.at(member), key, &target));
            }
        }
        None
    }

    fn mismatch(&self, value: Site, at: Id, expected: &Type) -> Issue {
        issue(
            self.ast(value),
            at,
            2322,
            format!(
                "Cannot assign '{}' to '{}'.",
                self.infer(value).label(self),
                expected.label(self)
            ),
        )
    }

    fn check_access(&self, site: Site) -> Option<Issue> {
        let ast = self.ast(site);
        let object = self.field(site, F::Object)?;
        let property = self.field(site, F::Property)?;
        let name = self.text(property);
        let ty = self.infer(object);
        if self.options.strict
            && ast.is_ident(object.id, "globalThis")
            && self.declaration(object).is_none()
            && !is_builtin(name, self.options.browser)
            && self.globals.lookup(name, false).is_none()
        {
            return Some(issue(
                ast,
                property.id,
                7017,
                format!("Global property '{name}' has no declared type."),
            ));
        }
        let (receiver, optional) = self.receiver(site, object, &ty);
        if self.options.strict
            && !optional
            && let Union(items) = &ty
            && items
                .iter()
                .any(|item| matches!(item, Atom("undefined" | "null")))
        {
            let null = items.iter().any(|item| matches!(item, Atom("null")));
            return Some(issue(
                ast,
                object.id,
                if null { 18047 } else { 18048 },
                format!(
                    "'{}' is possibly '{}'.",
                    ast.excerpt(object.id),
                    if null { "null" } else { "undefined" }
                ),
            ));
        }
        if self.property(&receiver, name).is_some() {
            return None;
        }
        Some(issue(
            ast,
            property.id,
            2339,
            format!(
                "Property '{name}' does not exist on type '{}'.",
                ty.label(self)
            ),
        ))
    }

    fn implicit_any(&self, site: Site) -> Option<Issue> {
        let ast = self.ast(site);
        let pattern = ast.field(site.id, F::Pattern)?;
        if ast.kind(pattern) != K::Ident
            || ast.field(site.id, F::Type).is_some()
            || ast.field(site.id, F::Value).is_some()
        {
            return None;
        }
        let function = ast.parent(site.id).and_then(|id| ast.parent(id))?;
        if !ast.is(function, &[K::FunctionDecl, K::GeneratorDecl, K::Method])
            || ast.parent_kind(function) == K::Object
        {
            return None;
        }
        Some(issue(
            ast,
            pattern,
            7006,
            format!(
                "Parameter '{}' implicitly has type 'any'.",
                ast.text(pattern)
            ),
        ))
    }
}

fn uninitialized_local(ast: &Ast, id: Id) -> bool {
    ast.kind(id) == K::Declarator
        && !ast.nodes[id].ambient
        && ast.field(id, F::Value).is_none()
        && ast.field(id, F::Type).is_some()
        && ast.token(id, "!").is_none()
}

fn asserted(ast: &Ast, id: Id) -> bool {
    ast.near_ancestors(id)
        .find(|&node| ast.kind(node) != K::Paren)
        .is_some_and(|node| ast.kind(node) == K::NonNull)
}

fn execution_scope(ast: &Ast, id: Id) -> Option<Id> {
    ast.near_ancestors(id).find(|&parent| {
        if ast.kind(parent) == K::Program {
            return true;
        }
        if !ast.is_function(parent) {
            return false;
        }
        !ast.near_ancestors(parent)
            .find(|&node| ast.kind(node) != K::Paren)
            .is_some_and(|node| ast.kind(node) == K::Call && ast.callee(node) == Some(parent))
    })
}

pub(super) fn issue(ast: &Ast, id: Id, code: u32, message: String) -> Issue {
    Issue {
        code,
        range: ast.range(id),
        message,
    }
}

fn missing_extension(specifier: &str, suffix: Option<&str>) -> Option<(u32, String)> {
    let name = specifier.trim_end_matches('/').rsplit('/').next()?;
    let directory = suffix.is_some_and(|suffix| suffix.starts_with('/'));
    let dot = matches!(name, "." | "..");
    let extension = name
        .rsplit_once('.')
        .is_some_and(|(base, end)| !base.is_empty() && !end.is_empty());
    if !dot && !directory && extension {
        return None;
    }
    let (code, suggestion) = if directory {
        let path = specifier.trim_end_matches('/');
        (if dot { 2307 } else { 2834 }, format!("{path}/index.js"))
    } else if dot || specifier.ends_with('/') {
        return Some((if dot { 2307 } else { 2834 }, String::new()));
    } else if matches!(suffix, Some(".ts" | ".d.ts" | ".tsx" | ".js")) {
        (2835, format!("{specifier}.js"))
    } else {
        return Some((2834, String::new()));
    };
    Some((code, format!(" Did you mean '{suggestion}'?")))
}

pub(super) fn is_builtin(name: &str, browser: bool) -> bool {
    matches!(
        name,
        "NoInfer"
            | "AsyncIterable"
            | "AsyncIterator"
            | "AsyncIterableIterator"
            | "AsyncGeneratorFunction"
            | "SymbolConstructor"
            | "Disposable"
            | "AsyncDisposable"
            | "DisposableStack"
            | "AsyncDisposableStack"
            | "AggregateError"
            | "ErrorOptions"
            | "ArrayLike"
            | "PropertyDescriptorMap"
            | "WeakKey"
            | "VoidFunction"
            | "ErrorConstructor"
            | "PropertyDescriptor"
            | "ProxyHandler"
            | "Temporal"
            | "Intl"
            | "RegExpMatchArray"
            | "RegExpExecArray"
            | "TemplateStringsArray"
            | "ArrayBufferLike"
            | "ArrayBufferView"
            | "DataView"
            | "ConstructorParameters"
            | "Uint8ClampedArray"
            | "Uint16Array"
            | "Uint32Array"
            | "Int8Array"
            | "Int16Array"
            | "Int32Array"
            | "Float32Array"
            | "Float64Array"
            | "BigInt64Array"
            | "BigUint64Array"
            | "Generator"
            | "AsyncGenerator"
            | "IterableIterator"
            | "Uppercase"
            | "Lowercase"
            | "Capitalize"
            | "Uncapitalize"
            | "ReadonlyMap"
            | "ReadonlySet"
            | "PromiseLike"
            | "PropertyKey"
            | "OmitThisParameter"
            | "ThisParameterType"
            | "ThisType"
            | "InstanceType"
            | "WeakRef"
            | "FinalizationRegistry"
            | "MapIterator"
            | "object"
            | "Array"
            | "ReadonlyArray"
            | "Promise"
            | "RegExp"
            | "String"
            | "Number"
            | "Boolean"
            | "Symbol"
            | "Date"
            | "Error"
            | "EvalError"
            | "ReferenceError"
            | "SyntaxError"
            | "URIError"
            | "SuppressedError"
            | "TypeError"
            | "RangeError"
            | "BigInt"
            | "JSON"
            | "Math"
            | "Set"
            | "Map"
            | "WeakSet"
            | "WeakMap"
            | "Object"
            | "Function"
            | "NaN"
            | "Infinity"
            | "undefined"
            | "globalThis"
            | "arguments"
            | "parseInt"
            | "parseFloat"
            | "isNaN"
            | "isFinite"
            | "Record"
            | "Partial"
            | "Required"
            | "Pick"
            | "Omit"
            | "Readonly"
            | "NonNullable"
            | "Exclude"
            | "Extract"
            | "ReturnType"
            | "Parameters"
            | "Awaited"
            | "ArrayBuffer"
            | "Uint8Array"
            | "Iterable"
            | "Iterator"
            | "eval"
            | "Reflect"
            | "Proxy"
            | "encodeURI"
            | "decodeURI"
            | "encodeURIComponent"
            | "decodeURIComponent"
    ) || browser
        && matches!(
            name,
            "ErrorEvent"
                | "PromiseRejectionEvent"
                | "AbortController"
                | "AbortSignal"
                | "AlgorithmIdentifier"
                | "AnimationEvent"
                | "BodyInit"
                | "BufferSource"
                | "CSSStyleSheet"
                | "ChildNode"
                | "ClipboardEvent"
                | "CloseEvent"
                | "CompositionEvent"
                | "CompressionStream"
                | "CryptoKey"
                | "CustomEvent"
                | "DOMException"
                | "DocumentFragment"
                | "EcKeyImportParams"
                | "EcdsaParams"
                | "FocusEvent"
                | "FormData"
                | "FormDataEntryValue"
                | "FormDataEvent"
                | "HTMLFormElement"
                | "HTMLInputElement"
                | "HTMLSelectElement"
                | "HTMLStyleElement"
                | "Headers"
                | "HeadersInit"
                | "HmacImportParams"
                | "InputEvent"
                | "JsonWebKey"
                | "MathMLElement"
                | "MessageEvent"
                | "NodeListOf"
                | "PointerEvent"
                | "ReadableStream"
                | "ReadableStreamDefaultReader"
                | "RequestInit"
                | "RsaHashedImportParams"
                | "RsaPssParams"
                | "SVGElement"
                | "SubmitEvent"
                | "Text"
                | "TouchEvent"
                | "TransformStream"
                | "TransitionEvent"
                | "WheelEvent"
                | "WritableStream"
                | "WritableStreamDefaultWriter"
                | "atob"
                | "btoa"
                | "caches"
                | "queueMicrotask"
                | "HTMLCanvasElement"
                | "CanvasRenderingContext2D"
                | "HTMLDivElement"
                | "HTMLImageElement"
                | "CanvasGradient"
                | "HTMLButtonElement"
                | "HTMLVideoElement"
                | "CanvasPattern"
                | "CanvasImageSource"
                | "EventTarget"
                | "ParentNode"
                | "DragEvent"
                | "MutationObserver"
                | "ResizeObserver"
                | "EventListener"
                | "WebGLRenderingContext"
                | "structuredClone"
                | "window"
                | "self"
                | "document"
                | "navigator"
                | "console"
                | "location"
                | "localStorage"
                | "sessionStorage"
                | "history"
                | "Window"
                | "Document"
                | "Element"
                | "HTMLElement"
                | "Event"
                | "MouseEvent"
                | "KeyboardEvent"
                | "Node"
                | "URL"
                | "URLSearchParams"
                | "fetch"
                | "Request"
                | "Response"
                | "setTimeout"
                | "clearTimeout"
                | "setInterval"
                | "clearInterval"
                | "performance"
                | "crypto"
                | "requestAnimationFrame"
                | "cancelAnimationFrame"
                | "Image"
                | "Audio"
                | "TextDecoder"
                | "TextEncoder"
                | "Blob"
                | "File"
                | "WebSocket"
                | "XMLHttpRequest"
                | "alert"
                | "confirm"
                | "prompt"
        )
}
