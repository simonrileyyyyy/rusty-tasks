// Gathers a full snapshot on its own thread, so the window never waits on Windows.
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, RefreshKind, System, UpdateKind};

use crate::win;

#[derive(Clone, Default)]
pub struct Proc {
    pub pid: u32,
    pub name: String,
    pub exe: String,
    pub cpu: f32,
    pub mem: u64,
    pub disk: f64,
    pub gpu: f32,
    pub gpu_mem: u64,
    pub window: bool,
}

#[derive(Clone, Default)]
pub struct Disk {
    pub name: String,
    pub active: f32,
    pub read: f64,
    pub write: f64,
    pub resp_ms: f32,
}

#[derive(Clone, Default)]
pub struct Net {
    pub name: String,
    pub desc: String,
    pub rx: f64,
    pub tx: f64,
    pub bw: f64,
}

#[derive(Clone, Default)]
pub struct Snapshot {
    pub procs: Vec<Proc>,
    pub cpu: f32,
    pub cores: Vec<f32>,
    pub mhz: f32,
    pub mem: win::MemInfo,
    pub uptime: u64,
    pub disks: Vec<Disk>,
    pub nets: Vec<Net>,
    pub gpu: f32,
    pub engines: Vec<(String, f32)>,
    pub gpu_ded: u64,
    pub gpu_shared: u64,
}

pub struct Static {
    pub cpu_name: String,
    pub cores: usize,
    pub logical: usize,
    pub base_mhz: f64,
    pub gpu_name: String,
    pub gpu_total: u64,
}

pub struct Shared {
    pub snap: Mutex<Option<Arc<Snapshot>>>,
    /// Milliseconds between updates; 0 = paused.
    pub interval: AtomicU64,
    pub now: AtomicBool,
}

pub fn static_info() -> Static {
    let (cores, logical) = win::core_counts();
    let (gpu_name, gpu_total) = win::gpu_info();
    Static { cpu_name: win::cpu_name(), cores, logical, base_mhz: win::cpu_base_mhz(), gpu_name, gpu_total }
}

pub fn spawn(shared: Arc<Shared>, ctx: eframe::egui::Context, logical: usize) {
    std::thread::Builder::new()
        .name("collector".into())
        .spawn(move || run(shared, ctx, logical))
        .ok();
}

struct Counters {
    pdh: win::Pdh,
    util: usize,
    perf: usize,
    disk_idle: usize,
    disk_read: usize,
    disk_write: usize,
    disk_resp: usize,
    net_rx: usize,
    net_tx: usize,
    net_bw: usize,
    gpu_eng: usize,
    gpu_proc_mem: usize,
    gpu_ded: usize,
    gpu_shared: usize,
}

fn counters() -> Option<Counters> {
    let mut p = win::Pdh::new()?;
    let mut util = p.add("\\Processor Information(*)\\% Processor Utility");
    if !p.ok(util) {
        util = p.add("\\Processor Information(*)\\% Processor Time");
    }
    Some(Counters {
        util,
        perf: p.add("\\Processor Information(_Total)\\% Processor Performance"),
        disk_idle: p.add("\\PhysicalDisk(*)\\% Idle Time"),
        disk_read: p.add("\\PhysicalDisk(*)\\Disk Read Bytes/sec"),
        disk_write: p.add("\\PhysicalDisk(*)\\Disk Write Bytes/sec"),
        disk_resp: p.add("\\PhysicalDisk(*)\\Avg. Disk sec/Transfer"),
        net_rx: p.add("\\Network Interface(*)\\Bytes Received/sec"),
        net_tx: p.add("\\Network Interface(*)\\Bytes Sent/sec"),
        net_bw: p.add("\\Network Interface(*)\\Current Bandwidth"),
        gpu_eng: p.add("\\GPU Engine(*)\\Utilization Percentage"),
        gpu_proc_mem: p.add("\\GPU Process Memory(*)\\Dedicated Usage"),
        gpu_ded: p.add("\\GPU Adapter Memory(*)\\Dedicated Usage"),
        gpu_shared: p.add("\\GPU Adapter Memory(*)\\Shared Usage"),
        pdh: p,
    })
}

