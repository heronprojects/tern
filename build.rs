//! Puts the icon from `src/icon.rs` into the exe. A .res file is simple enough to write by hand,
//! so this needs no resource compiler and no extra crate.

#[path = "src/icon.rs"]
mod icon;

fn entry(out: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&32u32.to_le_bytes()); // header size
    for value in [0xffff, kind, 0xffff, id, 0, 0, 0x1010, 0x0409] {
        out.extend_from_slice(&value.to_le_bytes());
    }
    out.extend_from_slice(&[0; 8]);
    out.extend_from_slice(data);
    out.resize(out.len().next_multiple_of(4), 0);
}

fn main() {
    println!("cargo:rerun-if-changed=src/icon.rs");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }

    const RT_ICON: u16 = 3;
    const RT_GROUP_ICON: u16 = 14;

    let images = icon::ico_images();
    let mut res = Vec::new();
    // Every .res file starts with an empty entry.
    for value in [0u32, 32, 0x0000_ffff, 0x0000_ffff, 0, 0, 0, 0] {
        res.extend_from_slice(&value.to_le_bytes());
    }
    let mut group = Vec::new();
    for value in [0u16, 1, images.len() as u16] {
        group.extend_from_slice(&value.to_le_bytes());
    }
    for (index, (size, data)) in images.iter().enumerate() {
        let id = index as u16 + 1;
        entry(&mut res, RT_ICON, id, data);
        // 256 is written as 0
        group.extend_from_slice(&[*size as u8, *size as u8, 0, 0, 1, 0, 32, 0]);
        group.extend_from_slice(&(data.len() as u32).to_le_bytes());
        group.extend_from_slice(&id.to_le_bytes());
    }
    entry(&mut res, RT_GROUP_ICON, 1, &group);

    let path = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("tern.res");
    std::fs::write(&path, res).unwrap();
    println!("cargo:rustc-link-arg-bins={}", path.display());
}
