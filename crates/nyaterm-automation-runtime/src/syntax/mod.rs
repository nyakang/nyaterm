//! A deliberately small language: terminal capabilities are the only callable operations.

mod check;
pub mod editor;
mod lexer;
mod parser;

#[cfg(test)]
mod tests;

use std::sync::Arc;

use crate::expect::{Pattern, Patterns};

pub const MAX_SOURCE_BYTES: usize = 1024 * 1024;
pub const MAX_NESTING: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SourceLocation {
    pub line: usize,
    pub column: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub line: usize,
    pub column: usize,
    pub message: String,
    pub severity: DiagnosticSeverity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagnosticSeverity {
    Error,
    Warning,
}

impl Diagnostic {
    pub(crate) fn at(location: SourceLocation, message: impl Into<String>) -> Self {
        Self {
            line: location.line,
            column: location.column,
            message: message.into(),
            severity: DiagnosticSeverity::Error,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum BindingKind {
    Connection,
    Session,
    Secret,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct BindingRequirement {
    pub alias: String,
    pub kind: BindingKind,
}

#[derive(Clone)]
pub struct Program {
    pub(crate) statements: Arc<Block>,
    bindings: Vec<BindingRequirement>,
    warnings: Vec<Diagnostic>,
}

impl Program {
    pub fn bindings(&self) -> &[BindingRequirement] {
        &self.bindings
    }

    pub fn warnings(&self) -> &[Diagnostic] {
        &self.warnings
    }
}

pub fn compile(source: &str) -> Result<Program, Vec<Diagnostic>> {
    if source.len() > MAX_SOURCE_BYTES {
        return Err(vec![Diagnostic::at(
            SourceLocation { line: 1, column: 1 },
            "Script source exceeds 1 MiB",
        )]);
    }
    let tokens = lexer::lex(source).map_err(|error| vec![error])?;
    let mut statements = parser::parse(tokens).map_err(|error| vec![error])?;
    let checked = check::check(&statements)?;
    annotate_static_patterns(&mut statements).map_err(|error| vec![error])?;
    Ok(Program {
        statements: Arc::new(statements),
        bindings: checked.bindings,
        warnings: checked.warnings,
    })
}

pub(crate) type Block = Vec<Statement>;

#[derive(Clone)]
pub(crate) struct Statement {
    pub location: SourceLocation,
    pub kind: StatementKind,
}
#[derive(Clone)]
pub(crate) enum StatementKind {
    Let(String, Expr),
    Assign(String, Expr),
    Expression(Expr),
    If(Expr, Block, Block),
    While(Expr, Block),
    For(String, Expr, Block),
    Break,
    Continue,
    Return(Option<Expr>),
    Try(Block, String, Block),
}
#[derive(Clone)]
pub(crate) struct Expr {
    pub location: SourceLocation,
    pub kind: ExprKind,
}
#[derive(Clone)]
pub(crate) enum ExprKind {
    String(String),
    Integer(i64),
    Bool(bool),
    List(Vec<Expr>),
    Variable(String),
    Unary(Unary, Box<Expr>),
    Binary(Box<Expr>, Binary, Box<Expr>),
    Call(String, Vec<Expr>, Option<Arc<Patterns>>),
    Field(Box<Expr>, String),
    Index(Box<Expr>, Box<Expr>),
    Spawn(Block),
}

fn annotate_static_patterns(block: &mut Block) -> Result<(), Diagnostic> {
    for statement in block {
        match &mut statement.kind {
            StatementKind::Let(_, expression)
            | StatementKind::Assign(_, expression)
            | StatementKind::Expression(expression)
            | StatementKind::Return(Some(expression)) => annotate_expression(expression)?,
            StatementKind::Return(None) | StatementKind::Break | StatementKind::Continue => {}
            StatementKind::If(condition, body, alternative) => {
                annotate_expression(condition)?;
                annotate_static_patterns(body)?;
                annotate_static_patterns(alternative)?;
            }
            StatementKind::While(condition, body) => {
                annotate_expression(condition)?;
                annotate_static_patterns(body)?;
            }
            StatementKind::For(_, values, body) => {
                annotate_expression(values)?;
                annotate_static_patterns(body)?;
            }
            StatementKind::Try(body, _, handler) => {
                annotate_static_patterns(body)?;
                annotate_static_patterns(handler)?;
            }
        }
    }
    Ok(())
}

fn annotate_expression(expression: &mut Expr) -> Result<(), Diagnostic> {
    match &mut expression.kind {
        ExprKind::Unary(_, inner) | ExprKind::Field(inner, _) => annotate_expression(inner)?,
        ExprKind::Binary(left, _, right) | ExprKind::Index(left, right) => {
            annotate_expression(left)?;
            annotate_expression(right)?;
        }
        ExprKind::Call(name, arguments, compiled) => {
            for argument in arguments.iter_mut() {
                annotate_expression(argument)?;
            }
            let pattern = match (name.as_str(), arguments.first()) {
                ("text" | "regex", Some(argument)) => match &argument.kind {
                    ExprKind::String(value) => Some(if name == "text" {
                        Pattern::Text(value.clone())
                    } else {
                        Pattern::Regex(value.clone())
                    }),
                    _ => None,
                },
                ("wait" | "wait_regex", Some(_)) => match arguments.get(1) {
                    Some(Expr {
                        kind: ExprKind::String(value),
                        ..
                    }) => Some(if name == "wait" {
                        Pattern::Text(value.clone())
                    } else {
                        Pattern::Regex(value.clone())
                    }),
                    _ => None,
                },
                _ => None,
            };
            if let Some(pattern) = pattern {
                if let Ok(patterns) = Patterns::new(std::slice::from_ref(&pattern)) {
                    *compiled = Some(Arc::new(patterns));
                }
            } else if name == "wait_any"
                && let Some(Expr {
                    kind: ExprKind::List(values),
                    ..
                }) = arguments.get(1)
            {
                let parts = values
                    .iter()
                    .filter_map(|value| match &value.kind {
                        ExprKind::Call(_, _, Some(compiled)) => Some(compiled.as_ref()),
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                if parts.len() == values.len()
                    && let Ok(patterns) = Patterns::combine(&parts)
                {
                    *compiled = Some(Arc::new(patterns));
                }
            }
        }
        ExprKind::List(values) => {
            for value in values {
                annotate_expression(value)?;
            }
        }
        ExprKind::Spawn(body) => annotate_static_patterns(body)?,
        ExprKind::String(_) | ExprKind::Integer(_) | ExprKind::Bool(_) | ExprKind::Variable(_) => {}
    }
    Ok(())
}
#[derive(Debug, Clone, Copy)]
pub(crate) enum Unary {
    Not,
    Negate,
}
#[derive(Debug, Clone, Copy)]
pub(crate) enum Binary {
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
    Equal,
    NotEqual,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
    And,
    Or,
}
