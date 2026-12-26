use crate::expect::{MatchResult, Pattern, Patterns};
use crate::host::{AutomationError, ErrorKind};
use nyaterm_core::automation::{SecretRef, SessionHandle};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

pub(super) struct Memory {
    used: AtomicUsize,
    limit: usize,
}
impl Memory {
    pub fn new(limit: usize) -> Self {
        Self {
            used: AtomicUsize::new(0),
            limit,
        }
    }
    pub fn allocate(self: &Arc<Self>, bytes: usize) -> Result<Allocation, AutomationError> {
        self.used
            .try_update(Ordering::AcqRel, Ordering::Acquire, |used| {
                used.checked_add(bytes).filter(|next| *next <= self.limit)
            })
            .map_err(|_| {
                AutomationError::new(ErrorKind::Limit, "Script value memory budget exceeded")
            })?;
        Ok(Allocation {
            memory: self.clone(),
            bytes,
        })
    }
}
pub(super) struct Allocation {
    memory: Arc<Memory>,
    bytes: usize,
}
impl Drop for Allocation {
    fn drop(&mut self) {
        self.memory.used.fetch_sub(self.bytes, Ordering::AcqRel);
    }
}
pub(super) struct Text {
    pub value: String,
    _allocation: Allocation,
}
pub(super) struct List {
    pub values: Vec<Value>,
    depth: usize,
    _allocation: Allocation,
}
pub(super) struct PatternValue {
    pub compiled: Arc<Patterns>,
    _allocation: Allocation,
}
pub(super) struct ErrorValue {
    pub error: AutomationError,
    _allocation: Allocation,
}
pub(super) struct Match {
    pub result: MatchResult,
    _allocation: Allocation,
}
#[derive(Clone)]
pub(super) enum Value {
    Unit,
    Bool(bool),
    Integer(i64),
    String(Arc<Text>),
    List(Arc<List>),
    Session(SessionHandle),
    Secret(Arc<SecretRef>),
    Task(u64),
    Pattern(Arc<PatternValue>),
    Match(Arc<Match>),
    Error(Arc<ErrorValue>),
}
impl Value {
    pub fn string(value: String, memory: &Arc<Memory>) -> Result<Self, AutomationError> {
        let allocation = memory.allocate(value.len())?;
        Ok(Self::String(Arc::new(Text {
            value,
            _allocation: allocation,
        })))
    }
    pub fn list(values: Vec<Value>, memory: &Arc<Memory>) -> Result<Self, AutomationError> {
        let depth = 1 + values
            .iter()
            .map(|value| {
                if let Self::List(list) = value {
                    list.depth
                } else {
                    0
                }
            })
            .max()
            .unwrap_or(0);
        if depth > 64 {
            return Err(AutomationError::new(
                ErrorKind::Limit,
                "Value nesting limit exceeded",
            ));
        }
        let allocation =
            memory.allocate(values.len().saturating_mul(std::mem::size_of::<Value>()))?;
        Ok(Self::List(Arc::new(List {
            values,
            depth,
            _allocation: allocation,
        })))
    }
    pub fn pattern_with_compiled(
        pattern: Pattern,
        compiled: Arc<Patterns>,
        memory: &Arc<Memory>,
    ) -> Result<Self, AutomationError> {
        let bytes = match &pattern {
            Pattern::Text(value) | Pattern::Regex(value) => value.len(),
        };
        let allocation = memory.allocate(bytes)?;
        Ok(Self::Pattern(Arc::new(PatternValue {
            compiled,
            _allocation: allocation,
        })))
    }
    pub fn error(error: AutomationError, memory: &Arc<Memory>) -> Result<Self, AutomationError> {
        let allocation = memory.allocate(error.message.len())?;
        Ok(Self::Error(Arc::new(ErrorValue {
            error,
            _allocation: allocation,
        })))
    }
    pub fn matched(result: MatchResult, memory: &Arc<Memory>) -> Result<Self, AutomationError> {
        let allocation = memory.allocate(
            result.text.len()
                + result.groups.iter().map(String::len).sum::<usize>()
                + result.groups.len() * std::mem::size_of::<String>(),
        )?;
        Ok(Self::Match(Arc::new(Match {
            result,
            _allocation: allocation,
        })))
    }
    pub fn handles(&self) -> bool {
        match self {
            Self::Session(_) | Self::Task(_) => true,
            Self::List(list) => list.values.iter().any(Self::handles),
            _ => false,
        }
    }
    pub fn text(&self) -> Result<&str, AutomationError> {
        if let Self::String(text) = self {
            Ok(&text.value)
        } else {
            Err(type_error())
        }
    }
    pub fn integer(&self) -> Result<i64, AutomationError> {
        if let Self::Integer(value) = self {
            Ok(*value)
        } else {
            Err(type_error())
        }
    }
    pub fn boolean(&self) -> Result<bool, AutomationError> {
        if let Self::Bool(value) = self {
            Ok(*value)
        } else {
            Err(type_error())
        }
    }
    pub fn session(&self) -> Result<SessionHandle, AutomationError> {
        if let Self::Session(value) = self {
            Ok(value.clone())
        } else {
            Err(type_error())
        }
    }
    pub fn task(&self) -> Result<u64, AutomationError> {
        if let Self::Task(value) = self {
            Ok(*value)
        } else {
            Err(type_error())
        }
    }
    pub fn equal(&self, other: &Self) -> Result<bool, AutomationError> {
        match (self, other) {
            (Self::Unit, Self::Unit) => Ok(true),
            (Self::Bool(a), Self::Bool(b)) => Ok(a == b),
            (Self::Integer(a), Self::Integer(b)) => Ok(a == b),
            (Self::String(a), Self::String(b)) => Ok(a.value == b.value),
            (Self::List(a), Self::List(b)) => {
                if a.values.len() != b.values.len() {
                    return Ok(false);
                }
                for (a, b) in a.values.iter().zip(&b.values) {
                    if !a.equal(b)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            _ => Err(type_error()),
        }
    }
}
pub(super) fn type_error() -> AutomationError {
    AutomationError::new(ErrorKind::Type, "Value has an incompatible type")
}
