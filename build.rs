include!("src/icon_art.rs");

fn main() {
    println!("cargo:rerun-if-changed=src/icon_art.rs");
    println!("cargo:rerun-if-changed=build.rs");
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let sizes = [16u32, 20, 24, 32, 40, 48, 64, 256];
    let mut imgs = Vec::new();
    for &sz in &sizes {
        let rgba = icon_rgba(sz);
        let mut b = Vec::new();
        let mask_row = sz.div_ceil(32) * 4;
        for v in [40u32, sz, sz * 2] { b.extend_from_slice(&v.to_le_bytes()); }
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&32u16.to_le_bytes());
        for v in [0u32, sz * sz * 4 + mask_row * sz, 0, 0, 0, 0] { b.extend_from_slice(&v.to_le_bytes()); }
        for y in (0..sz).rev() {
            for x in 0..sz {
                let i = ((y * sz + x) * 4) as usize;
                b.extend_from_slice(&[rgba[i + 2], rgba[i + 1], rgba[i], rgba[i + 3]]);
            }
        }
        b.extend(std::iter::repeat_n(0u8, (mask_row * sz) as usize));
        imgs.push((sz, b));
    }
    let mut ico = Vec::new();
    ico.extend_from_slice(&[0, 0, 1, 0]);
    ico.extend_from_slice(&(imgs.len() as u16).to_le_bytes());
    let mut off = 6 + 16 * imgs.len() as u32;
    for (sz, b) in &imgs {
        let d = if *sz >= 256 { 0 } else { *sz as u8 };
        ico.extend_from_slice(&[d, d, 0, 0]);
        ico.extend_from_slice(&1u16.to_le_bytes());
        ico.extend_from_slice(&32u16.to_le_bytes());
        ico.extend_from_slice(&(b.len() as u32).to_le_bytes());
        ico.extend_from_slice(&off.to_le_bytes());
        off += b.len() as u32;
    }
    for (_, b) in &imgs { ico.extend_from_slice(b); }
    let ico_path = out.join("app.ico");
    std::fs::write(&ico_path, ico).unwrap();
    let rc = out.join("app.rc");
    let ver = std::env::var("CARGO_PKG_VERSION").unwrap();
    let nums: Vec<&str> = ver.split('.').collect();
    let v4 = format!("{},{},{},0", nums[0], nums[1], nums[2]);
    let rc_text = format!(
        "1 ICON \"{ico}\"\n1 VERSIONINFO\nFILEVERSION {v4}\nPRODUCTVERSION {v4}\nBEGIN\n BLOCK \"StringFileInfo\"\n BEGIN\n  BLOCK \"040904b0\"\n  BEGIN\n   VALUE \"FileDescription\", \"Rusty Tasks\"\n   VALUE \"ProductName\", \"Rusty Tasks\"\n   VALUE \"CompanyName\", \"Rusty Tasks\"\n   VALUE \"FileVersion\", \"{ver}\"\n   VALUE \"ProductVersion\", \"{ver}\"\n   VALUE \"OriginalFilename\", \"rustytasks.exe\"\n  END\n END\n BLOCK \"VarFileInfo\"\n BEGIN\n  VALUE \"Translation\", 0x409, 1200\n END\nEND\n",
        ico = ico_path.display().to_string().replace('\\', "\\\\")
    );
    std::fs::write(&rc, rc_text).unwrap();
    embed_resource::compile(&rc, embed_resource::NONE).manifest_optional().unwrap();
}
