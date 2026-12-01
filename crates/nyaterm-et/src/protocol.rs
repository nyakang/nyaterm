//! Wire field numbers are a compatibility contract with ET protocol 6.
use prost::Message;

pub const KEEP_ALIVE: u8 = 0;
pub const TERMINAL_BUFFER: u8 = 1;
pub const TERMINAL_INFO: u8 = 2;
pub const EXIT_STATUS: u8 = 12;
pub const INITIAL_RESPONSE: u8 = 252;
pub const INITIAL_PAYLOAD: u8 = 253;

#[derive(Clone, PartialEq, Message)]
pub struct ConnectRequest {
    #[prost(string, tag = "1")]
    pub id: String,
    #[prost(int32, tag = "2")]
    pub version: i32,
    #[prost(bool, tag = "4")]
    pub supports_challenge: bool,
    #[prost(string, tag = "5")]
    pub software: String,
}
#[derive(Clone, PartialEq, Message)]
pub struct ConnectResponse {
    #[prost(int32, tag = "1")]
    pub status: i32,
    #[prost(bytes = "vec", optional, tag = "3")]
    pub challenge: Option<Vec<u8>>,
    #[prost(bool, tag = "4")]
    pub reset: bool,
    #[prost(bytes = "vec", tag = "5")]
    pub proof: Vec<u8>,
    #[prost(bytes = "vec", tag = "6")]
    pub salt: Vec<u8>,
}
#[derive(Clone, PartialEq, Message)]
pub struct ConnectAuth {
    #[prost(bytes = "vec", tag = "1")]
    pub proof: Vec<u8>,
}
#[derive(Clone, PartialEq, Message)]
pub struct SequenceHeader {
    #[prost(int32, tag = "1")]
    pub sequence: i32,
    #[prost(bool, tag = "2")]
    pub reset: bool,
    #[prost(bytes = "vec", tag = "3")]
    pub salt: Vec<u8>,
}
#[derive(Clone, PartialEq, Message)]
pub struct Catchup {
    #[prost(bytes = "vec", repeated, tag = "1")]
    pub packets: Vec<Vec<u8>>,
}
#[derive(Clone, PartialEq, Message)]
pub struct InitialPayload {
    #[prost(map = "string, string", tag = "3")]
    pub environment: std::collections::HashMap<String, String>,
    #[prost(bool, tag = "6")]
    pub supports_exit_status: bool,
}
#[derive(Clone, PartialEq, Message)]
pub struct InitialResponse {
    #[prost(string, tag = "1")]
    pub error: String,
}
#[derive(Clone, PartialEq, Message)]
pub struct TerminalBuffer {
    #[prost(bytes = "vec", tag = "1")]
    pub data: Vec<u8>,
}
#[derive(Clone, PartialEq, Message)]
pub struct TerminalInfo {
    #[prost(int32, tag = "2")]
    pub rows: i32,
    #[prost(int32, tag = "3")]
    pub cols: i32,
    #[prost(int32, tag = "4")]
    pub width: i32,
    #[prost(int32, tag = "5")]
    pub height: i32,
    #[prost(int32, tag = "6")]
    pub command: i32,
    #[prost(int32, tag = "7")]
    pub command_version: i32,
}
#[derive(Clone, PartialEq, Message)]
pub struct ExitStatus {
    #[prost(int32, tag = "1")]
    pub code: i32,
}
