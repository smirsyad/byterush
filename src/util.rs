use std::fs::File;
use std::path::Path;

pub fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = bytes as f64;
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{bytes} B")
    } else if v >= 100.0 {
        format!("{v:.0} {}", UNITS[i])
    } else if v >= 10.0 {
        format!("{v:.1} {}", UNITS[i])
    } else {
        format!("{v:.2} {}", UNITS[i])
    }
}

pub fn format_speed(bytes_per_sec: f64) -> String {
    format!("{}/s", format_size(bytes_per_sec.max(0.0) as u64))
}

pub fn format_eta(secs: f64) -> String {
    if !secs.is_finite() || secs <= 0.0 {
        return "—".into();
    }
    let s = secs.round() as u64;
    if s >= 86_400 {
        format!("{}d {}h", s / 86_400, (s % 86_400) / 3600)
    } else if s >= 3600 {
        format!("{}h {}m", s / 3600, (s % 3600) / 60)
    } else if s >= 60 {
        format!("{}m {}s", s / 60, s % 60)
    } else {
        format!("{s}s")
    }
}

pub fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_end_matches(['.', ' ']).to_string();
    if trimmed.is_empty() {
        "download".into()
    } else {
        trimmed
    }
}

pub fn filename_from_url(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    let last = parsed.path_segments()?.filter(|s| !s.is_empty()).last()?;
    let decoded = percent_encoding::percent_decode_str(last)
        .decode_utf8_lossy()
        .to_string();
    (!decoded.is_empty()).then(|| sanitize_filename(&decoded))
}

pub fn parse_content_disposition(value: &str) -> Option<String> {
    let parts: Vec<&str> = value.split(';').map(str::trim).collect();
    for p in &parts {
        if p.len() > 9 && p[..9].eq_ignore_ascii_case("filename*") {
            let rest = p.split_once('=')?.1.trim().trim_matches('"');
            let encoded = rest.splitn(3, '\'').nth(2).unwrap_or(rest);
            let name = percent_encoding::percent_decode_str(encoded)
                .decode_utf8_lossy()
                .to_string();
            if !name.is_empty() {
                return Some(name);
            }
        }
    }
    for p in &parts {
        if p.len() > 8 && p[..8].eq_ignore_ascii_case("filename") && !p[8..].starts_with('*') {
            let name = p.split_once('=')?.1.trim().trim_matches('"').to_string();
            if !name.is_empty() {
                return Some(name);
            }
        }
    }
    None
}

/// Returns `name`, or `name (n).ext`, so that it does not collide on disk or with `taken`.
pub fn unique_name(dir: &Path, name: &str, taken: impl Fn(&str) -> bool) -> String {
    let free = |c: &str| !taken(c) && !dir.join(c).exists();
    if free(name) {
        return name.to_string();
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    for i in 1..10_000 {
        let candidate = format!("{stem} ({i}){ext}");
        if free(&candidate) {
            return candidate;
        }
    }
    format!("{stem}-{}{ext}", now_unix())
}

pub fn write_all_at(file: &File, mut buf: &[u8], mut offset: u64) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileExt;
        while !buf.is_empty() {
            let n = file.seek_write(buf, offset)?;
            if n == 0 {
                return Err(std::io::ErrorKind::WriteZero.into());
            }
            buf = &buf[n..];
            offset += n as u64;
        }
        Ok(())
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileExt;
        let _ = &mut buf;
        let _ = &mut offset;
        file.write_all_at(buf, offset)
    }
}

pub fn reveal_in_folder(path: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        if path.exists() {
            let _ = std::process::Command::new("explorer")
                .raw_arg(format!("/select,\"{}\"", path.display()))
                .spawn();
            return;
        }
    }
    if let Some(dir) = path.parent() {
        let _ = open::that(dir);
    }
}

/// Whether release version `a` ("0.1.7", "v0.2.0") is newer than `b`. A pre-release
/// ("0.1.7-beta.1") counts as older than the release with the same number.
pub fn is_newer_version(a: &str, b: &str) -> bool {
    fn parse(v: &str) -> (Vec<u64>, bool) {
        let v = v.trim().trim_start_matches('v');
        let (core, pre) = match v.split_once('-') {
            Some((c, _)) => (c, true),
            None => (v, false),
        };
        (core.split('.').map(|p| p.parse().unwrap_or(0)).collect(), pre)
    }
    let ((mut x, x_pre), (mut y, y_pre)) = (parse(a), parse(b));
    let n = x.len().max(y.len());
    x.resize(n, 0);
    y.resize(n, 0);
    match x.cmp(&y) {
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Less => false,
        std::cmp::Ordering::Equal => !x_pre && y_pre,
    }
}

#[cfg(test)]
mod version_tests {
    use super::is_newer_version as newer;

    #[test]
    fn compares_versions() {
        assert!(newer("0.1.7", "0.1.6"));
        assert!(newer("v0.2.0", "0.1.12"));
        assert!(newer("0.1.10", "0.1.9"));
        assert!(newer("1.0", "0.9.9"));
        assert!(!newer("0.1.6", "0.1.6"));
        assert!(!newer("0.1.5", "0.1.6"));
        assert!(!newer("0.1.7-beta.1", "0.1.7"));
        assert!(newer("0.1.7", "0.1.7-beta.1"));
        assert!(!newer("garbage", "0.1.6"));
    }
}

