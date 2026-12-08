//! Building FAT16/FAT32 SD card images from files (e.g. a folder on the
//! host), for esxDOS. Names must be 8.3; `card_image` maps longer names.



#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fat {
    Fat16,
    Fat32,
}

/// Where the partition starts (sector), as on most cards.
pub const PART_START: u64 = 2048;

struct Node {
    name: [u8; 11],
    dir: bool,
    data: Vec<u8>,
    children: Vec<usize>,
    parent: usize,
    cluster: u32,
}

/// 8.3 name in directory form ("LS" -> "LS         ", "A.TAP" -> "A       TAP").
pub fn short_name(name: &str) -> [u8; 11] {
    let mut n = [b' '; 11];
    let (base, ext) = match name.rsplit_once('.') {
        Some((b, e)) => (b, e),
        None => (name, ""),
    };
    assert!(base.len() <= 8 && ext.len() <= 3 && !base.is_empty(), "not 8.3: {name}");
    for (i, c) in base.bytes().enumerate() {
        n[i] = c.to_ascii_uppercase();
    }
    for (i, c) in ext.bytes().enumerate() {
        n[8 + i] = c.to_ascii_uppercase();
    }
    n
}

/// A disk image of `total_sectors` with an MBR and one FAT partition
/// holding `files` (paths with '/', 8.3 names; directories are created).
pub fn format(total_sectors: u64, fat: Fat, files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let part_sectors = total_sectors - PART_START;
    let (spc, reserved, root_entries): (u64, u64, u64) = match fat {
        Fat::Fat16 => (4, 4, 512),
        Fat::Fat32 => (1, 32, 0),
    };
    let entry_bytes = if fat == Fat::Fat16 { 2 } else { 4 };
    let root_sectors = root_entries * 32 / 512;
    // FAT size: iterate to a fixed point.
    let mut fat_sectors = 1;
    let clusters = loop {
        let data = part_sectors - reserved - 2 * fat_sectors - root_sectors;
        let clusters = data / spc;
        let need = ((clusters + 2) * entry_bytes).div_ceil(512);
        if need <= fat_sectors {
            break clusters;
        }
        fat_sectors = need;
    };
    match fat {
        Fat::Fat16 => assert!(
            (4085..65525).contains(&clusters),
            "{clusters} clusters is not FAT16"
        ),
        Fat::Fat32 => assert!(clusters >= 65525, "{clusters} clusters is not FAT32"),
    }
    let cluster_bytes = (spc * 512) as usize;

    // The tree.
    let mut nodes = vec![Node {
        name: [b' '; 11],
        dir: true,
        data: vec![],
        children: vec![],
        parent: 0,
        cluster: 0,
    }];
    for (path, data) in files {
        // A path ending in '/' is an (empty) directory.
        let dir_only = path.ends_with('/');
        let parts: Vec<&str> = path.trim_end_matches('/').split('/').collect();
        let mut cur = 0;
        for (i, part) in parts.iter().enumerate() {
            let name = short_name(part);
            let last = i == parts.len() - 1 && !dir_only;
            let found = nodes[cur]
                .children
                .iter()
                .copied()
                .find(|&c| nodes[c].name == name);
            cur = match found {
                Some(c) => c,
                None => {
                    let id = nodes.len();
                    nodes.push(Node {
                        name,
                        dir: !last,
                        data: if last { data.clone() } else { vec![] },
                        children: vec![],
                        parent: cur,
                        cluster: 0,
                    });
                    nodes[cur].children.push(id);
                    id
                }
            };
        }
    }

    // Allocate clusters in order.
    let mut fat_table = vec![0u32; (clusters + 2) as usize];
    fat_table[0] = if fat == Fat::Fat16 {
        0xFFF8
    } else {
        0x0FFF_FFF8
    };
    fat_table[1] = if fat == Fat::Fat16 {
        0xFFFF
    } else {
        0x0FFF_FFFF
    };
    let eoc = if fat == Fat::Fat16 {
        0xFFFF
    } else {
        0x0FFF_FFFF
    };
    let mut next = 2u32;
    let mut alloc = |bytes: usize, fat_table: &mut Vec<u32>| -> u32 {
        let n = bytes.div_ceil(cluster_bytes) as u32;
        if n == 0 {
            return 0;
        }
        let first = next;
        for c in first..first + n {
            fat_table[c as usize] = if c == first + n - 1 { eoc } else { c + 1 };
        }
        next += n;
        assert!((next as u64) < clusters + 2, "disk full");
        first
    };
    #[allow(clippy::needless_range_loop)]
    for id in 0..nodes.len() {
        let bytes = if nodes[id].dir {
            if id == 0 && fat == Fat::Fat16 {
                continue;
            }
            // ".", "..", the children, an end marker; at least one cluster.
            ((nodes[id].children.len() + 3) * 32).max(1)
        } else {
            nodes[id].data.len()
        };
        nodes[id].cluster = alloc(bytes, &mut fat_table);
    }

    let mut img = vec![0u8; (total_sectors * 512) as usize];
    // MBR.
    {
        let p = &mut img[446..462];
        p[0] = 0x00;
        p[1..4].copy_from_slice(&[0xFE, 0xFF, 0xFF]);
        p[4] = if fat == Fat::Fat16 { 0x06 } else { 0x0C };
        p[5..8].copy_from_slice(&[0xFE, 0xFF, 0xFF]);
        p[8..12].copy_from_slice(&(PART_START as u32).to_le_bytes());
        p[12..16].copy_from_slice(&(part_sectors as u32).to_le_bytes());
        img[510] = 0x55;
        img[511] = 0xAA;
    }
    let base = (PART_START * 512) as usize;
    // Boot sector.
    {
        let b = &mut img[base..base + 512];
        b[0..3].copy_from_slice(&[0xEB, if fat == Fat::Fat16 { 0x3C } else { 0x58 }, 0x90]);
        b[3..11].copy_from_slice(b"FERRITE ");
        b[11..13].copy_from_slice(&512u16.to_le_bytes());
        b[13] = spc as u8;
        b[14..16].copy_from_slice(&(reserved as u16).to_le_bytes());
        b[16] = 2;
        b[17..19].copy_from_slice(&(root_entries as u16).to_le_bytes());
        if part_sectors < 65536 && fat == Fat::Fat16 {
            b[19..21].copy_from_slice(&(part_sectors as u16).to_le_bytes());
        } else {
            b[32..36].copy_from_slice(&(part_sectors as u32).to_le_bytes());
        }
        b[21] = 0xF8;
        b[24..26].copy_from_slice(&63u16.to_le_bytes());
        b[26..28].copy_from_slice(&255u16.to_le_bytes());
        b[28..32].copy_from_slice(&(PART_START as u32).to_le_bytes());
        let ext = if fat == Fat::Fat16 {
            b[22..24].copy_from_slice(&(fat_sectors as u16).to_le_bytes());
            36
        } else {
            b[36..40].copy_from_slice(&(fat_sectors as u32).to_le_bytes());
            b[44..48].copy_from_slice(&nodes[0].cluster.to_le_bytes());
            b[48..50].copy_from_slice(&1u16.to_le_bytes()); // FSInfo
            b[50..52].copy_from_slice(&6u16.to_le_bytes()); // backup boot sector
            64
        };
        b[ext] = 0x80;
        b[ext + 2] = 0x29;
        b[ext + 3..ext + 7].copy_from_slice(&0x2026_1103u32.to_le_bytes());
        b[ext + 7..ext + 18].copy_from_slice(b"FERRITE    ");
        b[ext + 18..ext + 26].copy_from_slice(if fat == Fat::Fat16 {
            b"FAT16   "
        } else {
            b"FAT32   "
        });
        b[510] = 0x55;
        b[511] = 0xAA;
    }
    if fat == Fat::Fat32 {
        let boot: Vec<u8> = img[base..base + 512].to_vec();
        img[base + 6 * 512..base + 7 * 512].copy_from_slice(&boot);
        let fs = &mut img[base + 512..base + 1024];
        fs[0..4].copy_from_slice(&0x4161_5252u32.to_le_bytes());
        fs[484..488].copy_from_slice(&0x6141_7272u32.to_le_bytes());
        fs[488..492].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        fs[492..496].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        fs[508..512].copy_from_slice(&0xAA55_0000u32.to_le_bytes());
    }
    // FATs.
    for copy in 0..2 {
        let start = base + ((reserved + copy * fat_sectors) * 512) as usize;
        for (i, &v) in fat_table.iter().enumerate() {
            if fat == Fat::Fat16 {
                img[start + i * 2..start + i * 2 + 2].copy_from_slice(&(v as u16).to_le_bytes());
            } else {
                img[start + i * 4..start + i * 4 + 4].copy_from_slice(&v.to_le_bytes());
            }
        }
    }
    let root_dir_off = base + ((reserved + 2 * fat_sectors) * 512) as usize;
    let data_off = root_dir_off + (root_sectors * 512) as usize;
    let cluster_off = |c: u32| data_off + (c as usize - 2) * cluster_bytes;
    // Directories and files.
    let entry = |name: &[u8; 11], dir: bool, cluster: u32, size: u32| -> [u8; 32] {
        let mut e = [0u8; 32];
        e[..11].copy_from_slice(name);
        e[11] = if dir { 0x10 } else { 0x20 };
        e[20..22].copy_from_slice(&((cluster >> 16) as u16).to_le_bytes());
        e[22..24].copy_from_slice(&0x6000u16.to_le_bytes()); // 12:00
        e[24..26].copy_from_slice(&(((2026 - 1980) << 9 | 11 << 5 | 3) as u16).to_le_bytes());
        e[26..28].copy_from_slice(&(cluster as u16).to_le_bytes());
        e[28..32].copy_from_slice(&size.to_le_bytes());
        e
    };
    for id in 0..nodes.len() {
        let n = &nodes[id];
        if n.dir {
            let mut entries = Vec::new();
            if id == 0 {
                let mut label = [0u8; 32];
                label[..11].copy_from_slice(b"FERRITE    ");
                label[11] = 0x08;
                entries.push(label);
            } else {
                let parent = if n.parent == 0 {
                    0
                } else {
                    nodes[n.parent].cluster
                };
                entries.push(entry(b".          ", true, n.cluster, 0));
                entries.push(entry(b"..         ", true, parent, 0));
            }
            for &c in &n.children {
                let c = &nodes[c];
                entries.push(entry(
                    &c.name,
                    c.dir,
                    c.cluster,
                    if c.dir { 0 } else { c.data.len() as u32 },
                ));
            }
            let off = if id == 0 && fat == Fat::Fat16 {
                root_dir_off
            } else {
                cluster_off(n.cluster)
            };
            if id == 0 && fat == Fat::Fat16 {
                assert!(entries.len() <= root_entries as usize);
            }
            for (i, e) in entries.iter().enumerate() {
                img[off + i * 32..off + i * 32 + 32].copy_from_slice(e);
            }
        } else if n.cluster != 0 {
            let off = cluster_off(n.cluster);
            img[off..off + n.data.len()].copy_from_slice(&n.data);
        }
    }
    img
}


