use std::fs;
use std::process::Command;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// Снимок состояния сервера и его сети, собираемый демоном `starry agent`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AgentStatus {
    pub timestamp_unix: u64,
    pub hostname: String,
    pub os: String,
    pub arch: String,
    pub cpus: usize,
    pub mem_used_mib: Option<u64>,
    pub mem_total_mib: Option<u64>,
    pub interfaces: Vec<NetworkInterface>,
}

/// Информация об одном сетевом интерфейсе.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NetworkInterface {
    pub name: String,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    pub addrs: Vec<String>,
}

/// Собирает текущее состояние хоста и сети.
pub fn collect_status() -> AgentStatus {
    let timestamp_unix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    let hostname = read_hostname();
    let cpus = thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);
    let (mem_used_mib, mem_total_mib) = read_mem_mib();
    let interfaces = collect_interfaces();

    AgentStatus {
        timestamp_unix,
        hostname,
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        cpus,
        mem_used_mib,
        mem_total_mib,
        interfaces,
    }
}

/// Запускает цикл мониторинга с заданным интервалом в секундах.
pub fn run_monitor_loop(interval_secs: u64) -> Result<(), Box<dyn std::error::Error>> {
    let interval = Duration::from_secs(interval_secs.max(1));
    loop {
        let status = collect_status();
        let line = serde_json::to_string(&status)?;
        println!("{line}");
        thread::sleep(interval);
    }
}

fn read_hostname() -> String {
    if let Ok(content) = fs::read_to_string("/etc/hostname") {
        let h = content.trim();
        if !h.is_empty() {
            return h.to_string();
        }
    }
    std::env::var("HOSTNAME")
        .or_else(|_| std::env::var("COMPUTERNAME"))
        .unwrap_or_else(|_| "unknown".to_string())
}

fn read_mem_mib() -> (Option<u64>, Option<u64>) {
    let Ok(meminfo) = fs::read_to_string("/proc/meminfo") else {
        return (None, None);
    };
    let mut total_kib = None;
    let mut avail_kib = None;

    for line in meminfo.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            total_kib = rest
                .split_whitespace()
                .next()
                .and_then(|v| v.parse::<u64>().ok());
        } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
            avail_kib = rest
                .split_whitespace()
                .next()
                .and_then(|v| v.parse::<u64>().ok());
        }
    }

    match (total_kib, avail_kib) {
        (Some(t), Some(a)) => (Some(t.saturating_sub(a) / 1024), Some(t / 1024)),
        (Some(t), None) => (None, Some(t / 1024)),
        _ => (None, None),
    }
}

fn collect_interfaces() -> Vec<NetworkInterface> {
    let mut ifaces = parse_proc_net_dev(&fs::read_to_string("/proc/net/dev").unwrap_or_default());

    if let Ok(output) = Command::new("ip").args(["-brief", "addr"]).output()
        && output.status.success()
    {
        let text = String::from_utf8_lossy(&output.stdout);
        let addr_map = parse_ip_brief_addr(&text);
        for iface in &mut ifaces {
            if let Some(addrs) = addr_map.get(&iface.name) {
                iface.addrs.clone_from(addrs);
            }
        }
    }

    ifaces
}

/// Парсит `/proc/net/dev` в список интерфейсов со счётчиками rx/tx.
pub fn parse_proc_net_dev(content: &str) -> Vec<NetworkInterface> {
    let mut out = Vec::new();
    for line in content.lines().skip(2) {
        let Some((name_part, stats_part)) = line.split_once(':') else {
            continue;
        };
        let name = name_part.trim();
        if name.is_empty() {
            continue;
        }
        let cols: Vec<&str> = stats_part.split_whitespace().collect();
        if cols.len() < 9 {
            continue;
        }
        let rx_bytes = cols[0].parse::<u64>().unwrap_or(0);
        let tx_bytes = cols[8].parse::<u64>().unwrap_or(0);
        out.push(NetworkInterface {
            name: name.to_string(),
            rx_bytes,
            tx_bytes,
            addrs: Vec::new(),
        });
    }
    out
}

/// Парсит вывод `ip -brief addr` в отображение `имя интерфейса -> список адресов`.
pub fn parse_ip_brief_addr(output: &str) -> std::collections::BTreeMap<String, Vec<String>> {
    let mut map = std::collections::BTreeMap::new();
    for line in output.lines() {
        let mut parts = line.split_whitespace();
        let Some(raw_name) = parts.next() else {
            continue;
        };
        let name = raw_name.split('@').next().unwrap_or(raw_name);
        // Второй столбец — состояние (UP/DOWN/UNKNOWN), далее идут адреса.
        let _state = parts.next();
        let addrs: Vec<String> = parts.map(ToString::to_string).collect();
        map.insert(name.to_string(), addrs);
    }
    map
}
