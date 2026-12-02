//! Localhost HTTP endpoint so browser extensions, bookmarklets or scripts can
//! hand links to the app. Links are never downloaded silently: they open the
//! "New download" dialog so the user confirms them.
//!
//!   GET  /ping                      -> {"ok":true,"app":"byterush","version":"x.y.z"}
//!   GET  /add?url=<url>&name=<name>
//!   POST /add   {"url": "...", "urls": ["..."], "name": "...", "referrer": "...",
//!                "headers": {"cookie": "...", "referer": "...", "user-agent": "..."},
//!                "checksum": "<hex>"}   (checksum: one link only, e.g. from the download page)
//!                "checksums": {"<url>": "<hex>", …}  (several links: each one's, from the page)
//!               (or plain text, one link per line)
//!
//! Only cookie, referer, user-agent, origin and accept-language headers are accepted.

use crate::engine::{Event, Inner, IntegrationState};
use crate::model::Headers;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_util::sync::CancellationToken;

pub(crate) async fn serve(inner: Arc<Inner>, port: u16, token: CancellationToken) {
    let listener = match TcpListener::bind(("127.0.0.1", port)).await {
        Ok(l) => l,
        Err(e) => {
            inner.set_integration(IntegrationState::Failed(e.to_string()));
            return;
        }
    };
    inner.set_integration(IntegrationState::Listening(port));
    loop {
        tokio::select! {
            _ = token.cancelled() => break,
            res = listener.accept() => {
                if let Ok((sock, _)) = res {
                    let inner = inner.clone();
                    tokio::spawn(async move {
                        let _ = tokio::time::timeout(Duration::from_secs(10), handle(inner, sock)).await;
                    });
                }
            }
        }
    }
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

async fn handle(inner: Arc<Inner>, mut sock: TcpStream) -> std::io::Result<()> {
    let mut buf = Vec::with_capacity(4096);
    let mut tmp = [0u8; 4096];
    let head_end = loop {
        let n = sock.read(&mut tmp).await?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(p) = find(&buf, b"\r\n\r\n") {
            break p + 4;
        }
        if buf.len() > 64 * 1024 {
            return Ok(());
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or("").split_whitespace();
    let method = first.next().unwrap_or("").to_string();
    let target = first.next().unwrap_or("/").to_string();
    let content_len = lines
        .filter_map(|l| l.split_once(':'))
        .find(|(k, _)| k.trim().eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.trim().parse::<usize>().ok())
        .unwrap_or(0)
        .min(1 << 20);
    while buf.len() < head_end + content_len {
        let n = sock.read(&mut tmp).await?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
    }
    let body_end = (head_end + content_len).min(buf.len());
    let body = String::from_utf8_lossy(&buf[head_end..body_end]).into_owned();
    let (path, query) = target.split_once('?').unwrap_or((target.as_str(), ""));
    // Requests from the browser extension carry its origin (used by the first-run checklist).
    let from_extension = head.split("\r\n").filter_map(|l| l.split_once(':')).any(|(k, v)| {
        k.trim().eq_ignore_ascii_case("origin")
            && (v.trim().starts_with("chrome-extension://") || v.trim().starts_with("moz-extension://"))
    });
    if from_extension {
        inner.extension_seen.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    let (status, payload): (&str, String) = match (method.as_str(), path) {
        ("OPTIONS", _) => ("204 No Content", String::new()),
        ("GET", "/") | ("GET", "/ping") => ("200 OK", format!(r#"{{"ok":true,"app":"byterush","version":"{}"}}"#, env!("CARGO_PKG_VERSION"))),
        ("GET", "/add") => {
            let mut urls = Vec::new();
            let mut name = None;
            for (k, v) in url::form_urlencoded::parse(query.as_bytes()) {
                match k.as_ref() {
                    "url" => urls.push(v.into_owned()),
                    "name" => name = Some(v.into_owned()),
                    _ => {}
                }
            }
            accept(&inner, urls, name, Headers::new(), None, Vec::new())
        }
        ("POST", "/add") => {
            let (urls, name, headers, checksum, checksums) = parse_body(&body);
            accept(&inner, urls, name, headers, checksum, checksums)
        }
        _ => ("404 Not Found", r#"{"ok":false,"error":"not found"}"#.into()),
    };

    let resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nAccess-Control-Allow-Origin: *\r\n\
         Access-Control-Allow-Methods: GET, POST, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type\r\n\
         Access-Control-Allow-Private-Network: true\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
        payload.len()
    );
    sock.write_all(resp.as_bytes()).await?;
    sock.shutdown().await
}

/// Header names a client may forward. Everything else is dropped.
const ALLOWED_HEADERS: [&str; 5] = ["cookie", "referer", "user-agent", "origin", "accept-language"];

fn parse_headers(v: &serde_json::Value) -> Headers {
    let mut out = Headers::new();
    if let Some(map) = v.get("headers").and_then(|h| h.as_object()) {
        for (k, val) in map {
            let key = k.trim().to_ascii_lowercase();
            if let Some(s) = val.as_str() {
                if ALLOWED_HEADERS.contains(&key.as_str()) && !s.is_empty() && !s.contains(['\r', '\n']) {
                    out.push((key, s.to_string()));
                }
            }
        }
    }
    // Convenience field used by simple clients.
    if let Some(r) = v.get("referrer").and_then(|r| r.as_str()) {
        if !r.is_empty() && !out.iter().any(|(k, _)| k == "referer") && !r.contains(['\r', '\n']) {
            out.push(("referer".into(), r.to_string()));
        }
    }
    out
}

/// A body's links, name, headers, one link's checksum, and several links' checksums.
type Body = (Vec<String>, Option<String>, Headers, Option<String>, Vec<(String, String)>);

fn parse_body(body: &str) -> Body {
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(body) {
        let mut urls = Vec::new();
        if let Some(u) = v.get("url").and_then(|u| u.as_str()) {
            urls.push(u.to_string());
        }
        if let Some(arr) = v.get("urls").and_then(|u| u.as_array()) {
            urls.extend(arr.iter().filter_map(|x| x.as_str().map(String::from)));
        }
        let name = v
            .get("name")
            .and_then(|n| n.as_str())
            .map(String::from)
            .filter(|n| !n.trim().is_empty());
        // A checksum only makes sense for one link; anything that isn't a hash is dropped.
        let checksum = v
            .get("checksum")
            .and_then(|c| c.as_str())
            .and_then(crate::util::parse_checksum)
            .filter(|_| urls.len() == 1);
        // Several links: each link's own checksum from the page, for links in this request only.
        let checksums = v
            .get("checksums")
            .and_then(|c| c.as_object())
            .map(|m| {
                m.iter()
                    .filter(|(u, _)| urls.contains(*u))
                    .filter_map(|(u, h)| Some((u.clone(), crate::util::parse_checksum(h.as_str()?)?)))
                    .collect()
            })
            .unwrap_or_default();
        return (urls, name, parse_headers(&v), checksum, checksums);
    }
    let urls = body
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();
    (urls, None, Headers::new(), None, Vec::new())
}

fn accept(
    inner: &Inner,
    urls: Vec<String>,
    name: Option<String>,
    headers: Headers,
    checksum: Option<String>,
    checksums: Vec<(String, String)>,
) -> (&'static str, String) {
    let urls: Vec<String> = urls
        .into_iter()
        .map(|u| u.trim().to_string())
        .filter(|u| u.starts_with("http://") || u.starts_with("https://") || crate::ftp::is_ftp(u))
        .collect();
    if urls.is_empty() {
        return ("400 Bad Request", r#"{"ok":false,"error":"no valid url"}"#.into());
    }
    let n = urls.len();
    let checksum = checksum.filter(|_| urls.len() == 1);
    let checksums = if urls.len() > 1 { checksums } else { Vec::new() };
    inner.push_event(Event::AddRequest { urls, name, headers, checksum, checksums });
    ("200 OK", format!(r#"{{"ok":true,"accepted":{n}}}"#))
}

#[cfg(test)]
mod tests {
    use super::parse_body;

    #[test]
    fn checksum_field() {
        let h = "a".repeat(64);
        let (urls, _, _, ck, _) = parse_body(&format!(r#"{{"urls":["https://x.org/a.zip"],"checksum":"{h}"}}"#));
        assert_eq!((urls.len(), ck.as_deref()), (1, Some(h.as_str())));
        // Not a hash, or more than one link: dropped.
        assert_eq!(parse_body(r#"{"urls":["https://x.org/a.zip"],"checksum":"nope"}"#).3, None);
        assert_eq!(parse_body(&format!(r#"{{"urls":["https://x.org/a","https://x.org/b"],"checksum":"{h}"}}"#)).3, None);
    }

    #[test]
    fn checksums_for_several_links() {
        let (a, b) = ("a".repeat(64), "b".repeat(40));
        let body = format!(
            r#"{{"urls":["https://x.org/a.zip","https://x.org/b.zip"],"checksums":{{"https://x.org/a.zip":"{a}","https://x.org/b.zip":"{b}","https://elsewhere.org/c.zip":"{a}","https://x.org/a.zip#bad":"zz"}}}}"#
        );
        let mut got = parse_body(&body).4;
        got.sort();
        assert_eq!(got, vec![("https://x.org/a.zip".to_string(), a), ("https://x.org/b.zip".to_string(), b)]);
    }
}
