//! Downloading over FTP: just what a download manager needs (log in, size, resume, fetch from
//! an offset), on tokio sockets so it pauses and times out like the HTTP connections do.
//! Passive mode only (EPSV, then PASV); the data connection goes to the control connection's
//! own address, never to an address the server names. Plain FTP: no TLS.

use anyhow::{anyhow, bail, Context as _, Result};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::TcpStream;

const TIMEOUT: Duration = Duration::from_secs(20);

/// The server refused another connection (421, or "too many" users/connections): the
/// scheduler treats it like HTTP 429 and carries on with fewer connections.
#[derive(Debug)]
pub struct TooMany(pub String);

impl std::fmt::Display for TooMany {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "FTP server refused another connection ({})", self.0)
    }
}
impl std::error::Error for TooMany {}

/// An `ftp://[user[:password]@]host[:port]/path` link.
#[derive(Clone, Debug, PartialEq)]
pub struct FtpUrl {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub pass: String,
    pub path: String,
}

pub fn is_ftp(url: &str) -> bool {
    url.get(..6).is_some_and(|s| s.eq_ignore_ascii_case("ftp://"))
}

pub fn parse(url: &str) -> Result<FtpUrl> {
    let u = url::Url::parse(url).context("not a valid FTP link")?;
    if u.scheme() != "ftp" {
        bail!("not an FTP link");
    }
    let dec = |s: &str| percent_encoding::percent_decode_str(s).decode_utf8_lossy().to_string();
    let host = u.host_str().ok_or_else(|| anyhow!("the FTP link has no server"))?.to_string();
    let path = dec(u.path());
    if path.is_empty() || path.ends_with('/') {
        bail!("the FTP link points to a folder, not a file");
    }
    let user = if u.username().is_empty() { "anonymous".to_string() } else { dec(u.username()) };
    let pass = u.password().map(dec).unwrap_or_else(|| if user == "anonymous" { "byterush@".into() } else { String::new() });
    Ok(FtpUrl { host, port: u.port().unwrap_or(21), user, pass, path })
}

/// A logged-in control connection.
pub struct Control {
    reader: BufReader<OwnedReadHalf>,
    writer: OwnedWriteHalf,
    peer: std::net::IpAddr,
}

impl Control {
    /// Reads one reply (multi-line ones too): (code, text).
    async fn reply(&mut self) -> Result<(u16, String)> {
        let mut line = String::new();
        let mut text = String::new();
        let mut code: Option<(u16, String)> = None;
        loop {
            line.clear();
            let n = tokio::time::timeout(TIMEOUT, self.reader.read_line(&mut line))
                .await
                .map_err(|_| anyhow!("timed out waiting for the FTP server"))?
                .context("connection lost")?;
            if n == 0 {
                bail!("connection closed early");
            }
            let l = line.trim_end();
            text.push_str(l);
            text.push('\n');
            match &code {
                None if l.len() >= 4 && l.as_bytes()[..3].iter().all(u8::is_ascii_digit) => {
                    let c: u16 = l[..3].parse().unwrap_or(0);
                    if l.as_bytes()[3] == b'-' {
                        code = Some((c, l[..3].to_string()));
                    } else {
                        return Ok((c, text.trim_end().to_string()));
                    }
                }
                None if l.len() == 3 && l.as_bytes().iter().all(u8::is_ascii_digit) => return Ok((l.parse().unwrap_or(0), text)),
                // The last line of a multi-line reply starts with the same code and a space.
                Some((c, prefix)) if l.starts_with(&format!("{prefix} ")) || l == prefix => return Ok((*c, text.trim_end().to_string())),
                _ => {}
            }
        }
    }

    async fn cmd(&mut self, line: &str) -> Result<(u16, String)> {
        tokio::time::timeout(TIMEOUT, self.writer.write_all(format!("{line}\r\n").as_bytes()))
            .await
            .map_err(|_| anyhow!("timed out talking to the FTP server"))?
            .context("connection lost")?;
        self.reply().await
    }

    /// Sends `line` and expects a reply in `ok`; otherwise an error naming the reply.
    async fn expect(&mut self, line: &str, ok: &[u16]) -> Result<String> {
        let (code, text) = self.cmd(line).await?;
        if ok.contains(&code) {
            return Ok(text);
        }
        Err(refusal(code, &text))
    }
}

