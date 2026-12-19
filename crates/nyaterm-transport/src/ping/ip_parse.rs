//! 目标解析与网卡枚举。
//!
//! 解析用户输入的多行地址列表（支持单行 IP、CIDR、范围），
//! 展开并去重，同时跳过注释行（# 开头）。

use std::collections::HashSet;
use std::net::Ipv4Addr;

/// 一次扫描最多展开的目标数（一个完整的 /16）。
pub const MAX_TARGETS: usize = 65_536;

/// 目标列表无法使用的原因。
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum TargetParseError {
    /// 展开后的数量超过 [`MAX_TARGETS`]。
    #[error("more than {limit} targets")]
    TooMany { limit: usize },
    /// 这一行既不是地址、CIDR、范围，也不是主机名。
    #[error("unrecognized target: {line}")]
    Invalid { line: String },
}

/// 一行输入展开后的形态。范围只记录端点，数量通过上限检查后才真正展开。
enum LineTargets {
    Single(String),
    Range { start: u32, end: u32 },
}

/// 解析用户输入的多行地址列表。
///
/// 支持：
/// - 单个 IP：`192.168.0.1`
/// - CIDR：`192.168.0.1/24`（展开并排除网络地址和广播地址，/31 /32 除外）
/// - 范围：`192.168.0.1-192.168.0.15`，或只写末段的 `192.168.0.1-15`
/// - 主机名：直接加入列表（ICMP 层会做 DNS 解析），可以包含 `-`
/// - `#` 开头的注释行跳过
/// - 自动去重，保持首次出现顺序
///
/// 无法识别的行和超过 [`MAX_TARGETS`] 的输入都会报错，而不是被悄悄丢弃。
pub fn parse_targets(input: &str) -> Result<Vec<String>, TargetParseError> {
    let mut lines: Vec<LineTargets> = Vec::new();
    // 按去重前的数量计数：先于任何分配，所以 `/0` 这样的输入不会占用内存。
    let mut total: u64 = 0;

    for raw_line in input.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let targets = parse_line(line).ok_or_else(|| TargetParseError::Invalid {
            line: line.to_string(),
        })?;
        total += match &targets {
            LineTargets::Single(_) => 1,
            LineTargets::Range { start, end } => u64::from(end - start) + 1,
        };
        if total > MAX_TARGETS as u64 {
            return Err(TargetParseError::TooMany { limit: MAX_TARGETS });
        }
        lines.push(targets);
    }

    let mut ips: Vec<String> = Vec::with_capacity(total as usize);
    let mut seen: HashSet<String> = HashSet::with_capacity(total as usize);
    let mut push = |target: String| {
        if seen.insert(target.clone()) {
            ips.push(target);
        }
    };
    for targets in lines {
        match targets {
            LineTargets::Single(target) => push(target),
            LineTargets::Range { start, end } => {
                for address in start..=end {
                    push(Ipv4Addr::from(address).to_string());
                }
            }
        }
    }
    Ok(ips)
}

fn parse_line(line: &str) -> Option<LineTargets> {
    if line.contains('/') {
        return parse_cidr(line);
    }
    if let Some((left, right)) = line.split_once('-')
        && let Ok(start) = left.trim().parse::<Ipv4Addr>()
    {
        // 左侧是地址时这一行只能是范围；否则 `-` 属于主机名。
        return parse_range(start, right.trim());
    }
    if line.chars().any(char::is_whitespace) {
        return None;
    }
    Some(LineTargets::Single(line.to_string()))
}

/// `192.168.0.1/24` → 排除网络地址和广播地址后的主机地址范围。
fn parse_cidr(line: &str) -> Option<LineTargets> {
    let (address, prefix) = line.split_once('/')?;
    let address: Ipv4Addr = address.trim().parse().ok()?;
    let prefix: u32 = prefix.trim().parse().ok()?;
    if prefix > 32 {
        return None;
    }

    // 用 u64 计算，`/0` 的 2^32 不会溢出。
    let size = 1u64 << (32 - prefix);
    let network = (u64::from(u32::from(address)) / size) * size;
    let last = network + size - 1;
    let (start, end) = if prefix >= 31 {
        (network, last)
    } else {
        (network + 1, last - 1)
    };
    Some(LineTargets::Range {
        start: start as u32,
        end: end as u32,
    })
}

/// `start` 之后的部分：完整地址，或只替换末段的 0–255 整数。
fn parse_range(start: Ipv4Addr, end: &str) -> Option<LineTargets> {
    let end = match end.parse::<Ipv4Addr>() {
        Ok(end) => end,
        Err(_) => {
            let last_octet: u8 = end.parse().ok()?;
            let [a, b, c, _] = start.octets();
            Ipv4Addr::new(a, b, c, last_octet)
        }
    };
    let (start, end) = (u32::from(start), u32::from(end));
    (start <= end).then_some(LineTargets::Range { start, end })
}

