//! 目标解析与网卡枚举。
//!
//! 解析用户输入的多行地址列表（支持单行 IP、CIDR、范围），
//! 展开并去重，同时跳过注释行（# 开头）。

use std::collections::HashSet;
use std::net::Ipv4Addr;

/// 解析用户输入的多行地址列表。
///
/// 支持：
/// - 单个 IP：`192.168.0.1`
/// - CIDR：`192.168.0.1/24`（展开并排除网络地址和广播地址，/31 /32 除外）
/// - 范围：`192.168.0.1-192.168.0.15`
/// - 主机名：直接加入列表（ICMP 层会做 DNS 解析）
/// - `#` 开头的注释行跳过
/// - 自动去重，保持首次出现顺序
pub fn parse_targets(input: &str) -> Vec<String> {
    let mut ips: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    for raw_line in input.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        let expanded: Option<Vec<String>> = if line.contains('/') {
            expand_cidr(line)
        } else if line.contains('-') && !line.starts_with('-') && !line.ends_with('-') {
            expand_range(line)
        } else {
            // 单个 IP 或主机名（ICMP 层会做 DNS 解析），直接加入
            Some(vec![line.to_string()])
        };

        if let Some(list) = expanded {
            for ip in list {
                if seen.insert(ip.clone()) {
                    ips.push(ip);
                }
            }
        }
    }

    ips
}

/// 展开 CIDR：`192.168.0.1/24` → 排除网络地址和广播地址后的主机 IP
fn expand_cidr(s: &str) -> Option<Vec<String>> {
    let parts: Vec<&str> = s.split('/').collect();
    if parts.len() != 2 {
        return None;
    }
    let ip: Ipv4Addr = parts[0].parse().ok()?;
    let prefix: u32 = parts[1].parse().ok()?;
    if prefix > 32 {
        return None;
    }

    let ip_u32 = u32::from(ip);
    let mask = if prefix == 0 {
        0u32
    } else {
        u32::MAX << (32 - prefix)
    };
    let network = ip_u32 & mask;
    let num_hosts = 1u32 << (32 - prefix);

    let (start, end) = if prefix >= 31 {
        (0u32, num_hosts - 1)
    } else {
        (1u32, num_hosts - 2)
    };

    let mut result = Vec::with_capacity((end - start + 1) as usize);
    for i in start..=end {
        result.push(Ipv4Addr::from(network + i).to_string());
    }
    Some(result)
}

/// 展开范围：`192.168.0.1-192.168.0.15`
fn expand_range(s: &str) -> Option<Vec<String>> {
    let parts: Vec<&str> = s.split('-').collect();
    if parts.len() != 2 {
        return None;
    }
    let start: Ipv4Addr = parts[0].trim().parse().ok()?;
    let end: Ipv4Addr = parts[1].trim().parse().ok()?;

    let start_u32 = u32::from(start);
    let end_u32 = u32::from(end);
    if start_u32 > end_u32 {
        return None;
    }

    let mut result = Vec::with_capacity((end_u32 - start_u32 + 1) as usize);
    for i in start_u32..=end_u32 {
        result.push(Ipv4Addr::from(i).to_string());
    }
    Some(result)
}

// ============================================================================
// 测试
// ============================================================================

#[cfg(test)]
mod tests {
    use super::parse_targets;

    #[test]
    fn parse_ipv4_single() {
        assert_eq!(parse_targets("192.168.0.1"), vec!["192.168.0.1"]);
    }

    #[test]
    fn parse_ipv4_cidr_24() {
        let ips = parse_targets("10.0.0.0/24");
        assert_eq!(ips.len(), 254);
        assert_eq!(ips.first().unwrap(), "10.0.0.1");
        assert_eq!(ips.last().unwrap(), "10.0.0.254");
    }

    #[test]
    fn parse_ipv4_cidr_31_keeps_both() {
        let ips = parse_targets("10.0.0.0/31");
        assert_eq!(ips.len(), 2);
    }

    #[test]
    fn parse_ipv4_range() {
        let ips = parse_targets("10.0.0.1-10.0.0.5");
        assert_eq!(ips.len(), 5);
        assert!(ips.contains(&"10.0.0.3".to_string()));
    }

    #[test]
    fn parse_skips_comments_and_blanks() {
        let input = "# comment\n\n10.0.0.1\n# another\n10.0.0.2";
        let ips = parse_targets(input);
        assert_eq!(ips, vec!["10.0.0.1", "10.0.0.2"]);
    }

    #[test]
    fn parse_dedupes() {
        let input = "10.0.0.1\n10.0.0.1\n10.0.0.1-10.0.0.2";
        let ips = parse_targets(input);
        assert_eq!(ips.len(), 2);
    }

    #[test]
    fn parse_keeps_hostnames() {
        let ips = parse_targets("example.com\nlocalhost");
        assert_eq!(ips.len(), 2);
    }

    #[test]
    fn cidr_invalid() {
        assert!(parse_targets("10.0.0.0/33").is_empty());
        assert!(parse_targets("not-an-ip/24").is_empty());
    }
}