/// Lower-case hex SHA-256 of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// A checksum the user typed: the hex of an MD5 (32), SHA-1 (40), SHA-256 (64) or SHA-512 (128)
/// hash, optionally prefixed like "sha256:". Returns it in lower case, or None if it isn't one.
pub fn parse_checksum(s: &str) -> Option<String> {
    let s = s.trim();
    let s = s.rsplit(':').next().unwrap_or(s).trim().to_ascii_lowercase();
    (matches!(s.len(), 32 | 40 | 64 | 128) && s.chars().all(|c| c.is_ascii_hexdigit())).then_some(s)
}

/// Whether the file's hash equals `expected` (from `parse_checksum`; its length picks the hash).
pub fn file_checksum_matches(path: &std::path::Path, expected: &str) -> std::io::Result<bool> {
    fn hash<D: sha2::Digest>(f: &mut std::fs::File) -> std::io::Result<String> {
        use std::io::Read;
        let mut h = D::new();
        let mut buf = vec![0u8; 1 << 20];
        loop {
            let n = f.read(&mut buf)?;
            if n == 0 {
                break;
            }
            h.update(&buf[..n]);
        }
        Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
    }
    let mut f = std::fs::File::open(path)?;
    let got = match expected.len() {
        32 => hash::<md5::Md5>(&mut f)?,
        40 => hash::<sha1::Sha1>(&mut f)?,
        64 => hash::<sha2::Sha256>(&mut f)?,
        128 => hash::<sha2::Sha512>(&mut f)?,
        _ => return Ok(false),
    };
    Ok(got == expected)
}

#[cfg(test)]
mod checksum_tests {
    use super::*;

    #[test]
    fn checks_files() {
        assert_eq!(parse_checksum(" SHA256:BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD ").as_deref(),
                   Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"));
        assert_eq!(parse_checksum("abc"), None);
        assert_eq!(parse_checksum(&"z".repeat(64)), None);
        let p = std::env::temp_dir().join(format!("byterush-checksum-{}.txt", std::process::id()));
        std::fs::write(&p, b"abc").unwrap();
        assert!(file_checksum_matches(&p, "900150983cd24fb0d6963f7d28e17f72").unwrap());
        assert!(file_checksum_matches(&p, "a9993e364706816aba3e25717850c26c9cd0d89d").unwrap());
        assert!(file_checksum_matches(&p, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad").unwrap());
        assert!(!file_checksum_matches(&p, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ae").unwrap());
        let _ = std::fs::remove_file(&p);
    }
}

/// Marks a file sparse (or not again) on NTFS. A new file that is pre-sized and then written at
/// several offsets at once (one per connection) would otherwise make Windows zero-fill
/// everything before each far write first: gigabytes of extra writes, and a stalled write
/// call. Ignored where unsupported (FAT32, exFAT, some network shares).
pub fn set_sparse(file: &File, sparse: bool) {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        #[link(name = "kernel32")]
        extern "system" {
            fn DeviceIoControl(h: isize, code: u32, inb: *const u8, insz: u32, outb: *mut u8, outsz: u32, ret: *mut u32, ov: *mut u8) -> i32;
        }
        const FSCTL_SET_SPARSE: u32 = 0x0009_00C4;
        // FILE_SET_SPARSE_BUFFER { BOOLEAN SetSparse }
        let flag = sparse as u8;
        let mut ret = 0u32;
        unsafe {
            DeviceIoControl(file.as_raw_handle() as isize, FSCTL_SET_SPARSE, &flag, 1, std::ptr::null_mut(), 0, &mut ret, std::ptr::null_mut());
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (file, sparse);
    }
}

/// Measures the stall of the first far write into a freshly pre-sized file, plain vs sparse
/// (opt-in): `cargo test --release far_write_stall -- --ignored --nocapture`
#[cfg(test)]
mod far_write_bench {
    #[test]
    #[ignore]
    fn far_write_stall() {
        let size: u64 = 4 << 30;
        for sparse in [false, true, false, true] {
            let p = std::env::temp_dir().join(format!("byterush-farwrite-{}-{sparse}.bin", std::process::id()));
            let f = std::fs::OpenOptions::new().create(true).truncate(true).read(true).write(true).open(&p).unwrap();
            if sparse {
                super::set_sparse(&f, true);
            }
            f.set_len(size).unwrap();
            let t = std::time::Instant::now();
            super::write_all_at(&f, &[7u8; 64 * 1024], size - 64 * 1024).unwrap();
            f.sync_all().unwrap();
            let dt = t.elapsed();
            let on_disk = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
            println!("FARWRITE 4 GiB file, sparse={sparse}: first write near the end took {:.0} ms (file length {} MiB)", dt.as_secs_f64() * 1000.0, on_disk >> 20);
            drop(f);
            let _ = std::fs::remove_file(&p);
        }
    }
}
