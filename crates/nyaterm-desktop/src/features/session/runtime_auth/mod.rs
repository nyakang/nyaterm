//! Runtime SSH credential selection and deferred persistence.
mod runtime;
mod state;
mod view;

pub(in crate::features) use view::server_message_text;

pub(in crate::features) use state::{
    CredentialResponseSender, RuntimeAuthenticationContext, RuntimeAuthenticationForm,
};
