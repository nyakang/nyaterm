//! Bounded NyaScript interpreter. Desktop authorizes every host side effect.

pub mod expect;
pub mod host;
pub mod runtime;
pub mod syntax;

mod builtins;

#[cfg(test)]
mod tests;
