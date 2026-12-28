//! UI-independent contracts shared by terminal automation adapters.

pub mod stream;
pub mod trigger_matcher;

/// A handle is valid only for this particular terminal input instance.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SessionHandle {
    pub id: String,
    pub instance: u64,
}

impl std::fmt::Debug for SessionHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SessionHandle")
            .field("instance", &self.instance)
            .finish_non_exhaustive()
    }
}

/// Names a run-local credential binding. The runtime never receives its plaintext.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretRef {
    pub alias: String,
}

impl std::fmt::Debug for SecretRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretRef(<redacted>)")
    }
}
