// Thin, safe wrappers over the Win32 calls the app needs.
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmExtendFrameIntoClientArea, DwmGetWindowAttribute, DwmSetWindowAttribute};
use windows_sys::Win32::UI::Controls::MARGINS;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::NetworkManagement::IpHelper::{GetAdaptersAddresses, IP_ADAPTER_ADDRESSES_LH};
use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows_sys::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows_sys::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows_sys::Win32::System::Performance::*;
use windows_sys::Win32::System::ProcessStatus::{K32GetPerformanceInfo, PERFORMANCE_INFORMATION};
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::SystemInformation::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Shell::{SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGetFileInfoW, ShellExecuteW};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe fn from_w(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    unsafe {
        let mut n = 0;
        while *p.add(n) != 0 {
            n += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(p, n))
    }
}

// ---------- performance counters (PDH) ----------

pub struct Pdh {
    q: PDH_HQUERY,
    counters: Vec<PDH_HCOUNTER>,
    buf: Vec<u64>,
}

impl Pdh {
    pub fn new() -> Option<Self> {
        let mut q = null_mut();
        if unsafe { PdhOpenQueryW(null(), 0, &mut q) } != 0 {
            return None;
        }
        Some(Self { q, counters: Vec::new(), buf: Vec::new() })
    }
    pub fn add(&mut self, path: &str) -> usize {
        let mut c = null_mut();
        let ok = unsafe { PdhAddEnglishCounterW(self.q, w(path).as_ptr(), 0, &mut c) } == 0;
        self.counters.push(if ok { c } else { null_mut() });
        self.counters.len() - 1
    }
    pub fn ok(&self, i: usize) -> bool {
        !self.counters[i].is_null()
    }
    pub fn collect(&self) {
        unsafe { PdhCollectQueryData(self.q) };
    }
    pub fn value(&self, i: usize) -> Option<f64> {
        let c = self.counters[i];
        if c.is_null() {
            return None;
        }
        unsafe {
            let mut v: PDH_FMT_COUNTERVALUE = zeroed();
            let r = PdhGetFormattedCounterValue(c, PDH_FMT_DOUBLE | 0x8000, null_mut(), &mut v);
            if r != 0 || v.CStatus > 1 {
                return None;
            }
            Some(v.Anonymous.doubleValue)
        }
    }
    pub fn array(&mut self, i: usize) -> Vec<(String, f64)> {
        let c = self.counters[i];
        if c.is_null() {
            return Vec::new();
        }
        unsafe {
            let (mut size, mut count) = (0u32, 0u32);
            let r = PdhGetFormattedCounterArrayW(c, PDH_FMT_DOUBLE | 0x8000, &mut size, &mut count, null_mut());
            if r != PDH_MORE_DATA {
                return Vec::new();
            }
            self.buf.resize((size as usize).div_ceil(8) + 1, 0);
            let items = self.buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
            if PdhGetFormattedCounterArrayW(c, PDH_FMT_DOUBLE | 0x8000, &mut size, &mut count, items) != 0 {
                return Vec::new();
            }
            let items = std::slice::from_raw_parts(items, count as usize);
            items
                .iter()
                .filter(|it| it.FmtValue.CStatus <= 1)
                .map(|it| (from_w(it.szName), it.FmtValue.Anonymous.doubleValue))
                .collect()
        }
    }
}

impl Drop for Pdh {
    fn drop(&mut self) {
        unsafe { PdhCloseQuery(self.q) };
    }
}

// ---------- memory & system ----------

#[derive(Default, Clone)]
pub struct MemInfo {
    pub total: u64,
    pub avail: u64,
    pub commit: u64,
    pub commit_limit: u64,
    pub cached: u64,
    pub paged: u64,
    pub nonpaged: u64,
    pub handles: u32,
    pub procs: u32,
    pub threads: u32,
}

pub fn mem_info() -> MemInfo {
    unsafe {
        let mut m: MEMORYSTATUSEX = zeroed();
        m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        GlobalMemoryStatusEx(&mut m);
        let mut p: PERFORMANCE_INFORMATION = zeroed();
        p.cb = size_of::<PERFORMANCE_INFORMATION>() as u32;
        K32GetPerformanceInfo(&mut p, p.cb);
        let pg = p.PageSize as u64;
        MemInfo {
            total: m.ullTotalPhys,
            avail: m.ullAvailPhys,
            commit: p.CommitTotal as u64 * pg,
            commit_limit: p.CommitLimit as u64 * pg,
            cached: p.SystemCache as u64 * pg,
            paged: p.KernelPaged as u64 * pg,
            nonpaged: p.KernelNonpaged as u64 * pg,
            handles: p.HandleCount,
            procs: p.ProcessCount,
            threads: p.ThreadCount,
        }
    }
}

