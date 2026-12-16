// Startup apps: the same Run keys and Startup folders Windows reads, switched on and off
// through StartupApproved exactly as Windows Task Manager does it.
use crate::win::{self, HKCU, HKLM};
use windows_sys::Win32::System::Registry::HKEY;

const RUN: &str = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN32: &str = "SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Run";
const APPROVED: &str = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\";

#[derive(Clone)]
pub struct Item {
    pub name: String,
    pub command: String,
    pub exe: String,
    pub enabled: bool,
    pub source: &'static str,
    root: usize,
    approved: &'static str,
}

impl Item {
    pub fn all_users(&self) -> bool {
        self.root == 1
    }
}

fn root(i: usize) -> HKEY {
    if i == 0 { HKCU } else { HKLM }
}

fn approved_enabled(r: usize, sub: &str, name: &str) -> bool {
    match win::reg_bytes(root(r), &format!("{APPROVED}{sub}"), name) {
        Some(b) if !b.is_empty() => b[0] & 1 == 0,
        _ => true,
    }
}

pub fn exe_of(cmd: &str) -> String {
    let c = win::expand_env(cmd.trim());
    if let Some(rest) = c.strip_prefix('"') {
        return rest.split('"').next().unwrap_or("").to_string();
    }
    let low = c.to_ascii_lowercase();
    if let Some(i) = low.find(".exe") {
        return c[..i + 4].to_string();
    }
    c.split_whitespace().next().unwrap_or("").to_string()
}

pub fn load() -> Vec<Item> {
    let mut out = Vec::new();
    for (r, path, approved, source) in [
        (0usize, RUN, "Run", "Registry (you)"),
        (1, RUN, "Run", "Registry (all users)"),
        (1, RUN32, "Run32", "Registry (all users)"),
    ] {
        let Some(k) = win::reg_open(root(r), path) else { continue };
        for (name, ty, data) in k.values() {
            if ty != 1 && ty != 2 {
                continue; // REG_SZ / REG_EXPAND_SZ only
            }
            let command = win::utf16_bytes(&data);
            if command.trim().is_empty() {
                continue;
            }
            out.push(Item {
                enabled: approved_enabled(r, approved, &name),
                exe: exe_of(&command),
                name,
                command,
                source,
                root: r,
                approved,
            });
        }
    }
    let appdata = std::env::var("APPDATA").unwrap_or_default();
    let progdata = std::env::var("ProgramData").unwrap_or_else(|_| "C:\\ProgramData".into());
    for (r, dir, source) in [
        (0usize, format!("{appdata}\\Microsoft\\Windows\\Start Menu\\Programs\\Startup"), "Startup folder (you)"),
        (1, format!("{progdata}\\Microsoft\\Windows\\Start Menu\\Programs\\StartUp"), "Startup folder (all users)"),
    ] {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let file = e.file_name().to_string_lossy().into_owned();
            if file.eq_ignore_ascii_case("desktop.ini") {
                continue;
            }
            let path = e.path().to_string_lossy().into_owned();
            let name = file.rsplit_once('.').map(|x| x.0.to_string()).unwrap_or(file.clone());
            out.push(Item {
                enabled: approved_enabled(r, "StartupFolder", &file),
                exe: path.clone(),
                command: path,
                name,
                source,
                root: r,
                approved: "StartupFolder",
            });
        }
    }
    out.sort_by_key(|i| i.name.to_lowercase());
    out
}

/// Value name under StartupApproved for this item.
fn approved_name(it: &Item) -> String {
    if it.approved == "StartupFolder" {
        std::path::Path::new(&it.command).file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default()
    } else {
        it.name.clone()
    }
}

pub fn set_enabled(it: &Item, on: bool) -> bool {
    let mut data = [0u8; 12];
    data[0] = if on { 2 } else { 3 };
    if !on {
        data[4..].copy_from_slice(&win::now_filetime().to_le_bytes());
    }
    win::reg_set_binary(root(it.root), &format!("{APPROVED}{}", it.approved), &approved_name(it), &data)
}
