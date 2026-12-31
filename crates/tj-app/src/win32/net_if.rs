//! Active IPv4 LAN interface enumeration for the mobile navigator.
//!
//! Primary path uses the Windows IP Helper API (`GetAdaptersAddresses`, UTF-16 friendly names
//! and operational status) through the `windows` crate, with a pure-stdlib UDP route probe and a
//! no-console `ipconfig` fallback. All `unsafe` Win32 interop stays confined to this module.

#![allow(dead_code)]

use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::os::windows::process::CommandExt;
use std::process::Command;

/// A single IPv4 LAN interface candidate for mobile pairing / QR URL generation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanInterface {
    pub ip: Ipv4Addr,
    pub name: String,
    pub is_virtual: bool,
    pub is_recommended: bool,
}

/// `CREATE_NO_WINDOW` process creation flag for the `ipconfig` fallback.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Enumerates active non-loopback IPv4 interfaces, ranked with real private LAN adapters first
/// (`192.168.x.x` > `10.x.x.x` > `172.16-31.x.x`) and virtual adapters deprioritized.
pub fn enumerate_lan_interfaces() -> Vec<LanInterface> {
    let mut interfaces = enumerate_via_ip_helper();
    if interfaces.is_empty() {
        if let Some(ip) = probe_primary_ipv4() {
            interfaces.push(LanInterface {
                ip,
                name: "Primary network".to_string(),
                is_virtual: false,
                is_recommended: false,
            });
        }
        if let Ok(text) = run_ipconfig() {
            for parsed in parse_ipconfig_output(&text) {
                if !interfaces.iter().any(|existing| existing.ip == parsed.ip) {
                    interfaces.push(parsed);
                }
            }
        }
    }
    rank_lan_interfaces(interfaces)
}

/// Ranks interfaces in place: real adapters before virtual, then subnet preference
/// (`192.168` > `10` > `172.16-31` > other), then numeric IP order. Marks exactly one
/// `is_recommended` interface (the best non-virtual adapter, else the best overall).
pub fn rank_lan_interfaces(mut interfaces: Vec<LanInterface>) -> Vec<LanInterface> {
    for iface in &mut interfaces {
        iface.is_recommended = false;
    }
    interfaces.sort_by_key(|iface| {
        (
            u8::from(iface.is_virtual),
            subnet_rank(iface.ip),
            u32::from(iface.ip),
        )
    });
    let best_idx = interfaces
        .iter()
        .position(|iface| !iface.is_virtual)
        .or_else(|| (!interfaces.is_empty()).then_some(0));
    if let Some(idx) = best_idx {
        interfaces[idx].is_recommended = true;
    }
    interfaces
}

/// Selects the LAN IP used for the pairing URL: an explicitly preferred IPv4 wins when present
/// in the candidate list, otherwise the recommended interface, otherwise the first candidate.
pub fn select_preferred_lan_ip(
    interfaces: &[LanInterface],
    preferred: Option<&str>,
) -> Option<Ipv4Addr> {
    if let Some(raw) = preferred {
        if let Ok(ip) = raw.trim().parse::<Ipv4Addr>() {
            if interfaces.iter().any(|iface| iface.ip == ip) {
                return Some(ip);
            }
        }
    }
    interfaces
        .iter()
        .find(|iface| iface.is_recommended)
        .or_else(|| interfaces.first())
        .map(|iface| iface.ip)
}

/// Detects the machine's primary outbound IPv4 address with a UDP connect probe (sends no packets).
pub fn detect_local_ip() -> Option<Ipv4Addr> {
    probe_primary_ipv4()
}

/// Returns `true` when the adapter name looks like a virtual / tunnel / loopback NIC.
pub fn is_virtual_adapter_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    const KEYWORDS: &[&str] = &[
        "tailscale",
        "wsl",
        "vethernet",
        "docker",
        "vmware",
        "virtualbox",
        "vbox",
        "zerotier",
        "loopback",
        "hyper-v",
        "virtual",
        "vpn",
        "wireguard",
        "wintun",
        "teredo",
        "isatap",
        "npcap",
        "bluetooth",
    ];
    if KEYWORDS.iter().any(|kw| lower.contains(kw)) {
        return true;
    }
    lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|tok| matches!(tok, "tun" | "tap"))
}

/// Returns `true` for RFC 6598 CGNAT (`100.64.0.0/10`), commonly used by Tailscale/ZeroTier.
fn is_cgnat_ip(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    a == 100 && (64..=127).contains(&b)
}

fn subnet_rank(ip: Ipv4Addr) -> u8 {
    let octets = ip.octets();
    if octets[0] == 192 && octets[1] == 168 {
        0
    } else if octets[0] == 10 {
        1
    } else if octets[0] == 172 && (16..=31).contains(&octets[1]) {
        2
    } else if is_cgnat_ip(ip) {
        4
    } else if !ip.is_private() && !ip.is_loopback() && !ip.is_link_local() {
        5
    } else {
        3
    }
}

fn is_usable_lan_ip(ip: Ipv4Addr) -> bool {
    !ip.is_loopback()
        && !ip.is_unspecified()
        && !ip.is_link_local()
        && !ip.is_multicast()
        && !ip.is_broadcast()
}