// "pid_1234_luid_0x0_0xD1B0_phys_0_eng_0_engtype_3D" -> (1234, "0x0_0xD1B0", "3D")
fn parse_engine(s: &str) -> Option<(u32, &str, &str)> {
    let rest = s.strip_prefix("pid_")?;
    let (pid, rest) = rest.split_once("_luid_")?;
    let (luid, rest) = rest.split_once("_phys_")?;
    let et = rest.split_once("_engtype_")?.1;
    Some((pid.parse().ok()?, luid, et))
}

fn run(shared: Arc<Shared>, ctx: eframe::egui::Context, logical: usize) {
    let Ok(mut sys) = System::new_with_specifics(RefreshKind::nothing()) else { return };
    let mut c = counters();
    let mut names = win::adapter_names();
    let mut names_at = Instant::now();
    let kind = ProcessRefreshKind::nothing()
        .with_cpu()
        .with_memory()
        .with_disk_usage()
        .with_exe(UpdateKind::OnlyIfNotSet);
    let mut last = Instant::now();
    loop {
        let start = Instant::now();
        sys.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
        let dt = last.elapsed().as_secs_f64().max(0.05);
        last = Instant::now();
        let windows = win::window_pids();
        let mut snap = Snapshot { mem: win::mem_info(), uptime: win::uptime_secs(), ..Default::default() };

        let mut gpu_by_pid: HashMap<u32, f32> = HashMap::new();
        let mut gmem_by_pid: HashMap<u32, u64> = HashMap::new();
        if let Some(c) = c.as_mut() {
            c.pdh.collect();
            // CPU
            let mut cores: Vec<(u32, u32, f32)> = Vec::new();
            for (n, v) in c.pdh.array(c.util) {
                if n == "_Total" {
                    snap.cpu = v.clamp(0.0, 100.0) as f32;
                } else if let Some((a, b)) = n.split_once(',') {
                    if let (Ok(a), Ok(b)) = (a.parse(), b.parse()) {
                        cores.push((a, b, v.clamp(0.0, 100.0) as f32));
                    }
                }
            }
            cores.sort_by_key(|x| (x.0, x.1));
            snap.cores = cores.into_iter().map(|x| x.2).collect();
            snap.mhz = c.pdh.value(c.perf).unwrap_or(0.0) as f32;
            // Disks
            let idle = c.pdh.array(c.disk_idle);
            let rd: HashMap<_, _> = c.pdh.array(c.disk_read).into_iter().collect();
            let wr: HashMap<_, _> = c.pdh.array(c.disk_write).into_iter().collect();
            let rs: HashMap<_, _> = c.pdh.array(c.disk_resp).into_iter().collect();
            for (n, v) in idle {
                if n == "_Total" {
                    continue;
                }
                let name = match n.split_once(' ') {
                    Some((num, letters)) => format!("Disk {num} ({})", letters.trim()),
                    None => format!("Disk {n}"),
                };
                snap.disks.push(Disk {
                    active: (100.0 - v).clamp(0.0, 100.0) as f32,
                    read: *rd.get(&n).unwrap_or(&0.0),
                    write: *wr.get(&n).unwrap_or(&0.0),
                    resp_ms: (*rs.get(&n).unwrap_or(&0.0) * 1000.0) as f32,
                    name,
                });
            }
            snap.disks.sort_by(|a, b| a.name.cmp(&b.name));
            // Network
            let rx: HashMap<_, _> = c.pdh.array(c.net_rx).into_iter().collect();
            let tx: HashMap<_, _> = c.pdh.array(c.net_tx).into_iter().collect();
            for (n, bw) in c.pdh.array(c.net_bw) {
                if bw <= 0.0 {
                    continue;
                }
                if !names.contains_key(&n) && names_at.elapsed() > Duration::from_secs(10) {
                    names = win::adapter_names();
                    names_at = Instant::now();
                }
                snap.nets.push(Net {
                    name: names.get(&n).cloned().unwrap_or_else(|| n.clone()),
                    rx: *rx.get(&n).unwrap_or(&0.0),
                    tx: *tx.get(&n).unwrap_or(&0.0),
                    bw,
                    desc: n,
                });
            }
            snap.nets.sort_by(|a, b| a.name.cmp(&b.name));
            // GPU memory per adapter: the busiest adapter is "the" GPU.
            let ded = c.pdh.array(c.gpu_ded);
            let main = ded
                .iter()
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .and_then(|(n, v)| Some((n.strip_prefix("luid_")?.split_once("_phys_")?.0.to_string(), *v)));
            let main_luid = main.as_ref().map(|m| m.0.clone()).unwrap_or_default();
            snap.gpu_ded = main.map(|m| m.1 as u64).unwrap_or(0);
            snap.gpu_shared = c
                .pdh
                .array(c.gpu_shared)
                .iter()
                .find(|(n, _)| n.contains(&main_luid))
                .map(|x| x.1 as u64)
                .unwrap_or(0);
            // GPU engines: per process = busiest engine type; overall = busiest engine type sum.
            let mut per: HashMap<(u32, String), f64> = HashMap::new();
            let mut eng: HashMap<String, f64> = HashMap::new();
            for (n, v) in c.pdh.array(c.gpu_eng) {
                if let Some((pid, luid, et)) = parse_engine(&n) {
                    let et = if et.starts_with("Compute") { "Compute" } else { et };
                    *per.entry((pid, et.to_string())).or_default() += v;
                    if main_luid.is_empty() || luid == main_luid {
                        *eng.entry(et.to_string()).or_default() += v;
                    }
                }
            }
            for ((pid, _), v) in per {
                let e = gpu_by_pid.entry(pid).or_default();
                *e = e.max(v.min(100.0) as f32);
            }
            let mut engines: Vec<(String, f32)> = ["3D", "Copy", "VideoDecode", "VideoEncode", "Compute"]
                .iter()
                .map(|k| (k.to_string(), eng.get(*k).copied().unwrap_or(0.0).min(100.0) as f32))
                .collect();
            snap.gpu = eng.values().fold(0.0f64, |a, &b| a.max(b)).min(100.0) as f32;
            engines.retain(|e| e.0 != "Compute" || e.1 > 0.0);
            snap.engines = engines;
            for (n, v) in c.pdh.array(c.gpu_proc_mem) {
                if let Some(pid) = n.strip_prefix("pid_").and_then(|r| r.split('_').next()).and_then(|p| p.parse().ok()) {
                    *gmem_by_pid.entry(pid).or_default() += v as u64;
                }
            }
        }

        let n = logical.max(1) as f32;
        snap.procs = sys
            .processes()
            .values()
            .map(|p| {
                let pid = p.pid().as_u32();
                let d = p.disk_usage();
                Proc {
                    pid,
                    name: p.name().to_string_lossy().into_owned(),
                    exe: p.exe().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default(),
                    cpu: (p.cpu_usage() / n).clamp(0.0, 100.0),
                    mem: p.memory(),
                    disk: (d.read_bytes + d.written_bytes) as f64 / dt,
                    gpu: gpu_by_pid.get(&pid).copied().unwrap_or(0.0),
                    gpu_mem: gmem_by_pid.get(&pid).copied().unwrap_or(0),
                    window: windows.contains(&pid),
                }
            })
            .collect();

        *shared.snap.lock().unwrap() = Some(Arc::new(snap));
        ctx.request_repaint();

        // Wait for the next tick, waking early for "refresh now".
        loop {
            let iv = shared.interval.load(Ordering::Relaxed);
            if shared.now.swap(false, Ordering::Relaxed) {
                break;
            }
            if iv != 0 && start.elapsed() >= Duration::from_millis(iv) {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }
}
