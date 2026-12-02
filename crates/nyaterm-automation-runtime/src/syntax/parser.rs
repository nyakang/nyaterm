use super::lexer::{Kind, Token};
use super::{
    Binary, Block, Diagnostic, Expr, ExprKind, MAX_NESTING, SourceLocation, Statement,
    StatementKind, Unary,
};

pub(super) fn parse(tokens: Vec<Token>) -> Result<Block, Diagnostic> {
    let mut parser = Parser {
        tokens,
        cursor: 0,
        depth: 0,
    };
    let mut block = Vec::new();
    while !matches!(parser.peek().kind, Kind::End) {
        block.push(parser.statement()?);
    }
    Ok(block)
}
struct Parser {
    tokens: Vec<Token>,
    cursor: usize,
    depth: usize,
}
impl Parser {
    fn peek(&self) -> &Token {
        &self.tokens[self.cursor]
    }
    fn location(&self) -> SourceLocation {
        self.peek().location
    }
    fn take(&mut self) -> Token {
        let token = self.tokens[self.cursor].clone();
        if !matches!(token.kind, Kind::End) {
            self.cursor += 1;
        }
        token
    }
    fn symbol(&mut self, value: &str) -> bool {
        if matches!(&self.peek().kind, Kind::Symbol(found) if *found == value) {
            self.take();
            true
        } else {
            false
        }
    }
    fn keyword(&mut self, value: &str) -> bool {
        if matches!(&self.peek().kind, Kind::Ident(found) if found == value) {
            self.take();
            true
        } else {
            false
        }
    }
    fn require(&mut self, value: &str) -> Result<(), Diagnostic> {
        if self.symbol(value) {
            Ok(())
        } else {
            Err(Diagnostic::at(
                self.location(),
                format!("Expected '{value}'"),
            ))
        }
    }
    fn name(&mut self) -> Result<String, Diagnostic> {
        let token = self.take();
        if let Kind::Ident(name) = token.kind {
            if [
                "let", "if", "else", "while", "for", "in", "break", "continue", "return", "try",
                "catch", "spawn", "true", "false",
            ]
            .contains(&name.as_str())
            {
                return Err(Diagnostic::at(
                    token.location,
                    "Reserved word is not a variable name",
                ));
            }
            Ok(name)
        } else {
            Err(Diagnostic::at(token.location, "Expected a variable name"))
        }
    }
    fn nested<T>(
        &mut self,
        f: impl FnOnce(&mut Self) -> Result<T, Diagnostic>,
    ) -> Result<T, Diagnostic> {
        self.depth += 1;
        if self.depth > MAX_NESTING {
            return Err(Diagnostic::at(self.location(), "Nesting limit exceeded"));
        }
        let result = f(self);
        self.depth -= 1;
        result
    }
    fn block(&mut self) -> Result<Block, Diagnostic> {
        self.nested(|this| {
            this.require("{")?;
            let mut block = Vec::new();
            while !this.symbol("}") {
                if matches!(this.peek().kind, Kind::End) {
                    return Err(Diagnostic::at(this.location(), "Unterminated block"));
                }
                block.push(this.statement()?);
            }
            Ok(block)
        })
    }
    fn statement(&mut self) -> Result<Statement, Diagnostic> {
        let location = self.location();
        let kind = if self.keyword("let") {
            let name = self.name()?;
            self.require("=")?;
            let value = self.expression(0)?;
            self.require(";")?;
            StatementKind::Let(name, value)
        } else if self.keyword("if") {
            let condition = self.expression(0)?;
            let body = self.block()?;
            let alternative = if self.keyword("else") {
                if matches!(&self.peek().kind,Kind::Ident(name) if name=="if") {
                    vec![self.nested(|parser| parser.statement())?]
                } else {
                    self.block()?
                }
            } else {
                Vec::new()
            };
            StatementKind::If(condition, body, alternative)
        } else if self.keyword("while") {
            let condition = self.expression(0)?;
            let body = self.block()?;
            StatementKind::While(condition, body)
        } else if self.keyword("for") {
            let name = self.name()?;
            if !self.keyword("in") {
                return Err(Diagnostic::at(self.location(), "Expected 'in'"));
            }
            let values = self.expression(0)?;
            let body = self.block()?;
            StatementKind::For(name, values, body)
        } else if self.keyword("break") {
            self.require(";")?;
            StatementKind::Break
        } else if self.keyword("continue") {
            self.require(";")?;
            StatementKind::Continue
        } else if self.keyword("return") {
            let value = if self.symbol(";") {
                None
            } else {
                let value = self.expression(0)?;
                self.require(";")?;
                Some(value)
            };
            StatementKind::Return(value)
        } else if self.keyword("try") {
            let body = self.block()?;
            if !self.keyword("catch") {
                return Err(Diagnostic::at(self.location(), "Expected 'catch'"));
            }
            let name = self.name()?;
            let handler = self.block()?;
            StatementKind::Try(body, name, handler)
        } else {
            if let Kind::Ident(name) = self.peek().kind.clone()
                && self
                    .tokens
                    .get(self.cursor + 1)
                    .is_some_and(|token| matches!(token.kind, Kind::Symbol("=")))
            {
                self.take();
                self.take();
                let value = self.expression(0)?;
                self.require(";")?;
                return Ok(Statement {
                    location,
                    kind: StatementKind::Assign(name, value),
                });
            }
            let value = self.expression(0)?;
            self.require(";")?;
            StatementKind::Expression(value)
        };
        Ok(Statement { location, kind })
    }
    fn expression(&mut self, minimum: u8) -> Result<Expr, Diagnostic> {
        self.nested(|this| this.expression_inner(minimum))
    }
    fn expression_inner(&mut self, minimum: u8) -> Result<Expr, Diagnostic> {
        let token = self.take();
        let location = token.location;
        let mut left = match token.kind {
            Kind::String(value) => Expr {
                location,
                kind: ExprKind::String(value),
            },
            Kind::Integer(value) => Expr {
                location,
                kind: ExprKind::Integer(value),
            },
            Kind::Ident(name) if name == "true" || name == "false" => Expr {
                location,
                kind: ExprKind::Bool(name == "true"),
            },
            Kind::Ident(name) if name == "spawn" => Expr {
                location,
                kind: ExprKind::Spawn(self.block()?),
            },
            Kind::Ident(name) => {
                if self.symbol("(") {
                    let mut arguments = Vec::new();
                    if !self.symbol(")") {
                        loop {
                            arguments.push(self.expression(0)?);
                            if self.symbol(")") {
                                break;
                            }
                            self.require(",")?;
                        }
                    }
                    Expr {
                        location,
                        kind: ExprKind::Call(name, arguments),
                    }
                } else {
                    Expr {
                        location,
                        kind: ExprKind::Variable(name),
                    }
                }
            }
            Kind::Symbol("(") => {
                let value = self.expression(0)?;
                self.require(")")?;
                value
            }
            Kind::Symbol("[") => {
                let mut values = Vec::new();
                if !self.symbol("]") {
                    loop {
                        values.push(self.expression(0)?);
                        if self.symbol("]") {
                            break;
                        }
                        self.require(",")?;
                    }
                }
                Expr {
                    location,
                    kind: ExprKind::List(values),
                }
            }
            Kind::Symbol("!") => Expr {
                location,
                kind: ExprKind::Unary(Unary::Not, Box::new(self.expression(7)?)),
            },
            Kind::Symbol("-") => Expr {
                location,
                kind: ExprKind::Unary(Unary::Negate, Box::new(self.expression(7)?)),
            },
            _ => return Err(Diagnostic::at(location, "Expected an expression")),
        };
        expression_depth(&left)?;
        loop {
            if self.symbol(".") {
                let name = self.name()?;
                left = Expr {
                    location,
                    kind: ExprKind::Field(Box::new(left), name),
                };
                expression_depth(&left)?;
                continue;
            }
            if self.symbol("[") {
                let index = self.expression(0)?;
                self.require("]")?;
                left = Expr {
                    location,
                    kind: ExprKind::Index(Box::new(left), Box::new(index)),
                };
                expression_depth(&left)?;
                continue;
            }
            let operation = match &self.peek().kind {
                Kind::Symbol("||") => Some((1, Binary::Or)),
                Kind::Symbol("&&") => Some((2, Binary::And)),
                Kind::Symbol("==") => Some((3, Binary::Equal)),
                Kind::Symbol("!=") => Some((3, Binary::NotEqual)),
                Kind::Symbol("<") => Some((4, Binary::Less)),
                Kind::Symbol("<=") => Some((4, Binary::LessEqual)),
                Kind::Symbol(">") => Some((4, Binary::Greater)),
                Kind::Symbol(">=") => Some((4, Binary::GreaterEqual)),
                Kind::Symbol("+") => Some((5, Binary::Add)),
                Kind::Symbol("-") => Some((5, Binary::Subtract)),
                Kind::Symbol("*") => Some((6, Binary::Multiply)),
                Kind::Symbol("/") => Some((6, Binary::Divide)),
                Kind::Symbol("%") => Some((6, Binary::Remainder)),
                _ => None,
            };
            let Some((precedence, operation)) = operation else {
                break;
            };
            if precedence < minimum {
                break;
            }
            self.take();
            let right = self.expression(precedence + 1)?;
            left = Expr {
                location,
                kind: ExprKind::Binary(Box::new(left), operation, Box::new(right)),
            };
            expression_depth(&left)?;
        }
        Ok(left)
    }
}

fn expression_depth(expression: &Expr) -> Result<(), Diagnostic> {
    let mut pending = vec![(expression, 1)];
    while let Some((expression, depth)) = pending.pop() {
        if depth > MAX_NESTING {
            return Err(Diagnostic::at(
                expression.location,
                "Expression nesting limit exceeded",
            ));
        }
        match &expression.kind {
            ExprKind::Unary(_, inner) | ExprKind::Field(inner, _) => {
                pending.push((inner, depth + 1))
            }
            ExprKind::Binary(left, _, right) | ExprKind::Index(left, right) => {
                pending.push((left, depth + 1));
                pending.push((right, depth + 1));
            }
            ExprKind::Call(_, arguments) | ExprKind::List(arguments) => {
                pending.extend(arguments.iter().map(|argument| (argument, depth + 1)))
            }
            _ => {}
        }
    }
    Ok(())
}