fn probe_primary_ipv4() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    // RFC 5737 TEST-NET-1: never sends packets on the wire, only consults the routing table.
    socket.connect("192.0.2.1:80").ok()?;
    match socket.local_addr().ok()? {
        SocketAddr::V4(addr) if is_usable_lan_ip(*addr.ip()) => Some(*addr.ip()),
        _ => None,
    }
}

fn enumerate_via_ip_helper() -> Vec<LanInterface> {
    use windows::Win32::NetworkManagement::IpHelper::{
        GetAdaptersAddresses, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER,
        GAA_FLAG_SKIP_MULTICAST, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};

    const NO_ERROR: u32 = 0;
    const ERROR_BUFFER_OVERFLOW: u32 = 111;
    // IF_OPER_STATUS::IfOperStatusUp = 1
    const IF_OPER_STATUS_UP: i32 = 1;

    let mut interfaces = Vec::new();
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    unsafe {
        let mut size: u32 = 16 * 1024;
        let mut buffer: Vec<usize>;
        loop {
            let word_count = (size as usize).div_ceil(std::mem::size_of::<usize>());
            buffer = vec![0usize; word_count.max(1)];
            let mut used = (buffer.len() * std::mem::size_of::<usize>()) as u32;
            let rc = GetAdaptersAddresses(
                AF_INET.0 as u32,
                flags,
                None,
                Some(buffer.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>()),
                &mut used,
            );
            if rc == ERROR_BUFFER_OVERFLOW && used > size && used <= 4 * 1024 * 1024 {
                size = used;
                continue;
            }
            if rc != NO_ERROR {
                return interfaces;
            }
            break;
        }

        let mut adapter_ptr = buffer.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        while !adapter_ptr.is_null() {
            let adapter = &*adapter_ptr;
            if adapter.OperStatus.0 == IF_OPER_STATUS_UP {
                let friendly = pwstr_to_string(adapter.FriendlyName.0);
                let desc = pwstr_to_string(adapter.Description.0);
                let name = if !friendly.is_empty() {
                    friendly.clone()
                } else if !desc.is_empty() {
                    desc.clone()
                } else {
                    format!("Network adapter {}", adapter.Anonymous1.Anonymous.IfIndex)
                };
                let name_virtual = is_virtual_adapter_name(&friendly)
                    || is_virtual_adapter_name(&desc);

                let mut unicast_ptr = adapter.FirstUnicastAddress;
                while !unicast_ptr.is_null() {
                    let node = &*unicast_ptr;
                    let sockaddr = node.Address.lpSockaddr;
                    if !sockaddr.is_null() && (*sockaddr).sa_family == AF_INET {
                        let sin = &*(sockaddr.cast::<SOCKADDR_IN>());
                        let bytes = sin.sin_addr.S_un.S_un_b;
                        let ip = Ipv4Addr::new(bytes.s_b1, bytes.s_b2, bytes.s_b3, bytes.s_b4);
                        if is_usable_lan_ip(ip)
                            && !interfaces.iter().any(|existing: &LanInterface| existing.ip == ip)
                        {
                            interfaces.push(LanInterface {
                                ip,
                                name: name.clone(),
                                is_virtual: name_virtual || is_cgnat_ip(ip),
                                is_recommended: false,
                            });
                        }
                    }
                    unicast_ptr = node.Next;
                }
            }
            adapter_ptr = adapter.Next;
        }
    }
    interfaces
}

unsafe fn pwstr_to_string(ptr: *const u16) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    while len < 512 && *ptr.add(len) != 0 {
        len += 1;
    }
    let slice = std::slice::from_raw_parts(ptr, len);
    String::from_utf16_lossy(slice).trim().to_string()
}

