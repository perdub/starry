use starry_core::{
    classify_interface, collect_status, format_interfaces_summary, parse_ip_brief_addr,
    parse_ip_brief_addr_full, parse_proc_net_dev,
};

#[test]
fn parses_proc_net_dev_counters() {
    let sample = "\
Inter-|   Receive                                                |  Transmit
 face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed
    lo:   1024      10    0    0    0     0          0         0     2048      12    0    0    0     0       0          0
  eth0: 500000     400    0    0    0     0          0         0   123456     250    0    0    0     0       0          0
";
    let ifaces = parse_proc_net_dev(sample);
    assert_eq!(ifaces.len(), 2);
    assert_eq!(ifaces[0].name, "lo");
    assert_eq!(ifaces[0].kind, "loopback");
    assert_eq!(ifaces[0].rx_bytes, 1024);
    assert_eq!(ifaces[0].tx_bytes, 2048);
    assert_eq!(ifaces[1].name, "eth0");
    assert_eq!(ifaces[1].kind, "ethernet");
    assert_eq!(ifaces[1].rx_bytes, 500000);
    assert_eq!(ifaces[1].tx_bytes, 123456);
}

#[test]
fn parses_ip_brief_addr_and_state() {
    let sample = "\
lo               UNKNOWN        127.0.0.1/8 ::1/128
eth0@if12        UP             10.0.0.2/24 fd67:b00b::2/64
starry0          UP             fd67:b00b:1::1/48
";
    let map = parse_ip_brief_addr(sample);
    assert_eq!(map["lo"], vec!["127.0.0.1/8", "::1/128"]);
    assert_eq!(map["eth0"], vec!["10.0.0.2/24", "fd67:b00b::2/64"]);

    let full = parse_ip_brief_addr_full(sample);
    assert_eq!(full["eth0"].0, "UP");
    assert_eq!(full["starry0"].0, "UP");
    assert_eq!(classify_interface("starry0"), "wireguard");
    assert_eq!(classify_interface("wg0"), "wireguard");
    assert_eq!(classify_interface("docker0"), "bridge");
    assert_eq!(classify_interface("veth123"), "veth");
    assert_eq!(classify_interface("wlan0"), "wifi");
}

#[test]
fn collect_status_returns_valid_snapshot() {
    let status = collect_status();
    assert!(status.cpus >= 1);
    assert!(!status.os.is_empty());
    assert!(!status.arch.is_empty());
    let summary = format_interfaces_summary(&status.interfaces);
    assert!(summary.starts_with("ifaces="));
}
