//! Ping sweep — 原生 ICMP 批量并发扫描。
//!
//! 设计目标：
//! - 纯 Rust FFI，无外部进程依赖
//! - Windows 走 iphlpapi.dll::IcmpSendEcho（普通权限）
//! - Unix 走 SOCK_DGRAM + IPPROTO_ICMP（普通权限，无需 root）
//! - 固定线程池 + mpsc 派发，每个目标完成后立即回调
//! - 支持一次性扫描（整批结束发 BatchDone）和持续循环扫描（每轮结束发 RoundDone）
//!
//! Desktop 通过 `PingSweepRunner::start` 启动，拿到 receiver 后
//! 用 PUMP_INTERVAL 定时 drain 事件，不阻塞 UI 线程。

mod ip_parse;
mod platform;
mod sweep;

pub use ip_parse::{MAX_TARGETS, TargetParseError, parse_targets};
/// Shared with the network scan's liveness probe so both tools use one ICMP
/// implementation.
pub(crate) use platform::ping_one;
pub use sweep::{
    PingBatchDone, PingEvent, PingResult, PingRoundDone, PingSweepConfig, PingSweepRunner,
    get_recommended_concurrency,
};
