//! Embeds `res/ptg.ico` as the Windows icon of the game and the launcher.
//!
//! The `.res` file is written here directly from the `.ico`, so no resource compiler (rc.exe) is
//! needed; both MSVC `link.exe` and `rust-lld` accept `.res` inputs.

use std::path::PathBuf;

fn push_res(out: &mut Vec<u8>, kind: u16, id: u16, flags: u16, data: &[u8]) {
    let mut hdr = Vec::with_capacity(32);
    hdr.extend_from_slice(&(data.len() as u32).to_le_bytes()); // DataSize
    hdr.extend_from_slice(&32u32.to_le_bytes()); // HeaderSize
    hdr.extend_from_slice(&[0xff, 0xff]);
    hdr.extend_from_slice(&kind.to_le_bytes()); // TYPE (ordinal)
    hdr.extend_from_slice(&[0xff, 0xff]);
    hdr.extend_from_slice(&id.to_le_bytes()); // NAME (ordinal)
    hdr.extend_from_slice(&0u32.to_le_bytes()); // DataVersion
    hdr.extend_from_slice(&flags.to_le_bytes()); // MemoryFlags
    hdr.extend_from_slice(&0x0409u16.to_le_bytes()); // LanguageId
    hdr.extend_from_slice(&0u32.to_le_bytes()); // Version
    hdr.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
    out.extend_from_slice(&hdr);
    out.extend_from_slice(data);
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
}

fn ico_to_res(ico: &[u8]) -> Option<Vec<u8>> {
    let u16_at = |o: usize| ico.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let u32_at = |o: usize| ico.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    if u16_at(2)? != 1 {
        return None;
    }
    let count = u16_at(4)? as usize;
    let mut res = Vec::new();
    push_res(&mut res, 0, 0, 0, &[]); // empty leading entry that marks a 32-bit .res file
    let mut group = Vec::new();
    group.extend_from_slice(&[0, 0, 1, 0]);
    group.extend_from_slice(&(count as u16).to_le_bytes());
    for i in 0..count {
        let e = 6 + i * 16;
        let size = u32_at(e + 8)? as usize;
        let offset = u32_at(e + 12)? as usize;
        push_res(&mut res, 3, (i + 1) as u16, 0x1010, ico.get(offset..offset + size)?); // RT_ICON
        group.extend_from_slice(ico.get(e..e + 12)?);
        group.extend_from_slice(&((i + 1) as u16).to_le_bytes());
    }
    push_res(&mut res, 14, 1, 0x1030, &group); // RT_GROUP_ICON
    Some(res)
}

fn main() {
    println!("cargo:rerun-if-changed=res/ptg.ico");
    println!("cargo:rerun-if-changed=build.rs");
    let target_ok = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    if !target_ok {
        return;
    }
    let Ok(ico) = std::fs::read("res/ptg.ico") else { return };
    let Some(res) = ico_to_res(&ico) else {
        println!("cargo:warning=res/ptg.ico is not a valid icon; building without it");
        return;
    };
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("ptg_icon.res");
    std::fs::write(&out, res).expect("write icon resource");
    println!("cargo:rustc-link-arg-bins={}", out.display());
}