/// Make 8.3 names for arbitrary paths (unique per directory: long names
/// become NAME~1.EXT, NAME~2.EXT...; characters FAT does not allow become _).
pub fn dos_paths(files: &[(String, Vec<u8>)]) -> Vec<(String, Vec<u8>)> {
    use std::collections::{HashMap, HashSet};
    fn clean(s: &str) -> String {
        s.chars()
            .map(|c| if c.is_ascii_alphanumeric() || "!#$%&'()-@^_`{}~".contains(c) { c.to_ascii_uppercase() } else { '_' })
            .collect()
    }
    let mut taken: HashMap<String, HashSet<String>> = HashMap::new();
    let mut mapped: HashMap<String, String> = HashMap::new();
    let mut out = Vec::new();
    for (path, data) in files {
        let mut parts = Vec::new();
        let mut parent = String::new();
        for (i, comp) in path.split('/').filter(|c| !c.is_empty()).enumerate() {
            let key = format!("{parent}/{comp}");
            let short = if let Some(s) = mapped.get(&key) {
                s.clone()
            } else {
                let (base, ext) = match comp.rsplit_once('.') {
                    Some((b, e)) if !b.is_empty() => (clean(b), clean(e)),
                    _ => (clean(comp), String::new()),
                };
                let ext: String = ext.chars().take(3).collect();
                let used = taken.entry(parent.clone()).or_default();
                let mut n = 0;
                let short = loop {
                    let b = if n == 0 && base.len() <= 8 {
                        base.clone()
                    } else {
                        let tail = format!("~{}", n.max(1));
                        format!("{}{}", &base[..base.len().min(8 - tail.len())], tail)
                    };
                    let cand = if ext.is_empty() { b } else { format!("{b}.{ext}") };
                    if !used.contains(&cand) {
                        break cand;
                    }
                    n += 1;
                };
                used.insert(short.clone());
                mapped.insert(key.clone(), short.clone());
                short
            };
            let _ = i;
            parts.push(short);
            parent = key;
        }
        let mut p = parts.join("/");
        if path.ends_with('/') {
            p.push('/');
        }
        out.push((p, data.clone()));
    }
    out
}

/// A FAT card image (FAT16 up to 2 GB, else FAT32) of `size_mb` holding
/// `files` (any names; see `dos_paths`; a path ending in '/' makes an empty
/// directory). Errors if they do not fit.
pub fn card_image(files: &[(String, Vec<u8>)], size_mb: u64) -> Result<Vec<u8>, String> {
    let files = dos_paths(files);
    let total: u64 = files.iter().map(|(_, d)| d.len() as u64 + 4096).sum();
    if total > size_mb * 1024 * 1024 * 9 / 10 {
        return Err(format!("{} MB of files do not fit on a {size_mb} MB card", total / (1024 * 1024)));
    }
    let fat = if size_mb <= 2048 { Fat::Fat16 } else { Fat::Fat32 };
    Ok(format(size_mb * 2048, fat, &files))
}
