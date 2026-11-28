//! Packs the prepared resources the way horizon-nx's `vlinks/pack.rs` does, so the console opens
//! one file instead of 28,000: every file up to 8 MiB one after another, then an index of every
//! file and folder, then a footer. Also writes the small folder the game checks the pack against:
//! the top level's files, its folders (empty), and every file above 8 MiB, which the game reads
//! from the folder.
use std::collections::HashSet;
use std::fs;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const MAGIC: &[u8; 8] = b"HZPAK001";
const END: &[u8; 8] = b"HZPAKEND";
const MAX_PACKED: u64 = 8 << 20;
const MANIFEST: &str = ".hzlinks";

struct Entry {
    rel: String,
    kind: u8,
    offset: u64,
    size: u64,
    mtime: i64,
}

fn mtime(meta: &fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs() as i64)
}

fn put_str(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(&(s.len() as u16).to_le_bytes());
    out.extend_from_slice(s.as_bytes());
}

/// Builds `<horizon_dir>/resources.hzpak` and `<horizon_dir>/resources/` from `prepared`.
/// Returns (files, bytes packed).
pub fn build(
    prepared: &Path,
    horizon_dir: &Path,
    progress: &dyn Fn(usize),
) -> Result<(usize, u64), String> {
    let resources = horizon_dir.join("resources");
    fs::create_dir_all(&resources).map_err(|e| e.to_string())?;
    let pack_path = horizon_dir.join("resources.hzpak");
    let temporary = horizon_dir.join("resources.hzpak.tmp");

    let mut top: Vec<(String, bool, u64)> = Vec::new();
    for entry in fs::read_dir(prepared).map_err(|e| format!("{}: {e}", prepared.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let meta = entry.metadata().map_err(|e| e.to_string())?;
        top.push((
            entry.file_name().to_string_lossy().into_owned(),
            meta.is_dir(),
            if meta.is_dir() { 0 } else { meta.len() },
        ));
    }

    let mut out = BufWriter::with_capacity(1 << 20, fs::File::create(&temporary).map_err(|e| e.to_string())?);
    out.write_all(MAGIC).map_err(|e| e.to_string())?;
    let mut offset = MAGIC.len() as u64;
    let root_meta = fs::metadata(prepared).map_err(|e| e.to_string())?;
    let mut entries = vec![Entry { rel: String::new(), kind: 0, offset: 0, size: 0, mtime: mtime(&root_meta) }];
    let (mut files, mut bytes) = (0usize, 0u64);
    let mut loose: Vec<String> = Vec::new();
    let mut pending = vec![String::new()];
    while let Some(dir) = pending.pop() {
        let path = if dir.is_empty() { prepared.to_path_buf() } else { prepared.join(&dir) };
        let mut names: Vec<String> = fs::read_dir(&path)
            .map_err(|e| format!("{}: {e}", path.display()))?
            .filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().into_owned()))
            .collect();
        names.sort();
        for name in names {
            let rel = if dir.is_empty() { name.clone() } else { format!("{dir}/{name}") };
            if rel.contains('\n') || name == MANIFEST {
                continue;
            }
            let full = prepared.join(&rel);
            let meta = fs::metadata(&full).map_err(|e| format!("{}: {e}", full.display()))?;
            if meta.is_dir() {
                entries.push(Entry { rel: rel.clone(), kind: 0, offset: 0, size: 0, mtime: mtime(&meta) });
                pending.push(rel);
                continue;
            }
            let size = meta.len();
            if size <= MAX_PACKED {
                let data = fs::read(&full).map_err(|e| format!("{}: {e}", full.display()))?;
                if data.len() as u64 != size {
                    return Err(format!("{} changed while packing", full.display()));
                }
                out.write_all(&data).map_err(|e| e.to_string())?;
                entries.push(Entry { rel, kind: 1, offset, size, mtime: mtime(&meta) });
                offset += size;
                bytes += size;
            } else {
                entries.push(Entry { rel: rel.clone(), kind: 2, offset: 0, size, mtime: mtime(&meta) });
                loose.push(rel);
            }
            files += 1;
            if files % 500 == 0 {
                progress(files);
            }
        }
    }
    let mut block: Vec<u8> = Vec::new();
    block.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    for e in &entries {
        put_str(&mut block, &e.rel);
        block.push(e.kind);
        block.extend_from_slice(&e.offset.to_le_bytes());
        block.extend_from_slice(&e.size.to_le_bytes());
        block.extend_from_slice(&e.mtime.to_le_bytes());
    }
    block.extend_from_slice(&(top.len() as u32).to_le_bytes());
    for (name, dir, size) in &top {
        put_str(&mut block, name);
        block.push(u8::from(*dir));
        block.extend_from_slice(&size.to_le_bytes());
    }
    out.write_all(&block).map_err(|e| e.to_string())?;
    out.write_all(&offset.to_le_bytes()).map_err(|e| e.to_string())?;
    out.write_all(&(block.len() as u64).to_le_bytes()).map_err(|e| e.to_string())?;
    out.write_all(END).map_err(|e| e.to_string())?;
    out.flush().map_err(|e| e.to_string())?;
    drop(out);
    fs::rename(&temporary, &pack_path).map_err(|e| e.to_string())?;

    // The folder the game checks the pack against.
    for (name, dir, _) in &top {
        let target = resources.join(name);
        if *dir {
            fs::create_dir_all(&target).map_err(|e| e.to_string())?;
        } else {
            fs::copy(prepared.join(name), &target).map_err(|e| e.to_string())?;
        }
    }
    for rel in &loose {
        let target: PathBuf = resources.join(rel);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        if !target.exists() {
            fs::copy(prepared.join(rel), &target).map_err(|e| e.to_string())?;
        }
    }
    // Extras put in the folder after packing (the skin's `minecraft/`) are not in the recorded
    // top level, so the game would call the folder changed and read it whole instead of the
    // pack - and the folder is only a stub. Notes in the changes file make them count: they are
    // read from the folder, everything else still comes from the pack.
    let recorded: HashSet<&str> = top.iter().map(|(n, _, _)| n.as_str()).collect();
    let mut lines = String::new();
    if let Ok(entries) = fs::read_dir(&resources) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.contains('\n') && !recorded.contains(name.as_str()) {
                lines.push_str(&format!("P {name}\nL \n"));
            }
        }
    }
    let changes = horizon_dir.join("resources.hzpak.changed");
    if lines.is_empty() {
        let _ = fs::remove_file(&changes);
    } else {
        fs::write(&changes, &lines).map_err(|e| format!("{changes:?}: {e}"))?;
    }
    Ok((files, bytes))
}
