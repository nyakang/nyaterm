//! NTP (SNTP) server implementation.

pub(crate) mod packet;
pub(crate) mod server;
pub(crate) mod upstream;

pub(crate) use server::NtpServer;

#[cfg(test)]
mod tests;
