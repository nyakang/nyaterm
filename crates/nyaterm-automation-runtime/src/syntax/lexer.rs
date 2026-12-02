use super::{Diagnostic, SourceLocation};

#[derive(Clone, PartialEq)]
pub(super) enum Kind {
    Ident(String),
    String(String),
    Integer(i64),
    Symbol(&'static str),
    End,
}
#[derive(Clone)]
pub(super) struct Token {
    pub kind: Kind,
    pub location: SourceLocation,
}

pub(super) fn lex(source: &str) -> Result<Vec<Token>, Diagnostic> {
    let mut lexer = Lexer {
        source,
        offset: 0,
        line: 1,
        column: 1,
    };
    let mut tokens = Vec::new();
    while let Some(ch) = lexer.peek() {
        if ch.is_whitespace() {
            lexer.take();
            continue;
        }
        if lexer.rest().starts_with("//") {
            while lexer.peek().is_some_and(|ch| ch != '\n') {
                lexer.take();
            }
            continue;
        }
        let location = lexer.location();
        let kind = if ch == '"' || lexer.rest().starts_with("r\"") {
            let raw = ch == 'r';
            if raw {
                lexer.take();
            }
            lexer.take();
            let mut value = String::new();
            loop {
                let next = lexer
                    .take()
                    .ok_or_else(|| Diagnostic::at(location, "Unterminated string"))?;
                if next == '"' {
                    break;
                }
                if next == '\\' && !raw {
                    let escaped = lexer
                        .take()
                        .ok_or_else(|| Diagnostic::at(location, "Unterminated escape"))?;
                    value.push(match escaped {
                        'n' => '\n', 'r' => '\r', 't' => '\t', '\\' => '\\', '"' => '"',
                        _ => return Err(Diagnostic::at(lexer.location(), "Unsupported string escape; use a raw r\"...\" string for regular expressions")),
                    });
                } else {
                    value.push(next);
                }
            }
            Kind::String(value)
        } else if ch.is_ascii_digit() {
            let start = lexer.offset;
            while lexer.peek().is_some_and(|ch| ch.is_ascii_digit()) {
                lexer.take();
            }
            Kind::Integer(
                source[start..lexer.offset]
                    .parse()
                    .map_err(|_| Diagnostic::at(location, "Integer is out of range"))?,
            )
        } else if ch == '_' || ch.is_ascii_alphabetic() {
            let start = lexer.offset;
            while lexer
                .peek()
                .is_some_and(|ch| ch == '_' || ch.is_ascii_alphanumeric())
            {
                lexer.take();
            }
            Kind::Ident(source[start..lexer.offset].to_string())
        } else {
            let symbol = [
                "==", "!=", "<=", ">=", "&&", "||", "{", "}", "(", ")", "[", "]", ";", ",", ".",
                "=", "+", "-", "*", "/", "%", "!", "<", ">",
            ]
            .into_iter()
            .find(|symbol| lexer.rest().starts_with(symbol))
            .ok_or_else(|| Diagnostic::at(location, "Unexpected character"))?;
            for _ in symbol.chars() {
                lexer.take();
            }
            Kind::Symbol(symbol)
        };
        tokens.push(Token { kind, location });
    }
    tokens.push(Token {
        kind: Kind::End,
        location: lexer.location(),
    });
    Ok(tokens)
}

struct Lexer<'a> {
    source: &'a str,
    offset: usize,
    line: usize,
    column: usize,
}
impl Lexer<'_> {
    fn rest(&self) -> &str {
        &self.source[self.offset..]
    }
    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }
    fn take(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.offset += ch.len_utf8();
        if ch == '\n' {
            self.line += 1;
            self.column = 1;
        } else {
            self.column += 1;
        }
        Some(ch)
    }
    fn location(&self) -> SourceLocation {
        SourceLocation {
            line: self.line,
            column: self.column,
        }
    }
}
