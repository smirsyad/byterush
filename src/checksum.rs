//! Finding a download's published checksum, so it can be checked when it finishes.
//!
//! Places looked at, most reliable first:
//! 1. the server's own headers on the download (`Repr-Digest`, `Digest`, `x-goog-hash`,
//!    `Content-MD5`), read from the request that checks the link anyway;
//! 2. for GitHub release assets, the SHA-256 GitHub publishes for each asset;
//! 3. checksum files next to the download: `file.iso.sha256` and friends, or a list such as
//!    `SHA256SUMS` in the same folder.
//!
//! A hash is only taken when it clearly belongs to this file: a checksum list must name it,
//! and a file-specific checksum file must hold nothing but the hash (and the file's name). A
//! wrong hash would report a good file as damaged, which is worse than no check.
//!
//! The extra requests go only to the download's own server (and GitHub's API for GitHub
//! links), without the browser's cookies or headers.

use crate::model::ChecksumSource;
use futures_util::StreamExt;
use reqwest::header::HeaderMap;
use std::time::Duration;

/// Hash algorithm of a normalized checksum, by its length.
pub fn algo_name(hex: &str) -> &'static str {
    match hex.len() {
        32 => "MD5",
        40 => "SHA-1",
        64 => "SHA-256",
        _ => "SHA-512",
    }
}

fn is_hash(s: &str) -> bool {
    matches!(s.len(), 32 | 40 | 64 | 128) && s.chars().all(|c| c.is_ascii_hexdigit())
}

/// Standard base64 (with or without padding) to lower-case hex.
fn b64_to_hex(s: &str) -> Option<String> {
    let mut bits = 0u32;
    let mut n = 0;
    let mut out = Vec::new();
    for c in s.trim().trim_end_matches('=').bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        } as u32;
        bits = (bits << 6) | v;
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((bits >> n) as u8);
            bits &= (1 << n) - 1;
        }
    }
    let hex: String = out.iter().map(|b| format!("{b:02x}")).collect();
    is_hash(&hex).then_some(hex)
}

/// A checksum the server states for the body it sends, strongest algorithm first.
pub fn from_headers(h: &HeaderMap) -> Option<String> {
    let mut found: Vec<String> = Vec::new();
    // RFC 9530 `Repr-Digest: sha-256=:<b64>:` and RFC 3230 `Digest: SHA-256=<b64>`.
    for name in ["repr-digest", "digest"] {
        for v in h.get_all(name).iter().filter_map(|v| v.to_str().ok()) {
            for part in v.split(',') {
                let Some((algo, val)) = part.split_once('=') else { continue };
                let algo = algo.trim().to_ascii_lowercase();
                if matches!(algo.as_str(), "sha-256" | "sha-512" | "md5" | "sha") {
                    found.extend(b64_to_hex(val.trim().trim_matches(':')));
                }
            }
        }
    }
    // Google Cloud Storage: `x-goog-hash: crc32c=...,md5=<b64>`.
    for v in h.get_all("x-goog-hash").iter().filter_map(|v| v.to_str().ok()) {
        for part in v.split(',') {
            if let Some(val) = part.trim().strip_prefix("md5=") {
                found.extend(b64_to_hex(val));
            }
        }
    }
    if let Some(v) = h.get("content-md5").and_then(|v| v.to_str().ok()) {
        found.extend(b64_to_hex(v));
    }
    found.into_iter().max_by_key(|h| h.len())
}

fn base_name(path: &str) -> &str {
    let p = path.trim().trim_start_matches('*');
    p.rsplit(['/', '\\']).next().unwrap_or(p)
}

/// The hash a checksum list gives for one of `names` (GNU `hash  name`, `hash *name`, or BSD
/// `SHA256 (name) = hash` lines). The strongest one if the list has several.
pub fn match_in_list(text: &str, names: &[&str]) -> Option<String> {
    let wanted = |n: &str| names.iter().any(|w| !w.is_empty() && base_name(n).eq_ignore_ascii_case(w));
    let mut best: Option<String> = None;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let hit = if let Some((left, hash)) = line.rsplit_once(" = ").filter(|(l, _)| l.ends_with(')')) {
            // BSD style.
            let name = left.split_once('(').map(|(_, n)| n.trim_end_matches(')')).unwrap_or("");
            (wanted(name) && is_hash(hash.trim())).then(|| hash.trim().to_ascii_lowercase())
        } else {
            let mut it = line.splitn(2, char::is_whitespace);
            let (hash, name) = (it.next().unwrap_or(""), it.next().unwrap_or(""));
            (is_hash(hash) && wanted(name)).then(|| hash.to_ascii_lowercase())
        };
        if let Some(h) = hit {
            if best.as_ref().is_none_or(|b| h.len() > b.len()) {
                best = Some(h);
            }
        }
    }
    best
}

