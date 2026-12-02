//! Credential prompt detection, authorization, interaction and presentation.
mod apply;
mod detection;
mod interaction;
mod view;

const PENDING_PASSWORD_TTL_MS: u64 = 60_000;
const CREDENTIAL_PROMPT_INPUT_TTL_MS: u64 = 120_000;

#[cfg(test)]
mod tests;