fn run_ipconfig() -> Result<String, std::io::Error> {
    let output = Command::new("ipconfig")
        .creation_flags(CREATE_NO_WINDOW)
        .output()?;
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Parses `ipconfig` output (English or localized) into LAN interface candidates.
fn parse_ipconfig_output(text: &str) -> Vec<LanInterface> {
    let mut out = Vec::new();
    let mut current_name = String::new();
    for raw_line in text.lines() {
        let line = raw_line.trim_end_matches('\r');
        if line.trim().is_empty() {
            continue;
        }
        if !line.starts_with(char::is_whitespace) {
            if let Some((head, _)) = line.split_once(':') {
                let head = head.trim();
                if !head.is_empty() {
                    current_name = head.to_string();
                }
            }
            continue;
        }
        let trimmed = line.trim();
        let Some((key, value)) = trimmed.split_once(':') else {
            continue;
        };
        // Match "IPv4 Address" regardless of the localized suffix (some locales print
        // "IPv4 地址", "IPv4-Adresse", etc.).
        if !key.trim_start().starts_with("IPv4") {
            continue;
        }
        let Some(token) = value.split_whitespace().next() else {
            continue;
        };
        if let Ok(ip) = token.parse::<Ipv4Addr>() {
            if !is_usable_lan_ip(ip) || out.iter().any(|e: &LanInterface| e.ip == ip) {
                continue;
            }
            let name = if current_name.is_empty() {
                "Network adapter".to_string()
            } else {
                current_name.clone()
            };
            let is_virtual = is_virtual_adapter_name(&name);
            out.push(LanInterface {
                ip,
                name,
                is_virtual,
                is_recommended: false,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn iface(ip: &str, name: &str) -> LanInterface {
        LanInterface {
            ip: ip.parse().unwrap(),
            name: name.to_string(),
            is_virtual: is_virtual_adapter_name(name),
            is_recommended: false,
        }
    }

    #[test]
    fn detects_virtual_adapter_keywords() {
        for name in [
            "Tailscale",
            "vEthernet (WSL)",
            "Docker Desktop",
            "VMware Network Adapter VMnet8",
            "VirtualBox Host-Only Network",
            "ZeroTier One [abc]",
            "Software Loopback Interface 1",
        ] {
            assert!(is_virtual_adapter_name(name), "{name} should be virtual");
        }
        for name in [
            "Realtek PCIe GbE Family Controller",
            "Intel(R) Wi-Fi 6 AX201 160MHz",
            "Ethernet",
            "Fortune Adapter",
            "Metaphor NIC",
        ] {
            assert!(!is_virtual_adapter_name(name), "{name} should be real");
        }
        assert!(is_virtual_adapter_name("utun0") || is_virtual_adapter_name("tun0") || is_virtual_adapter_name("tun"));
        assert!(is_virtual_adapter_name("tun"));
        assert!(is_virtual_adapter_name("tap-windows"));
        assert!(is_cgnat_ip("100.64.0.1".parse().unwrap()));
        assert!(is_cgnat_ip("100.127.255.254".parse().unwrap()));
        assert!(!is_cgnat_ip("100.63.255.255".parse().unwrap()));
    }

    #[test]
    fn ranks_real_private_subnets_and_deprioritizes_virtual() {
        let ranked = rank_lan_interfaces(vec![
            iface("172.20.1.5", "Ethernet"),
            iface("192.168.137.1", "vEthernet (WSL)"),
            iface("10.0.0.8", "Ethernet 2"),
            iface("192.168.1.20", "Realtek PCIe GbE"),
            iface("8.8.4.4", "Public NIC"),
        ]);
        let ips: Vec<String> = ranked.iter().map(|i| i.ip.to_string()).collect();
        assert_eq!(
            ips,
            vec![
                "192.168.1.20",
                "10.0.0.8",
                "172.20.1.5",
                "8.8.4.4",
                "192.168.137.1"
            ]
        );
        assert!(subnet_rank("100.64.0.1".parse().unwrap()) < subnet_rank("8.8.4.4".parse().unwrap()));
        assert!(ranked[0].is_recommended);
        assert_eq!(
            ranked.iter().filter(|i| i.is_recommended).count(),
            1,
            "exactly one interface should be recommended"
        );
    }

    #[test]
    fn all_virtual_still_recommends_best_candidate() {
        let ranked = rank_lan_interfaces(vec![
            iface("10.1.2.3", "Tailscale"),
            iface("192.168.56.1", "VirtualBox Host-Only Network"),
        ]);
        assert!(ranked[0].is_recommended);
        assert_eq!(ranked[0].ip, "192.168.56.1".parse::<Ipv4Addr>().unwrap());
    }

    #[test]
    fn preferred_ip_selection_overrides_recommended() {
        let ranked = rank_lan_interfaces(vec![
            iface("192.168.1.20", "Realtek PCIe GbE"),
            iface("10.0.0.8", "Ethernet 2"),
        ]);
        assert_eq!(
            select_preferred_lan_ip(&ranked, None),
            Some("192.168.1.20".parse::<Ipv4Addr>().unwrap())
        );
        assert_eq!(
            select_preferred_lan_ip(&ranked, Some("10.0.0.8")),
            Some("10.0.0.8".parse::<Ipv4Addr>().unwrap())
        );
        assert_eq!(
            select_preferred_lan_ip(&ranked, Some("192.168.99.99")),
            Some("192.168.1.20".parse::<Ipv4Addr>().unwrap())
        );
    }

    #[test]
    fn parses_ipconfig_output_into_interfaces() {
        let sample = "\r\nWindows IP Configuration\r\n\r\n\r\nEthernet adapter Ethernet:\r\n\r\n   Connection-specific DNS Suffix  . :\r\n   IPv4 Address. . . . . . . . . . . : 192.168.1.42\r\n   Subnet Mask . . . . . . . . . . . : 255.255.255.0\r\n\r\nUnknown adapter Tailscale:\r\n\r\n   IPv4 Address. . . . . . . . . . . : 100.101.102.103\r\n\r\n   IPv4 Address. . . . . . . . . . . : 127.0.0.1\r\n";
        let parsed = parse_ipconfig_output(sample);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].ip, "192.168.1.42".parse::<Ipv4Addr>().unwrap());
        assert!(!parsed[0].is_virtual);
        assert_eq!(parsed[1].ip, "100.101.102.103".parse::<Ipv4Addr>().unwrap());
        assert!(parsed[1].is_virtual);
    }
}