pub fn uptime_secs() -> u64 {
    unsafe { GetTickCount64() / 1000 }
}

/// (physical cores, logical processors)
pub fn core_counts() -> (usize, usize) {
    unsafe {
        let mut len = 0u32;
        GetLogicalProcessorInformationEx(RelationProcessorCore, null_mut(), &mut len);
        let mut buf = vec![0u8; len as usize];
        let mut cores = 0;
        let mut logical = 0;
        if GetLogicalProcessorInformationEx(RelationProcessorCore, buf.as_mut_ptr() as _, &mut len) != 0 {
            let mut off = 0usize;
            while off < len as usize {
                let rec = &*(buf.as_ptr().add(off) as *const SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX);
                cores += 1;
                let g = &rec.Anonymous.Processor.GroupMask[0];
                logical += g.Mask.count_ones() as usize;
                off += rec.Size as usize;
            }
        }
        (cores.max(1), logical.max(1))
    }
}

pub fn is_elevated() -> bool {
    unsafe {
        let mut tok: HANDLE = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut tok) == 0 {
            return false;
        }
        let mut e: TOKEN_ELEVATION = zeroed();
        let mut len = 0u32;
        let ok = GetTokenInformation(tok, TokenElevation, &mut e as *mut _ as *mut c_void, size_of::<TOKEN_ELEVATION>() as u32, &mut len);
        CloseHandle(tok);
        ok != 0 && e.TokenIsElevated != 0
    }
}

// ---------- processes ----------

pub fn kill(pid: u32) -> bool {
    unsafe {
        let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
        if h.is_null() {
            return false;
        }
        let ok = TerminateProcess(h, 1) != 0;
        CloseHandle(h);
        ok
    }
}

pub const PRIORITIES: [(&str, u32); 5] = [
    ("High", HIGH_PRIORITY_CLASS),
    ("Above normal", ABOVE_NORMAL_PRIORITY_CLASS),
    ("Normal", NORMAL_PRIORITY_CLASS),
    ("Below normal", BELOW_NORMAL_PRIORITY_CLASS),
    ("Low", IDLE_PRIORITY_CLASS),
];

pub fn get_priority(pid: u32) -> Option<u32> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let p = GetPriorityClass(h);
        CloseHandle(h);
        (p != 0).then_some(p)
    }
}

pub fn set_priority(pid: u32, class: u32) -> bool {
    unsafe {
        let h = OpenProcess(PROCESS_SET_INFORMATION, 0, pid);
        if h.is_null() {
            return false;
        }
        let ok = SetPriorityClass(h, class) != 0;
        CloseHandle(h);
        ok
    }
}

/// PIDs that own a real, visible top-level window (what Task Manager calls "Apps").
pub fn window_pids() -> HashSet<u32> {
    unsafe extern "system" fn cb(h: HWND, l: LPARAM) -> windows_sys::core::BOOL {
        unsafe {
            let set = &mut *(l as *mut HashSet<u32>);
            if IsWindowVisible(h) != 0 && GetWindow(h, GW_OWNER).is_null() && GetWindowTextLengthW(h) > 0 {
                let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
                if ex & WS_EX_TOOLWINDOW == 0 {
                    let mut cloaked = 0u32;
                    DwmGetWindowAttribute(h, DWMWA_CLOAKED as _, &mut cloaked as *mut _ as *mut c_void, 4);
                    if cloaked == 0 {
                        let mut pid = 0u32;
                        GetWindowThreadProcessId(h, &mut pid);
                        set.insert(pid);
                    }
                }
            }
            1
        }
    }
    let mut set = HashSet::new();
    unsafe { EnumWindows(Some(cb), &mut set as *mut _ as LPARAM) };
    set
}

pub fn focus_window(title: &str) -> bool {
    unsafe {
        let h = FindWindowW(null(), w(title).as_ptr());
        if h.is_null() {
            return false;
        }
        if IsIconic(h) != 0 {
            ShowWindow(h, SW_RESTORE);
        } else {
            ShowWindow(h, SW_SHOW);
        }
        SetForegroundWindow(h);
        true
    }
}

