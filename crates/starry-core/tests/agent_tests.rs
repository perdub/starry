use starry_core::{collect_status, parse_ip_brief_addr, parse_proc_net_dev};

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
    assert_eq!(ifaces[0].rx_bytes, 1024);
    assert_eq!(ifaces[0].tx_bytes, 2048);
    assert_eq!(ifaces[1].name, "eth0");
    assert_eq!(ifaces[1].rx_bytes, 500000);
    assert_eq!(ifaces[1].tx_bytes, 123456);
}

#[test]
fn parses_ip_brief_addr() {
    let sample = "\
lo               UNKNOWN        127.0.0.1/8 ::1/128
eth0@if12        UP             10.0.0.2/24 fd67:b00b::2/64
";
    let map = parse_ip_brief_addr(sample);
    assert_eq!(map["lo"], vec!["127.0.0.1/8", "::1/128"]);
    assert_eq!(map["eth0"], vec!["10.0.0.2/24", "fd67:b00b::2/64"]);
}

#[test]
fn collect_status_returns_valid_snapshot() {
    let status = collect_status();
    assert!(status.cpus >= 1);
    assert!(!status.os.is_empty());
    assert!(!status.arch.is_empty());
}
