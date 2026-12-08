use flate2::read::ZlibDecoder;
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// Dev: with `PTG_PAK_LOG=<file>` every archive read is recorded (hash -> requested path, when known)
/// and written out by [`dump_access_log`], to audit which original files the engine uses.
fn access_log() -> Option<&'static Mutex<HashMap<u32, String>>> {
    static LOG: OnceLock<Option<Mutex<HashMap<u32, String>>>> = OnceLock::new();
    LOG.get_or_init(|| std::env::var_os("PTG_PAK_LOG").map(|_| Mutex::new(HashMap::new()))).as_ref()
}

fn note_access(hash: u32, path: Option<&str>) {
    if let Some(log) = access_log() {
        if let Ok(mut m) = log.lock() {
            let e = m.entry(hash).or_default();
            if e.is_empty() {
                if let Some(p) = path {
                    *e = p.to_string();
                }
            }
        }
    }
}

/// Appends the recorded accesses (`hash<TAB>path`) to the `PTG_PAK_LOG` file.
pub fn dump_access_log() {
    let (Some(log), Some(file)) = (access_log(), std::env::var_os("PTG_PAK_LOG")) else {
        return;
    };
    if let Ok(m) = log.lock() {
        let mut out = String::new();
        for (h, p) in m.iter() {
            out.push_str(&format!("{:08x}\t{}\n", h, p));
        }
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(file) {
            let _ = f.write_all(out.as_bytes());
        }
    }
}

#[derive(Clone, Debug)]
pub struct PakEntry {
    pub hash: u32,
    pub compressed_size: u32,
    pub uncompressed_size: u32,
    pub flags: u8,
    pub offset: u32,
}

pub struct PakArchive {
    path: PathBuf,
    pub entries: Vec<PakEntry>,
    hash_to_idx: HashMap<u32, usize>,
}

/// Exact Pathway to Glory N-Gage data.pak filename hash (reverse-engineered from 6r72.app @ 0x62a28).
/// Uses Marsaglia MWC-18000 seeded with strlen(path), ASCII uppercased, backslashes normalized to '/'.
pub fn pak_hash(path: &str) -> u32 {
    let trimmed = if path.starts_with('.') && path.len() >= 2 {
        &path[2..]
    } else {
        path
    };
    let bytes = trimmed.as_bytes();
    let mut h: u32 = 0;
    let mut seed: u32 = bytes.len() as u32;
    for &b in bytes {
        let mut c = if (0x61..=0x7a).contains(&b) {
            b - 0x20
        } else {
            b
        };
        if b == b'\\' {
            c = b'/';
        }
        h = h.wrapping_add((c as u32).wrapping_mul(seed));
        let r2 = ((seed as i32) >> 16) as u32;
        let r3 = seed & 0xffff;
        seed = r2.wrapping_add(r3.wrapping_mul(18000));
    }
    h & 0x7fff_ffff
}

impl PakArchive {
    pub fn locate_and_open() -> Result<Self, String> {
        let candidates = [
            PathBuf::from("system/apps/6r72/data.pak"),
            PathBuf::from("../system/apps/6r72/data.pak"),
            PathBuf::from("../../system/apps/6r72/data.pak"),
        ];
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                for rel in [
                    "system/apps/6r72/data.pak",
                    "../system/apps/6r72/data.pak",
                    "../../system/apps/6r72/data.pak",
                    "../../../system/apps/6r72/data.pak",
                ] {
                    let p = dir.join(rel);
                    if p.exists() {
                        return Self::open(&p);
                    }
                }
            }
        }
        for c in &candidates {
            if c.exists() {
                return Self::open(c);
            }
        }
        Err("Could not locate system/apps/6r72/data.pak".to_string())
    }

    pub fn open<P: AsRef<Path>>(path: P) -> Result<Self, String> {
        let path_buf = path.as_ref().to_path_buf();
        let mut f = File::open(&path_buf).map_err(|e| format!("Failed to open data.pak: {e}"))?;
        let mut hdr = [0u8; 8];
        f.read_exact(&mut hdr).map_err(|e| e.to_string())?;
        let _data_start = u32::from_le_bytes(hdr[0..4].try_into().unwrap());
        let count = u32::from_le_bytes(hdr[4..8].try_into().unwrap()) as usize;
        // Reject files whose header cannot be a Pathway to Glory archive before allocating the table
        // (a random file would otherwise ask for gigabytes).
        let file_len = f.metadata().map(|m| m.len()).unwrap_or(0);
        if count == 0 || 8 + count as u64 * 17 > file_len {
            return Err(format!("{} is not a Pathway to Glory data.pak", path_buf.display()));
        }

        let mut table_buf = vec![0u8; count * 17];
        f.read_exact(&mut table_buf).map_err(|e| e.to_string())?;

        let mut entries = Vec::with_capacity(count);
        let mut hash_to_idx = HashMap::with_capacity(count);
        for i in 0..count {
            let b = &table_buf[i * 17..(i + 1) * 17];
            let hash = u32::from_le_bytes(b[0..4].try_into().unwrap());
            let compressed_size = u32::from_le_bytes(b[4..8].try_into().unwrap());
            let uncompressed_size = u32::from_le_bytes(b[8..12].try_into().unwrap());
            let flags = b[12];
            let offset = u32::from_le_bytes(b[13..17].try_into().unwrap());
            if offset as u64 + compressed_size as u64 > file_len {
                return Err(format!("{} is damaged or not a Pathway to Glory data.pak", path_buf.display()));
            }
            entries.push(PakEntry {
                hash,
                compressed_size,
                uncompressed_size,
                flags,
                offset,
            });
            hash_to_idx.insert(hash, i);
        }

        Ok(Self {
            path: path_buf,
            entries,
            hash_to_idx,
        })
    }

    pub fn read_index(&self, idx: usize) -> Option<Vec<u8>> {
        let e = self.entries.get(idx)?;
        note_access(e.hash, None);
        let mut f = File::open(&self.path).ok()?;
        f.seek(SeekFrom::Start(e.offset as u64)).ok()?;
        let mut raw = vec![0u8; e.compressed_size as usize];
        f.read_exact(&mut raw).ok()?;
        if e.flags == 1 {
            let mut dec = ZlibDecoder::new(&raw[..]);
            let mut out = Vec::with_capacity(e.uncompressed_size as usize);
            dec.read_to_end(&mut out).ok()?;
            Some(out)
        } else {
            Some(raw)
        }
    }

    pub fn read_path(&self, path: &str) -> Option<Vec<u8>> {
        let h = pak_hash(path);
        let &idx = self.hash_to_idx.get(&h)?;
        note_access(h, Some(path));
        self.read_index(idx)
    }

    pub fn read_text(&self, path: &str) -> Option<String> {
        let bytes = self.read_path(path)?;
        Some(bytes.into_iter().map(|b| b as char).collect())
    }

    pub fn has_path(&self, path: &str) -> bool {
        self.hash_to_idx.contains_key(&pak_hash(path))
    }
}