/// An error for an unexpected reply; connection limits become `TooMany`.
fn refusal(code: u16, text: &str) -> anyhow::Error {
    let last = text.lines().last().unwrap_or("").trim().to_string();
    if code == 421 || last.to_lowercase().contains("too many") {
        return TooMany(last).into();
    }
    anyhow!("FTP server replied {last}")
}

/// Connects and logs in, in binary mode.
pub async fn connect(u: &FtpUrl) -> Result<Control> {
    let stream = tokio::time::timeout(TIMEOUT, TcpStream::connect((u.host.as_str(), u.port)))
        .await
        .map_err(|_| anyhow!("connection failed: timed out"))?
        .context("connection failed")?;
    let peer = stream.peer_addr().context("connection failed")?.ip();
    let (r, w) = stream.into_split();
    let mut c = Control { reader: BufReader::new(r), writer: w, peer };
    let (code, text) = c.reply().await?;
    if code != 220 {
        return Err(refusal(code, &text));
    }
    let (code, text) = c.cmd(&format!("USER {}", u.user)).await?;
    match code {
        230 => {}
        331 | 332 => {
            c.expect(&format!("PASS {}", u.pass), &[230, 202]).await?;
        }
        _ => return Err(refusal(code, &text)),
    }
    c.expect("TYPE I", &[200]).await?;
    Ok(c)
}

/// Size, and whether it can resume (REST), of the file at `u`.
pub async fn probe(u: &FtpUrl) -> Result<(Option<u64>, bool)> {
    let mut c = connect(u).await?;
    let size = match c.cmd(&format!("SIZE {}", u.path)).await? {
        (213, text) => text.lines().last().and_then(|l| l.get(4..)).and_then(|s| s.trim().parse().ok()),
        (550, text) => return Err(anyhow!("FTP server replied {}", text.lines().last().unwrap_or("").trim())),
        _ => None,
    };
    let resumable = size.is_some() && matches!(c.cmd("REST 0").await?.0, 350);
    let _ = c.cmd("QUIT").await;
    Ok((size, resumable))
}

/// Opens the file at `u` from byte `offset`: the control connection (keep it until done) and
/// the data stream.
pub async fn open_at(u: &FtpUrl, offset: u64) -> Result<(Control, TcpStream)> {
    let mut c = connect(u).await?;
    if offset > 0 {
        c.expect(&format!("REST {offset}"), &[350]).await?;
    }
    let port = passive_port(&mut c).await?;
    let data = tokio::time::timeout(TIMEOUT, TcpStream::connect((c.peer, port)))
        .await
        .map_err(|_| anyhow!("connection failed: timed out"))?
        .context("connection failed")?;
    c.expect(&format!("RETR {}", u.path), &[125, 150]).await?;
    Ok((c, data))
}

/// The data port from EPSV ("(|||port|)"), or PASV ("(h1,h2,h3,h4,p1,p2)"), whose address is
/// ignored in favour of the control connection's.
async fn passive_port(c: &mut Control) -> Result<u16> {
    let (code, text) = c.cmd("EPSV").await?;
    if code == 229 {
        if let Some(p) = text.split('|').filter_map(|s| s.trim().parse::<u16>().ok()).next() {
            return Ok(p);
        }
    }
    let text = c.expect("PASV", &[227]).await?;
    let inner = text.split('(').nth(1).and_then(|s| s.split(')').next()).unwrap_or("");
    let nums: Vec<u16> = inner.split(',').filter_map(|s| s.trim().parse().ok()).collect();
    match nums.as_slice() {
        [_, _, _, _, p1, p2] => Ok(p1 * 256 + p2),
        _ => bail!("FTP server sent an unreadable passive-mode reply"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links() {
        let u = parse("ftp://ftp.example.org/pub/linux/file%20one.iso").unwrap();
        assert_eq!((u.host.as_str(), u.port, u.user.as_str(), u.path.as_str()), ("ftp.example.org", 21, "anonymous", "/pub/linux/file one.iso"));
        let u = parse("ftp://me:p%40ss@10.0.0.2:2121/a.bin").unwrap();
        assert_eq!((u.port, u.user.as_str(), u.pass.as_str()), (2121, "me", "p@ss"));
        assert!(parse("ftp://host/folder/").is_err());
        assert!(is_ftp("FTP://x/y") && !is_ftp("https://x/y"));
    }
}