// ============================================================================
// 测试
// ============================================================================

#[cfg(test)]
mod tests {
    use super::{MAX_TARGETS, TargetParseError, parse_targets};

    fn parsed(input: &str) -> Vec<String> {
        parse_targets(input).expect("valid targets")
    }

    fn invalid(line: &str) -> Result<Vec<String>, TargetParseError> {
        Err(TargetParseError::Invalid {
            line: line.to_string(),
        })
    }

    #[test]
    fn parse_ipv4_single() {
        assert_eq!(parsed("192.168.0.1"), vec!["192.168.0.1"]);
    }

    #[test]
    fn parse_ipv4_cidr_24() {
        let ips = parsed("10.0.0.0/24");
        assert_eq!(ips.len(), 254);
        assert_eq!(ips.first().unwrap(), "10.0.0.1");
        assert_eq!(ips.last().unwrap(), "10.0.0.254");
    }

    #[test]
    fn a_cidr_is_expanded_from_its_network_address() {
        let ips = parsed("10.0.0.77/30");
        assert_eq!(ips, vec!["10.0.0.77", "10.0.0.78"]);
    }

    #[test]
    fn parse_ipv4_cidr_31_keeps_both() {
        assert_eq!(parsed("10.0.0.0/31"), vec!["10.0.0.0", "10.0.0.1"]);
        assert_eq!(parsed("10.0.0.9/32"), vec!["10.0.0.9"]);
    }

    #[test]
    fn parse_ipv4_range() {
        let ips = parsed("10.0.0.1-10.0.0.5");
        assert_eq!(ips.len(), 5);
        assert!(ips.contains(&"10.0.0.3".to_string()));
    }

    #[test]
    fn a_range_may_name_only_its_last_octet() {
        let ips = parsed("192.168.0.1-15");
        assert_eq!(ips.len(), 15);
        assert_eq!(ips.first().unwrap(), "192.168.0.1");
        assert_eq!(ips.last().unwrap(), "192.168.0.15");
    }

    #[test]
    fn parse_skips_comments_and_blanks() {
        let input = "# comment\n\n10.0.0.1\n# another\n10.0.0.2";
        assert_eq!(parsed(input), vec!["10.0.0.1", "10.0.0.2"]);
    }

    #[test]
    fn parse_dedupes() {
        let input = "10.0.0.1\n10.0.0.1\n10.0.0.1-10.0.0.2";
        assert_eq!(parsed(input).len(), 2);
    }

    #[test]
    fn parse_keeps_hostnames() {
        assert_eq!(
            parsed("example.com\nlocalhost"),
            vec!["example.com", "localhost"]
        );
    }

    #[test]
    fn a_hyphenated_hostname_is_kept_as_a_hostname() {
        assert_eq!(parsed("my-host.lan\nnas-01"), vec!["my-host.lan", "nas-01"]);
    }

    #[test]
    fn an_unusable_line_is_reported_instead_of_skipped() {
        assert_eq!(parse_targets("10.0.0.0/33"), invalid("10.0.0.0/33"));
        assert_eq!(parse_targets("not-an-ip/24"), invalid("not-an-ip/24"));
        assert_eq!(
            parse_targets("10.0.0.9-10.0.0.1"),
            invalid("10.0.0.9-10.0.0.1")
        );
        assert_eq!(parse_targets("10.0.0.1-host"), invalid("10.0.0.1-host"));
        assert_eq!(parse_targets("10.0.0.1-300"), invalid("10.0.0.1-300"));
        assert_eq!(
            parse_targets("10.0.0.1\n10.0.0.1 10.0.0.2"),
            invalid("10.0.0.1 10.0.0.2")
        );
    }

    #[test]
    fn an_oversized_request_is_refused_before_it_is_expanded() {
        let too_many = Err(TargetParseError::TooMany { limit: MAX_TARGETS });
        assert_eq!(parse_targets("0.0.0.0/0"), too_many);
        assert_eq!(parse_targets("10.0.0.0/8"), too_many);
        assert_eq!(parse_targets("0.0.0.0-255.255.255.255"), too_many);
        // 每一行各自合法，加起来才超过上限。
        assert_eq!(
            parse_targets("10.0.0.0/16\n10.1.0.0/16\n10.2.0.1"),
            too_many
        );
    }

    #[test]
    fn a_full_slash_16_fits_the_limit() {
        let ips = parsed("172.16.0.0/16");
        assert_eq!(ips.len(), 65_534);
        assert_eq!(ips.first().unwrap(), "172.16.0.1");
        assert_eq!(ips.last().unwrap(), "172.16.255.254");
    }
}
