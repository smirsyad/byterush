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
