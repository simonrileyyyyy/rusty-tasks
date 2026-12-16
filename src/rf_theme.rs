// Follows Rusty Files' appearance: its theme (System / Light / Dark / Black), its theme folder
// (Charcoal, Deep Tide, ... from Settings > Add-ons > Themes), its custom accent colour and its
// background material. Read from %APPDATA%\rustyfiles, the same files Rusty Files reads, and
// read again whenever settings.toml changes, so a change in Rusty Files shows here at once.
use std::path::PathBuf;
use std::time::SystemTime;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pref {
    System,
    Light,
    Dark,
    Black,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Look {
    pub pref: Pref,
    /// DWM system backdrop: 1 none (solid), 2 Mica, 3 Acrylic, 4 Mica Alt.
    pub backdrop: i32,
    pub accent: Option<u32>,
    /// key -> RGBA from the theme folder's theme.toml
    pub dark: Vec<(String, [u8; 4])>,
    pub light: Vec<(String, [u8; 4])>,
    pub theme_name: String,
}

impl Default for Look {
    fn default() -> Self {
        Look { pref: Pref::System, backdrop: 2, accent: None, dark: vec![], light: vec![], theme_name: String::new() }
    }
}

fn dir() -> PathBuf {
    PathBuf::from(std::env::var("APPDATA").unwrap_or_default()).join("rustyfiles")
}

pub fn settings_file() -> PathBuf {
    dir().join("settings.toml")
}

pub fn installed() -> bool {
    settings_file().is_file()
}

pub fn stamp() -> Option<SystemTime> {
    std::fs::metadata(settings_file()).and_then(|m| m.modified()).ok()
}

/// The text of a TOML file: UTF-8, or UTF-16 with a byte order mark (as Rusty Files accepts).
fn text(bytes: &[u8]) -> Option<String> {
    let units = |be: bool| -> Vec<u16> {
        bytes[2..].chunks_exact(2).map(|c| if be { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) }).collect()
    };
    match bytes {
        [0xFF, 0xFE, ..] => String::from_utf16(&units(false)).ok(),
        [0xFE, 0xFF, ..] => String::from_utf16(&units(true)).ok(),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8(rest.to_vec()).ok(),
        _ => String::from_utf8(bytes.to_vec()).ok(),
    }
}

fn unquote(v: &str) -> String {
    let v = v.split(" #").next().unwrap_or(v).trim();
    v.trim_matches(|c| c == '"' || c == '\'').to_string()
}

/// `#RRGGBB` or `#RRGGBBAA` as RGBA.
pub fn parse_hex(s: &str) -> Option<[u8; 4]> {
    let h = s.trim().strip_prefix('#')?;
    let v = u32::from_str_radix(h, 16).ok()?;
    match h.len() {
        6 => Some([(v >> 16) as u8, (v >> 8) as u8, v as u8, 255]),
        8 => Some([(v >> 24) as u8, (v >> 16) as u8, (v >> 8) as u8, v as u8]),
        _ => None,
    }
}

/// Top-level `key = value` pairs of a TOML file (enough for Rusty Files' flat settings).
fn top_level(t: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in t.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            break;
        }
        if let Some((k, v)) = l.split_once('=') {
            out.push((k.trim().to_string(), unquote(v)));
        }
    }
    out
}

/// `[dark]` and `[light]` of a theme.toml.
pub fn parse_colors(t: &str) -> (Vec<(String, [u8; 4])>, Vec<(String, [u8; 4])>) {
    let (mut dark, mut light) = (Vec::new(), Vec::new());
    let mut cur: Option<bool> = None;
    for line in t.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            cur = match l.trim_matches(|c| c == '[' || c == ']').trim() {
                "dark" => Some(true),
                "light" => Some(false),
                _ => None,
            };
            continue;
        }
        let (Some(d), Some((k, v))) = (cur, l.split_once('=')) else { continue };
        if let Some(c) = parse_hex(&unquote(v)) {
            if d { &mut dark } else { &mut light }.push((k.trim().to_string(), c));
        }
    }
    (dark, light)
}

pub fn read() -> Look {
    let mut look = Look::default();
    let Some(t) = std::fs::read(settings_file()).ok().and_then(|b| text(&b)) else { return look };
    for (k, v) in top_level(&t) {
        match k.as_str() {
            "theme" => {
                look.pref = match v.as_str() {
                    "light" => Pref::Light,
                    "dark" => Pref::Dark,
                    "black" => Pref::Black,
                    _ => Pref::System,
                }
            }
            "backdrop" => {
                look.backdrop = match v.as_str() {
                    "solid" => 1,
                    "acrylic" | "glass" => 3,
                    "micaalt" => 4,
                    _ => 2,
                }
            }
            "accent_color" => look.accent = parse_hex(&v).map(|c| (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32),
            "theme_folder" => look.theme_name = v,
            _ => {}
        }
    }
    let n = &look.theme_name;
    let one_name = !n.is_empty() && !n.contains(['/', '\\', ':']) && n != "." && n != "..";
    if one_name {
        if let Some(t) = std::fs::read(dir().join("themes").join(n).join("theme.toml")).ok().and_then(|b| text(&b)) {
            (look.dark, look.light) = parse_colors(&t);
        }
    }
    look
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_and_alpha() {
        assert_eq!(parse_hex("#F0A64A"), Some([0xF0, 0xA6, 0x4A, 255]));
        assert_eq!(parse_hex("#FFFFFF26"), Some([255, 255, 255, 0x26]));
        assert_eq!(parse_hex("blue"), None);
    }

    #[test]
    fn theme_sections() {
        let (d, l) = parse_colors("# c\n[dark]\naccent = \"#F0A64A\"\nborder = \"#FFFFFF26\"\nbad = \"x\"\n[light]\naccent = '#A55A00'\n");
        assert_eq!(d.len(), 2);
        assert_eq!(l, vec![("accent".to_string(), [0xA5, 0x5A, 0x00, 255])]);
    }

    #[test]
    fn settings_top_level_stops_at_tables() {
        let kv = top_level("theme = \"black\"\nbackdrop = 'solid'\n[dock]\ntheme = \"light\"\n");
        assert_eq!(kv, vec![("theme".into(), "black".into()), ("backdrop".into(), "solid".into())]);
    }
}