/// Returns false if another instance already holds the mutex.
pub fn single_instance(name: &str) -> bool {
    unsafe {
        let h = CreateMutexW(null(), 0, w(name).as_ptr());
        !h.is_null() && GetLastError() != ERROR_ALREADY_EXISTS
    }
}

pub fn shell(verb: &str, file: &str, params: &str, dir: &str) -> bool {
    let (v, f, p, d) = (w(verb), w(file), w(params), w(dir));
    let r = unsafe {
        ShellExecuteW(
            null_mut(),
            v.as_ptr(),
            f.as_ptr(),
            if params.is_empty() { null() } else { p.as_ptr() },
            if dir.is_empty() { null() } else { d.as_ptr() },
            SW_SHOWNORMAL,
        )
    };
    r as usize > 32
}

pub fn expand_env(s: &str) -> String {
    if !s.contains('%') {
        return s.to_string();
    }
    unsafe {
        let src = w(s);
        let n = ExpandEnvironmentStringsW(src.as_ptr(), null_mut(), 0);
        let mut buf = vec![0u16; n as usize + 1];
        ExpandEnvironmentStringsW(src.as_ptr(), buf.as_mut_ptr(), buf.len() as u32);
        from_w(buf.as_ptr())
    }
}

// ---------- icons and version info ----------

pub fn com_init() {
    unsafe { CoInitializeEx(null(), COINIT_APARTMENTTHREADED as _) };
}

/// The file's icon as straight RGBA. Executables are read directly (no Explorer add-ons are
/// loaded, which keeps memory low and can't stall on a slow shell extension); other files
/// such as shortcuts go through the shell.
pub fn file_icon(path: &str) -> Option<(usize, Vec<u8>)> {
    unsafe {
        let low = path.to_ascii_lowercase();
        let mut h: HICON = null_mut();
        if low.ends_with(".exe") || low.ends_with(".dll") {
            let mut id = 0u32;
            let n = PrivateExtractIconsW(w(path).as_ptr(), 0, 32, 32, &mut h, &mut id, 1, 0);
            if n == 0 || n == u32::MAX || h.is_null() {
                return None;
            }
        } else {
            let mut sfi: SHFILEINFOW = zeroed();
            let r = SHGetFileInfoW(w(path).as_ptr(), 0, &mut sfi, size_of::<SHFILEINFOW>() as u32, SHGFI_ICON | SHGFI_LARGEICON);
            if r == 0 || sfi.hIcon.is_null() {
                return None;
            }
            h = sfi.hIcon;
        }
        let out = hicon_rgba(h);
        DestroyIcon(h);
        out
    }
}

unsafe fn hicon_rgba(h: HICON) -> Option<(usize, Vec<u8>)> {
    unsafe {
        let mut ii: ICONINFO = zeroed();
        let mut out = None;
        if GetIconInfo(h, &mut ii) != 0 && !ii.hbmColor.is_null() {
            let mut bm: BITMAP = zeroed();
            GetObjectW(ii.hbmColor, size_of::<BITMAP>() as i32, &mut bm as *mut _ as *mut c_void);
            let (wd, ht) = (bm.bmWidth, bm.bmHeight);
            if wd > 0 && wd == ht && wd <= 256 {
                let mut bi: BITMAPINFO = zeroed();
                bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
                bi.bmiHeader.biWidth = wd;
                bi.bmiHeader.biHeight = -ht;
                bi.bmiHeader.biPlanes = 1;
                bi.bmiHeader.biBitCount = 32;
                bi.bmiHeader.biCompression = BI_RGB;
                let mut px = vec![0u8; (wd * ht * 4) as usize];
                let dc = CreateCompatibleDC(null_mut());
                let lines = GetDIBits(dc, ii.hbmColor, 0, ht as u32, px.as_mut_ptr() as *mut c_void, &mut bi, DIB_RGB_COLORS);
                DeleteDC(dc);
                if lines > 0 {
                    let no_alpha = px.chunks(4).all(|c| c[3] == 0);
                    for c in px.chunks_mut(4) {
                        c.swap(0, 2);
                        if no_alpha {
                            c[3] = 255;
                        }
                    }
                    out = Some((wd as usize, px));
                }
            }
        }
        if !ii.hbmColor.is_null() {
            DeleteObject(ii.hbmColor);
        }
        if !ii.hbmMask.is_null() {
            DeleteObject(ii.hbmMask);
        }
        out
    }
}

