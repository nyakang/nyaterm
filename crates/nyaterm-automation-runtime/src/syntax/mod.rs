//! A deliberately small language: terminal capabilities are the only callable operations.

mod check;
pub mod editor;
mod lexer;
mod parser;

#[cfg(test)]
mod tests;

use std::sync::Arc;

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
    let statements = parser::parse(tokens).map_err(|error| vec![error])?;
    let checked = check::check(&statements)?;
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
    Call(String, Vec<Expr>),
    Field(Box<Expr>, String),
    Index(Box<Expr>, Box<Expr>),
    Spawn(Block),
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
