//! Embeds the Windows resources (manifest, icon, version info) without any resource compiler:
//! writes a COFF object with a `.rsrc` section by hand and hands it to the linker.
//! Works with both the GNU and MSVC toolchains, nothing to install.

use std::{env, fs, path::PathBuf};

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const RT_VERSION: u16 = 16;
const RT_MANIFEST: u16 = 24;
const LANG_EN_US: u16 = 0x0409;

fn main() {
    println!("cargo:rerun-if-changed=assets/app.manifest");
    println!("cargo:rerun-if-changed=assets/app.ico");
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let mut res: Vec<(u16, u16, Vec<u8>)> = Vec::new();
    res.push((RT_MANIFEST, 1, fs::read("assets/app.manifest").expect("manifest")));
    icon(&mut res, &fs::read("assets/app.ico").expect("icon"));
    res.push((RT_VERSION, 1, version_info()));

    let obj = coff(res);
    let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("resources.o");
    fs::write(&out, obj).unwrap();
    println!("cargo:rustc-link-arg-bins={}", out.display());
}

/// .ico file -> one RT_ICON per image (ids 1..n) + RT_GROUP_ICON 1 (the "main" icon Explorer shows).
fn icon(res: &mut Vec<(u16, u16, Vec<u8>)>, ico: &[u8]) {
    let u16_at = |o: usize| u16::from_le_bytes([ico[o], ico[o + 1]]);
    let u32_at = |o: usize| u32::from_le_bytes(ico[o..o + 4].try_into().unwrap());
    let count = u16_at(4) as usize;
    let mut group = Vec::new();
    group.extend_from_slice(&[0, 0, 1, 0]);
    group.extend_from_slice(&(count as u16).to_le_bytes());
    for i in 0..count {
        let e = 6 + i * 16;
        let size = u32_at(e + 8) as usize;
        let offset = u32_at(e + 12) as usize;
        let id = (i + 1) as u16;
        res.push((RT_ICON, id, ico[offset..offset + size].to_vec()));
        group.extend_from_slice(&ico[e..e + 12]); // width, height, colors, reserved, planes, bit count, bytes
        group.extend_from_slice(&id.to_le_bytes());
    }
    res.push((RT_GROUP_ICON, 1, group));
}

fn version_info() -> Vec<u8> {
    let v: Vec<u16> = env::var("CARGO_PKG_VERSION").unwrap().split('.').map(|p| p.parse().unwrap_or(0)).collect();
    let (a, b, c) = (v[0] as u32, v[1] as u32, v[2] as u32);
    let mut fixed = Vec::new();
    for x in [0xFEEF04BDu32, 0x0001_0000, a << 16 | b, c << 16, a << 16 | b, c << 16, 0x3F, 0, 0x0004_0004, 1, 0, 0, 0] {
        fixed.extend_from_slice(&x.to_le_bytes());
    }
    let ver = format!("{a}.{b}.{c}.0");
    let strings: Vec<Vec<u8>> = [
        ("CompanyName", "Tuka"),
        ("FileDescription", "Jonsbo D34 Mon RS"),
        ("FileVersion", ver.as_str()),
        ("InternalName", "jonsbo-d34-rs"),
        ("LegalCopyright", "MIT License"),
        ("OriginalFilename", "jonsbo-d34-rs.exe"),
        ("ProductName", "Jonsbo D34 Mon RS"),
        ("ProductVersion", ver.as_str()),
    ]
    .iter()
    .map(|(k, v)| node(k, Value::Text(v), &[]))
    .collect();
    let table = node("040904b0", Value::None, &strings);
    let sfi = node("StringFileInfo", Value::None, &[table]);
    let var = node("Translation", Value::Bin(&[0x09, 0x04, 0xB0, 0x04]), &[]);
    let vfi = node("VarFileInfo", Value::None, &[var]);
    node("VS_VERSION_INFO", Value::Bin(&fixed), &[sfi, vfi])
}

