use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// Снимок состояния сервера и его сети, собираемый демоном `starry-agent`.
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

/// Информация об одном обнаруженном сетевом интерфейсе.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NetworkInterface {
    pub name: String,
    #[serde(default = "default_state")]
    pub state: String,
    #[serde(default)]
    pub is_up: bool,
    #[serde(default = "default_kind")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mac: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mtu: Option<u32>,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    pub addrs: Vec<String>,
}

fn default_state() -> String {
    "UNKNOWN".to_string()
}

fn default_kind() -> String {
    "virtual".to_string()
}

/// Собирает текущее состояние хоста и все обнаруженные сетевые интерфейсы.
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

/// Короткая строка с перечнем интерфейсов и адресов для вывода в `starry hosts ls`.
pub fn format_interfaces_summary(interfaces: &[NetworkInterface]) -> String {
    if interfaces.is_empty() {
        return "ifaces=0".to_string();
    }
    let items: Vec<String> = interfaces
        .iter()
        .map(|iface| {
            if iface.addrs.is_empty() {
                format!("{}({})", iface.name, iface.state)
            } else {
                format!("{}({})={}", iface.name, iface.state, iface.addrs.join(","))
            }
        })
        .collect();
    format!("ifaces=[{}]", items.join(" "))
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
    let mut by_name: BTreeMap<String, NetworkInterface> = BTreeMap::new();

    for iface in parse_proc_net_dev(&fs::read_to_string("/proc/net/dev").unwrap_or_default()) {
        by_name.insert(iface.name.clone(), iface);
    }

    // Объединяем с `ip -brief addr`, чтобы не потерять интерфейсы без записи в /proc/net/dev.
    if let Ok(output) = Command::new("ip").args(["-brief", "addr"]).output()
        && output.status.success()
    {
        let text = String::from_utf8_lossy(&output.stdout);
        let parsed = parse_ip_brief_addr_full(&text);
        for (name, (state, addrs)) in parsed {
            let entry = by_name
                .entry(name.clone())
                .or_insert_with(|| NetworkInterface {
                    name: name.clone(),
                    state: state.clone(),
                    is_up: state.eq_ignore_ascii_case("UP"),
                    kind: classify_interface(&name),
                    mac: None,
                    mtu: None,
                    rx_bytes: 0,
                    tx_bytes: 0,
                    addrs: Vec::new(),
                });
            entry.state = state.clone();
            entry.is_up = state.eq_ignore_ascii_case("UP");
            entry.addrs = addrs;
        }
    }

    // Дополняем метаданными из /sys/class/net/<iface> (если доступно на Linux).
    for (name, iface) in &mut by_name {
        let sys_dir = Path::new("/sys/class/net").join(name);
        if sys_dir.is_dir() {
            if let Ok(mac) = fs::read_to_string(sys_dir.join("address")) {
                let mac = mac.trim();
                if !mac.is_empty() && mac != "00:00:00:00:00:00" {
                    iface.mac = Some(mac.to_string());
                }
            }
            if let Ok(mtu) = fs::read_to_string(sys_dir.join("mtu")) {
                iface.mtu = mtu.trim().parse::<u32>().ok();
            }
            if iface.state == "UNKNOWN"
                && let Ok(oper) = fs::read_to_string(sys_dir.join("operstate"))
            {
                let s = oper.trim().to_ascii_uppercase();
                if !s.is_empty() {
                    iface.state = s.clone();
                    iface.is_up = s == "UP";
                }
            }
            if sys_dir.join("wireless").is_dir() {
                iface.kind = "wifi".to_string();
            }
        }
    }

    by_name.into_values().collect()
}

/// Классифицирует тип сетевого интерфейса по его имени.
pub fn classify_interface(name: &str) -> String {
    if name == "lo" {
        "loopback"
    } else if name.starts_with("wg") || name.starts_with("starry") {
        "wireguard"
    } else if name.starts_with("veth") {
        "veth"
    } else if name.starts_with("br")
        || name.starts_with("docker")
        || name.starts_with("podman")
        || name.starts_with("virbr")
    {
        "bridge"
    } else if name.starts_with("wl") {
        "wifi"
    } else if name.starts_with("eth") || name.starts_with("en") {
        "ethernet"
    } else {
        "virtual"
    }
    .to_string()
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
            state: default_state(),
            is_up: false,
            kind: classify_interface(name),
            mac: None,
            mtu: None,
            rx_bytes,
            tx_bytes,
            addrs: Vec::new(),
        });
    }
    out
}

/// Парсит вывод `ip -brief addr` в отображение `имя интерфейса -> список адресов`.
pub fn parse_ip_brief_addr(output: &str) -> BTreeMap<String, Vec<String>> {
    parse_ip_brief_addr_full(output)
        .into_iter()
        .map(|(name, (_state, addrs))| (name, addrs))
        .collect()
}

/// Парсит вывод `ip -brief addr` в отображение `имя -> (state, addrs)`.
pub fn parse_ip_brief_addr_full(output: &str) -> BTreeMap<String, (String, Vec<String>)> {
    let mut map = BTreeMap::new();
    for line in output.lines() {
        let mut parts = line.split_whitespace();
        let Some(raw_name) = parts.next() else {
            continue;
        };
        let name = raw_name.split('@').next().unwrap_or(raw_name);
        let state = parts.next().unwrap_or("UNKNOWN").to_ascii_uppercase();
        let addrs: Vec<String> = parts.map(ToString::to_string).collect();
        map.insert(name.to_string(), (state, addrs));
    }
    map
}