/// A file-specific checksum file (`file.iso.sha256`): a list line naming the file, or nothing
/// but one hash.
pub fn match_in_sidecar(text: &str, names: &[&str]) -> Option<String> {
    match_in_list(text, names).or_else(|| {
        let t = text.trim();
        (is_hash(t)).then(|| t.to_ascii_lowercase())
    })
}

/// `github.com/<owner>/<repo>/releases/download/<tag>/<name>` → (owner, repo, tag, name).
fn github_asset(url: &url::Url) -> Option<(String, String, String, String)> {
    if url.host_str() != Some("github.com") {
        return None;
    }
    let segs: Vec<&str> = url.path_segments()?.collect();
    if segs.len() < 6 || segs[2] != "releases" || segs[3] != "download" {
        return None;
    }
    let dec = |s: &str| percent_encoding::percent_decode_str(s).decode_utf8_lossy().to_string();
    let tag = segs[4..segs.len() - 1].iter().map(|s| dec(s)).collect::<Vec<_>>().join("/");
    Some((segs[0].to_string(), segs[1].to_string(), tag, dec(segs[segs.len() - 1])))
}

/// Up to `limit` bytes of a small text file, or None (missing, HTML, too big, not text).
async fn fetch_small(client: &reqwest::Client, url: &str, limit: usize) -> Option<String> {
    let resp = tokio::time::timeout(Duration::from_secs(8), client.get(url).send()).await.ok()?.ok()?;
    if !resp.status().is_success() || resp.content_length().is_some_and(|n| n as usize > limit) {
        return None;
    }
    let ctype = resp.headers().get(reqwest::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").to_ascii_lowercase();
    if ctype.contains("html") || ctype.contains("json") || ctype.starts_with("image/") || ctype.starts_with("video/") {
        return None;
    }
    let mut body = Vec::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = tokio::time::timeout(Duration::from_secs(8), stream.next()).await.ok()? {
        body.extend_from_slice(&chunk.ok()?);
        if body.len() > limit {
            return None;
        }
    }
    let text = String::from_utf8(body).ok()?;
    (!text.trim_start().starts_with('<')).then_some(text)
}

/// GitHub's SHA-256 for a release asset.
async fn from_github(client: &reqwest::Client, api_base: &str, owner: &str, repo: &str, tag: &str, name: &str) -> Option<String> {
    let tag_enc = percent_encoding::utf8_percent_encode(tag, percent_encoding::NON_ALPHANUMERIC).to_string();
    let api = format!("{api_base}/repos/{owner}/{repo}/releases/tags/{tag_enc}");
    let resp = tokio::time::timeout(Duration::from_secs(10), client.get(&api).header("Accept", "application/vnd.github+json").send())
        .await
        .ok()?
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let v: serde_json::Value = serde_json::from_str(&resp.text().await.ok()?).ok()?;
    let digest = v.get("assets")?.as_array()?.iter().find(|a| a.get("name").and_then(|n| n.as_str()) == Some(name))?.get("digest")?.as_str()?;
    let hex = digest.strip_prefix("sha256:")?.to_ascii_lowercase();
    is_hash(&hex).then_some(hex)
}

/// Checksum files tried next to a download, in order of preference.
fn candidates(name: &str) -> Vec<(String, bool)> {
    let mut v: Vec<(String, bool)> = ["sha256", "sha512", "sha256sum", "sha1", "md5"].iter().map(|ext| (format!("{name}.{ext}"), true)).collect();
    v.extend(
        ["SHA256SUMS", "SHA256SUMS.txt", "sha256sums.txt", "SHASUMS256.txt", "SHA512SUMS", "checksums.txt", "CHECKSUMS", "MD5SUMS"]
            .iter()
            .map(|f| (f.to_string(), false)),
    );
    v
}

/// Looks for a published checksum of the file at `url` (sources 2 and 3 above). `names`: the
/// file names a checksum list may use for it (the link's, the server's). `api_base` is GitHub's
/// API (`https://api.github.com`; tests point it elsewhere).
pub async fn lookup(client: &reqwest::Client, url: &str, names: &[String], api_base: &str) -> Option<(String, ChecksumSource)> {
    let parsed = url::Url::parse(url).ok()?;
    let mut names: Vec<String> = names.iter().filter(|n| !n.is_empty()).cloned().collect();
    if let Some((owner, repo, tag, name)) = github_asset(&parsed) {
        if let Some(h) = from_github(client, api_base, &owner, &repo, &tag, &name).await {
            return Some((h, ChecksumSource::GitHub));
        }
        names.push(name);
    }
    // Checksum files only make sense for a plain file path: no query (signed or generated
    // links), and a last path segment that is the file itself.
    if parsed.query().is_some() || !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let last = parsed.path_segments()?.next_back()?.to_string();
    let link_name = percent_encoding::percent_decode_str(&last).decode_utf8_lossy().to_string();
    if link_name.is_empty() || !link_name.contains('.') {
        return None;
    }
    if !names.contains(&link_name) {
        names.insert(0, link_name.clone());
    }
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let folder = parsed.join("./").ok()?;
    let mut tries = futures_util::stream::iter(candidates(&last).into_iter().map(|(file, own)| {
        let target = folder.join(&file).ok();
        async move {
            let text = fetch_small(client, target?.as_str(), if own { 4096 } else { 1 << 20 }).await?;
            Some((text, file, own))
        }
    }))
    .buffered(4);
    while let Some(res) = tries.next().await {
        let Some((text, file, own)) = res else { continue };
        let hit = if own { match_in_sidecar(&text, &refs) } else { match_in_list(&text, &refs) };
        if let Some(h) = hit {
            let file = percent_encoding::percent_decode_str(&file).decode_utf8_lossy().to_string();
            return Some((h, ChecksumSource::File(file)));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const H256: &str = "92c021d50627b8452584d0bf74afe5b89f83d3f971bec420a6ed18f5e74e50ad";

    #[test]
    fn lists() {
        let gnu = format!("{H256}  other.zip\n{}  ubuntu.iso\n{H256} *./dir/app-1.0.exe\n", "a".repeat(64));
        assert_eq!(match_in_list(&gnu, &["app-1.0.exe"]).as_deref(), Some(H256));
        assert_eq!(match_in_list(&gnu, &["UBUNTU.ISO"]), Some("a".repeat(64)));
        assert_eq!(match_in_list(&gnu, &["missing.zip"]), None);
        let bsd = format!("SHA256 (app.zip) = {H256}\nMD5 (app.zip) = {}\n", "b".repeat(32));
        assert_eq!(match_in_list(&bsd, &["app.zip"]).as_deref(), Some(H256));
        // A hash alone is only accepted from a file-specific checksum file.
        assert_eq!(match_in_list(H256, &["app.zip"]), None);
        assert_eq!(match_in_sidecar(&format!("{H256}\n"), &["app.zip"]).as_deref(), Some(H256));
        assert_eq!(match_in_sidecar(&format!("{H256}  other.zip\n"), &["app.zip"]), None);
        assert_eq!(match_in_sidecar("not a hash", &["app.zip"]), None);
    }

    #[test]
    fn headers() {
        let mut h = HeaderMap::new();
        // sha-256 of "hello", base64.
        h.insert("repr-digest", "sha-256=:LPJNul+wow4m6DsqxbninhsWHlwfp0JecwQzYpOLmCQ=:".parse().unwrap());
        assert_eq!(from_headers(&h).as_deref(), Some("2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"));
        let mut g = HeaderMap::new();
        g.insert("x-goog-hash", "crc32c=n03x6A==,md5=XUFAKrxLKna5cZ2REBfFkg==".parse().unwrap());
        assert_eq!(from_headers(&g).as_deref(), Some("5d41402abc4b2a76b9719d911017c592"));
        assert_eq!(from_headers(&HeaderMap::new()), None);
    }

    #[test]
    fn github_links() {
        let u = url::Url::parse("https://github.com/o/r/releases/download/v1.2/app%20x.zip").unwrap();
        assert_eq!(github_asset(&u), Some(("o".into(), "r".into(), "v1.2".into(), "app x.zip".into())));
        assert_eq!(github_asset(&url::Url::parse("https://github.com/o/r/archive/v1.zip").unwrap()), None);
    }
}
