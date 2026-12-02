use std::collections::{BTreeMap, BTreeSet};

use super::{
    Binary, BindingKind, BindingRequirement, Block, Diagnostic, Expr, ExprKind, SourceLocation,
    StatementKind, Unary,
};

#[derive(Clone, PartialEq, Eq)]
enum Type {
    String,
    Integer,
    Bool,
    List(Box<Type>),
    Session,
    Secret,
    Task,
    Pattern,
    Match,
    Error,
    Unit,
    Any,
}
impl Type {
    fn handles(&self) -> bool {
        match self {
            Self::Session | Self::Task => true,
            Self::List(inner) => inner.handles(),
            _ => false,
        }
    }
    fn accepts(&self, actual: &Self) -> bool {
        self == actual
            || self == &Self::Any
            || actual == &Self::Any
            || matches!((self,actual),(Self::List(a),Self::List(b)) if a.accepts(b))
    }
}
struct Checker {
    scopes: Vec<BTreeMap<String, Type>>,
    bindings: BTreeSet<BindingRequirement>,
    errors: Vec<Diagnostic>,
    loops: usize,
    capture_floor: Option<usize>,
}

pub(super) fn check(block: &Block) -> Result<Vec<BindingRequirement>, Vec<Diagnostic>> {
    let mut checker = Checker {
        scopes: vec![BTreeMap::new()],
        bindings: BTreeSet::new(),
        errors: Vec::new(),
        loops: 0,
        capture_floor: None,
    };
    checker.block(block);
    if checker.errors.is_empty() {
        Ok(checker.bindings.into_iter().collect())
    } else {
        Err(checker.errors)
    }
}
impl Checker {
    fn error(&mut self, location: SourceLocation, message: &str) {
        if self.errors.len() < 100 {
            self.errors.push(Diagnostic::at(location, message));
        }
    }
    fn expect(&mut self, location: SourceLocation, actual: &Type, wanted: &Type) {
        if !wanted.accepts(actual) {
            self.error(location, "Value has an incompatible type");
        }
    }
    fn lookup(&mut self, name: &str, location: SourceLocation) -> Type {
        for (index, scope) in self.scopes.iter().enumerate().rev() {
            if let Some(ty) = scope.get(name) {
                let ty = ty.clone();
                if self.capture_floor.is_some_and(|floor| index < floor) && ty.handles() {
                    self.error(
                        location,
                        "A spawned task cannot capture a session or task handle",
                    );
                }
                return ty;
            }
        }
        self.error(location, "Unknown variable");
        Type::Any
    }
    fn declare(&mut self, name: &str, ty: Type, location: SourceLocation) {
        if self
            .scopes
            .last()
            .is_some_and(|scope| scope.contains_key(name))
        {
            self.error(location, "Variable is already declared in this scope");
        }
        self.scopes.last_mut().unwrap().insert(name.to_string(), ty);
    }
    fn block(&mut self, block: &Block) {
        self.scopes.push(BTreeMap::new());
        for statement in block {
            let location = statement.location;
            match &statement.kind {
                StatementKind::Let(name, value) => {
                    let ty = self.expr(value);
                    self.declare(name, ty, location);
                }
                StatementKind::Assign(name, value) => {
                    let original = self.lookup(name, location);
                    let actual = self.expr(value);
                    self.expect(location, &actual, &original);
                }
                StatementKind::Expression(value) => {
                    self.expr(value);
                }
                StatementKind::If(condition, body, alternative) => {
                    let ty = self.expr(condition);
                    self.expect(condition.location, &ty, &Type::Bool);
                    self.block(body);
                    self.block(alternative);
                }
                StatementKind::While(condition, body) => {
                    let ty = self.expr(condition);
                    self.expect(condition.location, &ty, &Type::Bool);
                    self.loops += 1;
                    self.block(body);
                    self.loops -= 1;
                }
                StatementKind::For(name, values, body) => {
                    let ty = self.expr(values);
                    let element = match ty {
                        Type::List(element) => *element,
                        Type::Any => Type::Any,
                        _ => {
                            self.error(values.location, "For requires a list");
                            Type::Any
                        }
                    };
                    self.scopes.push(BTreeMap::from([(name.clone(), element)]));
                    self.loops += 1;
                    self.block(body);
                    self.loops -= 1;
                    self.scopes.pop();
                }
                StatementKind::Break | StatementKind::Continue => {
                    if self.loops == 0 {
                        self.error(location, "Loop control is only valid inside a loop");
                    }
                }
                StatementKind::Return(value) => {
                    if let Some(value) = value {
                        let ty = self.expr(value);
                        if ty.handles() {
                            self.error(
                                value.location,
                                "Tasks cannot return session or task handles",
                            );
                        }
                    }
                }
                StatementKind::Try(body, name, handler) => {
                    self.block(body);
                    self.scopes
                        .push(BTreeMap::from([(name.clone(), Type::Error)]));
                    self.block(handler);
                    self.scopes.pop();
                }
            }
        }
        self.scopes.pop();
    }
    fn expr(&mut self, value: &Expr) -> Type {
        let location = value.location;
        match &value.kind {
            ExprKind::String(_) => Type::String,
            ExprKind::Integer(_) => Type::Integer,
            ExprKind::Bool(_) => Type::Bool,
            ExprKind::Variable(name) => self.lookup(name, location),
            ExprKind::List(values) => {
                let mut ty = Type::Any;
                for value in values {
                    let current = self.expr(value);
                    if ty == Type::Any {
                        ty = current;
                    } else {
                        self.expect(value.location, &current, &ty);
                    }
                }
                Type::List(Box::new(ty))
            }
            ExprKind::Unary(operation, value) => {
                let ty = self.expr(value);
                let expected = match operation {
                    Unary::Not => Type::Bool,
                    Unary::Negate => Type::Integer,
                };
                self.expect(location, &ty, &expected);
                expected
            }
            ExprKind::Binary(left, operation, right) => {
                let left = self.expr(left);
                let right = self.expr(right);
                match operation {
                    Binary::And | Binary::Or => {
                        self.expect(location, &left, &Type::Bool);
                        self.expect(location, &right, &Type::Bool);
                        Type::Bool
                    }
                    Binary::Equal | Binary::NotEqual => {
                        if left.handles()
                            || left == Type::Secret
                            || right.handles()
                            || right == Type::Secret
                        {
                            self.error(location, "Opaque handles cannot be compared");
                        }
                        self.expect(location, &right, &left);
                        Type::Bool
                    }
                    Binary::Less | Binary::LessEqual | Binary::Greater | Binary::GreaterEqual => {
                        self.expect(location, &left, &Type::Integer);
                        self.expect(location, &right, &Type::Integer);
                        Type::Bool
                    }
                    Binary::Add if left == Type::String => {
                        self.expect(location, &right, &Type::String);
                        Type::String
                    }
                    _ => {
                        self.expect(location, &left, &Type::Integer);
                        self.expect(location, &right, &Type::Integer);
                        Type::Integer
                    }
                }
            }
            ExprKind::Field(base, name) => {
                let ty = self.expr(base);
                match (ty, name.as_str()) {
                    (Type::Match, "index") => Type::Integer,
                    (Type::Match, "text") => Type::String,
                    (Type::Match, "groups") => Type::List(Box::new(Type::String)),
                    (Type::Error, "kind" | "message") => Type::String,
                    (Type::Any, _) => Type::Any,
                    _ => {
                        self.error(location, "Unknown field for this value");
                        Type::Any
                    }
                }
            }
            ExprKind::Index(base, index) => {
                let index_ty = self.expr(index);
                self.expect(index.location, &index_ty, &Type::Integer);
                match self.expr(base) {
                    Type::List(inner) => *inner,
                    Type::Any => Type::Any,
                    _ => {
                        self.error(location, "Only lists can be indexed");
                        Type::Any
                    }
                }
            }
            ExprKind::Spawn(body) => {
                let old_loops = self.loops;
                let old_capture = self.capture_floor;
                self.capture_floor = Some(self.scopes.len());
                self.loops = 0;
                self.block(body);
                self.capture_floor = old_capture;
                self.loops = old_loops;
                Type::Task
            }
            ExprKind::Call(name, args) => self.call(name, args, location),
        }
    }
    fn call(&mut self, name: &str, args: &[Expr], location: SourceLocation) -> Type {
        let types: Vec<_> = args.iter().map(|arg| self.expr(arg)).collect();
        let (minimum, maximum, result) = match name {
            "connect" | "attach" => (1, 1, Type::Session),
            "secret" => (1, 1, Type::Secret),
            "send" | "sendln" | "send_key" => (2, 2, Type::Unit),
            "disconnect" | "discard_pending" => (1, 1, Type::Unit),
            "wait" | "wait_regex" | "wait_any" => (2, 3, Type::Match),
            "text" | "regex" => (1, 1, Type::Pattern),
            "sleep" | "log" | "fail" | "cancel" => (1, 1, Type::Unit),
            "join" => (1, 1, Type::Any),
            _ => {
                self.error(location, "Unknown builtin function");
                return Type::Any;
            }
        };
        if args.len() < minimum || args.len() > maximum {
            self.error(location, "Incorrect number of arguments");
            return result;
        }
        match name {
            "connect" | "attach" | "secret" => {
                if let ExprKind::String(alias) = &args[0].kind {
                    if alias.trim().is_empty() || alias.len() > 256 {
                        self.error(
                            args[0].location,
                            "Binding alias must contain between 1 and 256 bytes",
                        );
                    }
                    let kind = match name {
                        "connect" => BindingKind::Connection,
                        "attach" => BindingKind::Session,
                        _ => BindingKind::Secret,
                    };
                    if kind != BindingKind::Secret
                        && self.bindings.iter().any(|binding| {
                            binding.alias == *alias
                                && binding.kind != BindingKind::Secret
                                && binding.kind != kind
                        })
                    {
                        self.error(
                            args[0].location,
                            "Use different aliases for saved connections and existing sessions",
                        );
                    }
                    self.bindings.insert(BindingRequirement {
                        alias: alias.clone(),
                        kind,
                    });
                } else {
                    self.error(args[0].location, "Binding alias must be a literal string");
                }
            }
            "send" | "sendln" => {
                self.expect(location, &types[0], &Type::Session);
                if !matches!(types[1], Type::String | Type::Secret | Type::Any) {
                    self.error(location, "Send requires text or an opaque secret reference");
                }
            }
            "send_key" => {
                self.expect(location, &types[0], &Type::Session);
                self.expect(location, &types[1], &Type::String);
            }
            "disconnect" | "discard_pending" => self.expect(location, &types[0], &Type::Session),
            "wait" | "wait_regex" | "wait_any" => {
                self.expect(location, &types[0], &Type::Session);
                let pattern = if name == "wait_any" {
                    Type::List(Box::new(Type::Pattern))
                } else {
                    Type::String
                };
                self.expect(location, &types[1], &pattern);
                if types.len() == 3 {
                    self.expect(location, &types[2], &Type::Integer);
                }
            }
            "text" | "regex" | "log" | "fail" => self.expect(location, &types[0], &Type::String),
            "sleep" => self.expect(location, &types[0], &Type::Integer),
            "join" | "cancel" => self.expect(location, &types[0], &Type::Task),
            _ => {}
        }
        result
    }
}