enum Value<'a> {
    None,
    Bin(&'a [u8]),
    Text(&'a str),
}

fn utf16z(s: &str) -> Vec<u8> {
    s.encode_utf16().chain([0]).flat_map(|c| c.to_le_bytes()).collect()
}

fn pad4(b: &mut Vec<u8>) {
    while b.len() % 4 != 0 {
        b.push(0);
    }
}

/// One version-info block: header, key, value, children (each starting on a 4-byte boundary).
fn node(key: &str, value: Value, children: &[Vec<u8>]) -> Vec<u8> {
    let (bytes, value_len, kind) = match value {
        Value::None => (Vec::new(), 0u16, 1u16),
        Value::Bin(b) => (b.to_vec(), b.len() as u16, 0),
        Value::Text(t) => {
            let w = utf16z(t);
            let n = (w.len() / 2) as u16;
            (w, n, 1)
        }
    };
    let mut b = vec![0, 0];
    b.extend_from_slice(&value_len.to_le_bytes());
    b.extend_from_slice(&kind.to_le_bytes());
    b.extend_from_slice(&utf16z(key));
    pad4(&mut b);
    b.extend_from_slice(&bytes);
    for c in children {
        pad4(&mut b);
        b.extend_from_slice(c);
    }
    let len = b.len() as u16;
    b[0..2].copy_from_slice(&len.to_le_bytes());
    b
}

/// A COFF object whose only section is `.rsrc`: the resource directory tree (type > id > language),
/// the data entries (their RVAs fixed up by the linker through ADDR32NB relocations), then the data.
fn coff(mut res: Vec<(u16, u16, Vec<u8>)>) -> Vec<u8> {
    res.sort_by_key(|r| (r.0, r.1));
    let mut types: Vec<u16> = res.iter().map(|r| r.0).collect();
    types.dedup();

    let dir = |entries: usize| 16 + 8 * entries;
    let root_size = dir(types.len());
    let type_sizes: usize = types.iter().map(|t| dir(res.iter().filter(|r| r.0 == *t).count())).sum();
    let lang_dirs_at = root_size + type_sizes;
    let data_entries_at = lang_dirs_at + res.len() * dir(1);
    let mut data_at = data_entries_at + res.len() * 16;

    let mut s = Vec::new();
    let w16 = |s: &mut Vec<u8>, v: u16| s.extend_from_slice(&v.to_le_bytes());
    let w32 = |s: &mut Vec<u8>, v: u32| s.extend_from_slice(&v.to_le_bytes());
    let header = |s: &mut Vec<u8>, ids: usize| {
        s.extend_from_slice(&[0; 12]);
        w16(s, 0);
        w16(s, ids as u16);
    };

    // Root: one entry per type, pointing at the type's directory.
    header(&mut s, types.len());
    let mut type_dir = root_size;
    for t in &types {
        w32(&mut s, *t as u32);
        w32(&mut s, 0x8000_0000 | type_dir as u32);
        type_dir += dir(res.iter().filter(|r| r.0 == *t).count());
    }
    // Per type: one entry per id, pointing at its language directory.
    let mut index = 0;
    for t in &types {
        let ids: Vec<_> = res.iter().filter(|r| r.0 == *t).collect();
        header(&mut s, ids.len());
        for r in ids {
            w32(&mut s, r.1 as u32);
            w32(&mut s, 0x8000_0000 | (lang_dirs_at + index * dir(1)) as u32);
            index += 1;
        }
    }
    // Per resource: one language, pointing at its data entry.
    for i in 0..res.len() {
        header(&mut s, 1);
        w32(&mut s, LANG_EN_US as u32);
        w32(&mut s, (data_entries_at + i * 16) as u32);
    }
    // Data entries; the offset field gets relocated to an RVA.
    let mut relocs = Vec::new();
    for r in &res {
        relocs.push(s.len() as u32);
        w32(&mut s, data_at as u32);
        w32(&mut s, r.2.len() as u32);
        w32(&mut s, 0);
        w32(&mut s, 0);
        data_at += (r.2.len() + 7) & !7;
    }
    for r in &res {
        s.extend_from_slice(&r.2);
        while s.len() % 8 != 0 {
            s.push(0);
        }
    }

    let raw_at = 20 + 40;
    let reloc_at = raw_at + s.len();
    let sym_at = reloc_at + relocs.len() * 10;
    let reloc_count = relocs.len() as u16;
    let mut o = Vec::new();
    // File header
    w16(&mut o, 0x8664);
    w16(&mut o, 1);
    w32(&mut o, 0);
    w32(&mut o, sym_at as u32);
    w32(&mut o, 2);
    w16(&mut o, 0);
    w16(&mut o, 0);
    // Section header
    o.extend_from_slice(b".rsrc\0\0\0");
    w32(&mut o, 0);
    w32(&mut o, 0);
    w32(&mut o, s.len() as u32);
    w32(&mut o, raw_at as u32);
    w32(&mut o, reloc_at as u32);
    w32(&mut o, 0);
    w16(&mut o, relocs.len() as u16);
    w16(&mut o, 0);
    w32(&mut o, 0x4000_0040 | 0x0030_0000); // initialized data, read, 4-byte alignment
    o.extend_from_slice(&s);
    for r in relocs {
        w32(&mut o, r);
        w32(&mut o, 0); // symbol 0: the section
        w16(&mut o, 3); // IMAGE_REL_AMD64_ADDR32NB
    }
    // Symbol: the section itself (static), plus its aux record.
    o.extend_from_slice(b".rsrc\0\0\0");
    w32(&mut o, 0);
    w16(&mut o, 1);
    w16(&mut o, 0);
    o.push(3);
    o.push(1);
    w32(&mut o, s.len() as u32);
    w16(&mut o, reloc_count);
    w16(&mut o, 0);
    w32(&mut o, 0);
    w16(&mut o, 0);
    o.extend_from_slice(&[0; 4]);
    // Empty string table
    w32(&mut o, 4);
    o
}