/// (FileDescription, CompanyName) from the file's version resource.
pub fn version_strings(path: &str) -> (Option<String>, Option<String>) {
    unsafe {
        let wp = w(path);
        let mut h = 0u32;
        let size = GetFileVersionInfoSizeW(wp.as_ptr(), &mut h);
        if size == 0 {
            return (None, None);
        }
        let mut buf = vec![0u8; size as usize];
        if GetFileVersionInfoW(wp.as_ptr(), 0, size, buf.as_mut_ptr() as *mut c_void) == 0 {
            return (None, None);
        }
        let mut langs: Vec<(u16, u16)> = Vec::new();
        let mut p: *mut c_void = null_mut();
        let mut len = 0u32;
        if VerQueryValueW(buf.as_ptr() as *const c_void, w("\\VarFileInfo\\Translation").as_ptr(), &mut p, &mut len) != 0 && len >= 4 {
            let s = std::slice::from_raw_parts(p as *const u16, (len / 2) as usize);
            for c in s.chunks(2) {
                if c.len() == 2 {
                    langs.push((c[0], c[1]));
                }
            }
        }
        langs.extend([(0x0409, 0x04b0), (0x0409, 0x04e4), (0x0000, 0x04b0)]);
        let q = |key: &str| -> Option<String> {
            for (l, cp) in &langs {
                let mut p: *mut c_void = null_mut();
                let mut len = 0u32;
                let sub = format!("\\StringFileInfo\\{l:04x}{cp:04x}\\{key}");
                if VerQueryValueW(buf.as_ptr() as *const c_void, w(&sub).as_ptr(), &mut p, &mut len) != 0 && len > 1 {
                    let s = from_w(p as *const u16).trim().to_string();
                    if !s.is_empty() {
                        return Some(s);
                    }
                }
            }
            None
        };
        (q("FileDescription"), q("CompanyName"))
    }
}

// ---------- registry ----------

pub const HKCU: HKEY = HKEY_CURRENT_USER;
pub const HKLM: HKEY = HKEY_LOCAL_MACHINE;

pub struct Key(HKEY);
impl Drop for Key {
    fn drop(&mut self) {
        unsafe { RegCloseKey(self.0) };
    }
}

pub fn reg_open(root: HKEY, path: &str) -> Option<Key> {
    let mut h = null_mut();
    let r = unsafe { RegOpenKeyExW(root, w(path).as_ptr(), 0, KEY_READ | KEY_WOW64_64KEY, &mut h) };
    (r == 0).then_some(Key(h))
}

impl Key {
    /// (name, type, data) for every value in the key.
    pub fn values(&self) -> Vec<(String, u32, Vec<u8>)> {
        let mut out = Vec::new();
        let mut i = 0;
        loop {
            let mut name = vec![0u16; 16384];
            let mut nlen = name.len() as u32;
            let mut ty = 0u32;
            let mut data = vec![0u8; 65536];
            let mut dlen = data.len() as u32;
            let r = unsafe { RegEnumValueW(self.0, i, name.as_mut_ptr(), &mut nlen, null(), &mut ty, data.as_mut_ptr(), &mut dlen) };
            if r != 0 {
                break;
            }
            data.truncate(dlen as usize);
            out.push((String::from_utf16_lossy(&name[..nlen as usize]), ty, data));
            i += 1;
        }
        out
    }
}

pub fn reg_bytes(root: HKEY, path: &str, name: &str) -> Option<Vec<u8>> {
    unsafe {
        let (p, n) = (w(path), w(name));
        let mut len = 0u32;
        let flags = RRF_RT_ANY | RRF_SUBKEY_WOW6464KEY;
        if RegGetValueW(root, p.as_ptr(), n.as_ptr(), flags, null_mut(), null_mut(), &mut len) != 0 {
            return None;
        }
        let mut buf = vec![0u8; len as usize];
        if RegGetValueW(root, p.as_ptr(), n.as_ptr(), flags, null_mut(), buf.as_mut_ptr() as *mut c_void, &mut len) != 0 {
            return None;
        }
        buf.truncate(len as usize);
        Some(buf)
    }
}

pub fn reg_string(root: HKEY, path: &str, name: &str) -> Option<String> {
    reg_bytes(root, path, name).map(|b| utf16_bytes(&b))
}

pub fn reg_u64(root: HKEY, path: &str, name: &str) -> Option<u64> {
    let b = reg_bytes(root, path, name)?;
    match b.len() {
        8.. => Some(u64::from_le_bytes(b[..8].try_into().ok()?)),
        4..8 => Some(u32::from_le_bytes(b[..4].try_into().ok()?) as u64),
        _ => None,
    }
}

pub fn reg_set_binary(root: HKEY, path: &str, name: &str, data: &[u8]) -> bool {
    unsafe {
        let mut h = null_mut();
        let r = RegCreateKeyExW(root, w(path).as_ptr(), 0, null(), REG_OPTION_NON_VOLATILE, KEY_WRITE | KEY_WOW64_64KEY, null(), &mut h, null_mut());
        if r != 0 {
            return false;
        }
        let ok = RegSetValueExW(h, w(name).as_ptr(), 0, REG_BINARY, data.as_ptr(), data.len() as u32) == 0;
        RegCloseKey(h);
        ok
    }
}

pub fn utf16_bytes(b: &[u8]) -> String {
    let v: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let end = v.iter().position(|&c| c == 0).unwrap_or(v.len());
    String::from_utf16_lossy(&v[..end])
}

pub fn now_filetime() -> u64 {
    let d = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    (d.as_nanos() / 100) as u64 + 116_444_736_000_000_000
}

// ---------- hardware names ----------

pub fn cpu_name() -> String {
    reg_string(HKLM, "HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0", "ProcessorNameString")
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| "CPU".into())
}

pub fn cpu_base_mhz() -> f64 {
    reg_u64(HKLM, "HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0", "~MHz").unwrap_or(0) as f64
}

/// The display adapter with the most dedicated memory: (name, bytes).
pub fn gpu_info() -> (String, u64) {
    let mut best = (String::from("GPU"), 0u64);
    for i in 0..16 {
        let path = format!("SYSTEM\\CurrentControlSet\\Control\\Class\\{{4d36e968-e325-11ce-bfc1-08002be10318}}\\{i:04}");
        let Some(name) = reg_string(HKLM, &path, "DriverDesc") else { continue };
        let mem = reg_u64(HKLM, &path, "HardwareInformation.qwMemorySize")
            .or_else(|| reg_u64(HKLM, &path, "HardwareInformation.MemorySize"))
            .unwrap_or(0);
        if mem >= best.1 {
            best = (name, mem);
        }
    }
    best
}

/// PDH network instance name -> the connection's friendly name ("Ethernet", "Wi-Fi").
pub fn adapter_names() -> HashMap<String, String> {
    let mut map = HashMap::new();
    unsafe {
        let mut len = 32 * 1024u32;
        let mut buf: Vec<u64> = vec![0; len as usize / 8];
        let mut r = GetAdaptersAddresses(0, 0, null(), buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH, &mut len);
        if r == ERROR_BUFFER_OVERFLOW {
            buf = vec![0; len as usize / 8 + 1];
            r = GetAdaptersAddresses(0, 0, null(), buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH, &mut len);
        }
        if r != 0 {
            return map;
        }
        let mut p = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        while !p.is_null() {
            let a = &*p;
            let desc = from_w(a.Description);
            let friendly = from_w(a.FriendlyName);
            let key: String = desc.chars().map(|c| match c { '(' => '[', ')' => ']', '#' | '/' | '\\' => '_', c => c }).collect();
            map.insert(key, friendly);
            p = a.Next;
        }
    }
    map
}

// ---------- look ----------

/// A system backdrop behind the whole window, as Rusty Files and File Explorer use:
/// 1 none (solid), 2 Mica, 3 Acrylic, 4 Mica Alt. The title bar follows dark or light.
pub fn apply_backdrop(hwnd: isize, dark: bool, kind: i32) {
    unsafe {
        let h = hwnd as HWND;
        let d: i32 = dark as i32;
        DwmSetWindowAttribute(h, 20, &d as *const i32 as *const c_void, 4);
        let m = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
        DwmExtendFrameIntoClientArea(h, &m);
        DwmSetWindowAttribute(h, 38, &kind as *const i32 as *const c_void, 4);
    }
}


/// Windows' accent palette: seven shades, lightest first (0xRRGGBB).
pub fn accent_palette() -> Option<[u32; 7]> {
    let b = reg_bytes(HKCU, "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Accent", "AccentPalette")?;
    if b.len() < 28 {
        return None;
    }
    let mut s = [0u32; 7];
    for (i, v) in s.iter_mut().enumerate() {
        *v = (b[i * 4] as u32) << 16 | (b[i * 4 + 1] as u32) << 8 | b[i * 4 + 2] as u32;
    }
    Some(s)
}

