//! Getting a page (FR-P01..P03, SR-P01..P03). One `curl` process per request: the gateway has no TLS stack of its own.
//! The host name is looked up here, every address it has is checked, and curl is told to use exactly the address that
//! was checked, so a name that answers differently the second time cannot reach the person's own network.

use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::pin::Pin;
use std::process::Stdio;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::io::AsyncReadExt;
use url::Url;

use crate::urls;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// What an earlier fetch returned, sent back so that the server can answer "not modified".
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Validators {
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Fetched {
    /// The address after redirects.
    pub url: Url,
    pub status: u16,
    pub content_type: String,
    pub body: Vec<u8>,
    pub validators: Validators,
}

#[derive(Debug, Clone, PartialEq)]
pub enum FetchError {
    /// The address is on this machine or a private network.
    Private(String),
    /// 404 or 410.
    Gone,
    /// The server refused: 401, 403, 429 after waiting, 5xx.
    Refused(u16),
    TooLarge,
    Redirects,
    BadAddress(String),
    Network(String),
}

impl std::fmt::Display for FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FetchError::Private(h) => write!(
                f,
                "{h} is an address on this computer or a private network, which is not read"
            ),
            FetchError::Gone => write!(f, "the page does not exist any more"),
            FetchError::Refused(401 | 403) => {
                write!(f, "the site does not let programs read this page")
            }
            FetchError::Refused(429) => write!(f, "the site asked to slow down; try again later"),
            FetchError::Refused(s) => write!(f, "the site answered with error {s}"),
            FetchError::TooLarge => write!(f, "the page is larger than the limit"),
            FetchError::Redirects => write!(f, "the address redirects too many times"),
            FetchError::BadAddress(m) | FetchError::Network(m) => write!(f, "{m}"),
        }
    }
}

pub trait Fetch: Send + Sync {
    /// Status 304 comes back as an `Ok` with an empty body. Every redirect target's address is checked here; whether the
    /// page it leads to is wanted and allowed by robots.txt is for the caller, which finds it in `Fetched::url`.
    fn get<'a>(
        &'a self,
        url: &'a Url,
        validators: &'a Validators,
        max_bytes: usize,
    ) -> BoxFuture<'a, Result<Fetched, FetchError>>;
}

#[derive(Debug, Clone)]
pub struct FetcherConfig {
    pub user_agent: String,
    pub timeout_s: u64,
    pub max_redirects: usize,
    /// Host names (not addresses) the person allowed although they are on a private network.
    pub allow_private: Vec<String>,
}

impl Default for FetcherConfig {
    fn default() -> Self {
        FetcherConfig {
            user_agent: "KnowledgePackReader/1.0".into(),
            timeout_s: 30,
            max_redirects: 5,
            allow_private: vec![],
        }
    }
}

pub struct CurlFetcher {
    cfg: FetcherConfig,
}

/// Whether an address is on the public internet.
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => v4_public(a),
        IpAddr::V6(a) => v6_public(a),
    }
}

fn v4_public(a: Ipv4Addr) -> bool {
    let [x, y, z, _] = a.octets();
    !(a.is_private()
        || a.is_loopback()
        || a.is_link_local()
        || a.is_multicast()
        || a.is_broadcast()
        || a.is_documentation()
        || x == 0
        || (x == 100 && (64..128).contains(&y)) // carrier-grade NAT
        || (x == 192 && y == 0 && z == 0)
        || (x == 192 && y == 88 && z == 99)
        || (x == 198 && (y == 18 || y == 19))
        || x >= 240)
}

fn v6_public(a: Ipv6Addr) -> bool {
    let s = a.segments();
    if let Some(v4) = a.to_ipv4_mapped() {
        return v4_public(v4);
    }
    let embedded =
        |hi: u16, lo: u16| Ipv4Addr::new((hi >> 8) as u8, hi as u8, (lo >> 8) as u8, lo as u8);
    // NAT64 and 6to4 carry an IPv4 address inside.
    if s[0] == 0x64 && s[1] == 0xff9b {
        return s[2..6] == [0, 0, 0, 0] && v4_public(embedded(s[6], s[7]));
    }
    if s[0] == 0x2002 {
        return v4_public(embedded(s[1], s[2]));
    }
    // Only global unicast is public; Teredo, ORCHID and documentation ranges are not.
    (s[0] & 0xe000) == 0x2000
        && !(s[0] == 0x2001 && (s[1] < 0x0200 || s[1] == 0x0db8))
        && !(s[0] == 0x3fff && s[1] < 0x1000)
}

impl CurlFetcher {
    pub fn new(cfg: FetcherConfig) -> CurlFetcher {
        CurlFetcher { cfg }
    }

    /// The address to connect to, checked (SR-P01).
    async fn address(&self, u: &Url) -> Result<IpAddr, FetchError> {
        let host = u.host_str().unwrap_or("").to_string();
        let port = u.port_or_known_default().unwrap_or(443);
        let allowed = self
            .cfg
            .allow_private
            .iter()
            .any(|h| h.eq_ignore_ascii_case(&host));
        let ips: Vec<IpAddr> = match u.host() {
            Some(url::Host::Ipv4(a)) => vec![a.into()],
            Some(url::Host::Ipv6(a)) => vec![a.into()],
            _ => tokio::time::timeout(
                Duration::from_secs(10),
                tokio::net::lookup_host((host.as_str(), port)),
            )
            .await
            .map_err(|_| FetchError::Network(format!("{host} could not be looked up in time")))?
            .map_err(|_| {
                FetchError::Network(format!(
                    "there is no site called {host}, or this computer is offline"
                ))
            })?
            .map(|a| a.ip())
            .collect(),
        };
        // One private address among public ones is enough to refuse: that is what a rebinding name looks like.
        if !allowed && ips.iter().any(|ip| !is_public(*ip)) {
            return Err(FetchError::Private(host));
        }
        ips.iter()
            .find(|ip| ip.is_ipv4())
            .or(ips.first())
            .copied()
            .ok_or_else(|| FetchError::Network(format!("there is no site called {host}")))
    }

    fn args(&self, u: &Url, ip: IpAddr, v: &Validators, max_bytes: usize) -> Vec<String> {
        let host = u.host_str().unwrap_or("");
        let port = u.port_or_known_default().unwrap_or(443);
        let pinned = match ip {
            IpAddr::V6(a) => format!("[{a}]"),
            IpAddr::V4(a) => a.to_string(),
        };
        let mut a: Vec<String> = [
            // `-q` must come first: no .curlrc, which could set a proxy, cookies or headers.
            "-q", "-g", "-sS", "--compressed", "--proto", "=http,https", "--noproxy", "*", "--connect-timeout", "10",
            "--max-time", &self.cfg.timeout_s.to_string(), "--max-filesize", &max_bytes.to_string(),
            "--resolve", &format!("{host}:{port}:{pinned}"), "-A", &self.cfg.user_agent,
            "-H", "Accept: text/html,application/xhtml+xml,application/pdf,text/markdown,text/plain;q=0.9,*/*;q=0.5",
            "-H", "Accept-Language: en,*;q=0.5", "-D", "-", "-o", "-",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let clean = |s: &str| s.chars().all(|c| (' '..='~').contains(&c)) && s.len() < 300;
        if let Some(e) = v.etag.as_deref().filter(|e| clean(e)) {
            a.extend(["-H".into(), format!("If-None-Match: {e}")]);
        }
        if let Some(m) = v.last_modified.as_deref().filter(|e| clean(e)) {
            a.extend(["-H".into(), format!("If-Modified-Since: {m}")]);
        }
        a.extend(["--".into(), u.to_string()]);
        a
    }

    /// One request, no redirect followed.
    async fn once(
        &self,
        u: &Url,
        v: &Validators,
        max_bytes: usize,
    ) -> Result<(Head, Vec<u8>), FetchError> {
        let ip = self.address(u).await?;
        let mut child = tokio::process::Command::new("curl")
            .args(self.args(u, ip, v, max_bytes))
            .env_remove("http_proxy")
            .env_remove("https_proxy")
            .env_remove("ALL_PROXY")
            .env_remove("all_proxy")
            .env_remove("HTTPS_PROXY")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| {
                FetchError::Network(if e.kind() == std::io::ErrorKind::NotFound {
                    "reading web pages needs the curl program, which was not found".into()
                } else {
                    format!("curl could not be started: {e}")
                })
            })?;
        let mut out = child.stdout.take().expect("piped");
        let mut errs = child.stderr.take().expect("piped");
        let limit = max_bytes + MAX_HEAD;
        let read = async {
            let mut buf = Vec::new();
            let mut piece = [0u8; 32 * 1024];
            loop {
                match out.read(&mut piece).await {
                    Ok(0) => return Ok(buf),
                    // `--max-filesize` counts compressed bytes and only when the size is known: this counts what arrives
                    // after decompression (SR-P03).
                    Ok(n) if buf.len() + n > limit => return Err(FetchError::TooLarge),
                    Ok(n) => buf.extend_from_slice(&piece[..n]),
                    Err(e) => return Err(FetchError::Network(e.to_string())),
                }
            }
        };
        let err_text = async {
            let mut s = Vec::new();
            let _ = (&mut errs).take(4096).read_to_end(&mut s).await;
            String::from_utf8_lossy(&s).into_owned()
        };
        let work = async { tokio::join!(read, err_text) };
        let (buf, why) = tokio::time::timeout(Duration::from_secs(self.cfg.timeout_s + 5), work)
            .await
            .map_err(|_| FetchError::Network("the site took too long to answer".into()))?;
        // Returning here drops the child, which ends curl.
        let buf = buf?;
        let status = child
            .wait()
            .await
            .map_err(|e| FetchError::Network(e.to_string()))?;
        if !status.success() {
            return Err(match status.code() {
                Some(63) => FetchError::TooLarge,
                Some(28) => FetchError::Network("the site took too long to answer".into()),
                Some(6 | 7) => FetchError::Network("the site could not be reached".into()),
                Some(35 | 51 | 58 | 60) => {
                    FetchError::Network("a secure connection to the site could not be made".into())
                }
                _ => FetchError::Network(format!(
                    "the page could not be fetched ({})",
                    why.trim().trim_start_matches("curl: ")
                )),
            });
        }
        split_head(&buf).ok_or_else(|| {
            FetchError::Network("the site sent something that is not a web page".into())
        })
    }
}

const MAX_HEAD: usize = 64 * 1024;

#[derive(Debug, Clone, Default)]
struct Head {
    status: u16,
    fields: Vec<(String, String)>,
}

impl Head {
    fn get(&self, k: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.as_str())
    }
}

/// Split curl's `-D - -o -` output: the headers of the last answer (interim 1xx answers come before it), then the body.
fn split_head(buf: &[u8]) -> Option<(Head, Vec<u8>)> {
    let mut rest = buf;
    loop {
        if !rest.starts_with(b"HTTP/") {
            return None;
        }
        let end = rest
            .windows(4)
            .take(MAX_HEAD)
            .position(|w| w == b"\r\n\r\n")?;
        let text = String::from_utf8_lossy(&rest[..end]).into_owned();
        rest = &rest[end + 4..];
        let mut lines = text.split("\r\n");
        let status: u16 = lines.next()?.split(' ').nth(1)?.parse().ok()?;
        if (100..200).contains(&status) {
            continue;
        }
        let fields = lines
            .filter_map(|l| {
                l.split_once(':')
                    .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
            })
            .collect();
        return Some((Head { status, fields }, rest.to_vec()));
    }
}

impl Fetch for CurlFetcher {
    fn get<'a>(
        &'a self,
        url: &'a Url,
        v: &'a Validators,
        max_bytes: usize,
    ) -> BoxFuture<'a, Result<Fetched, FetchError>> {
        Box::pin(async move {
            let mut u = url.clone();
            let mut waits = 0;
            let mut hops = 0;
            loop {
                urls::check(&u).map_err(FetchError::BadAddress)?;
                let (h, body) = self.once(&u, v, max_bytes).await?;
                match h.status {
                    301 | 302 | 303 | 307 | 308 => {
                        hops += 1;
                        if hops > self.cfg.max_redirects {
                            return Err(FetchError::Redirects);
                        }
                        let to = h.get("location").and_then(|l| u.join(l).ok());
                        u = to.ok_or_else(|| {
                            FetchError::Network("the site redirects to nowhere".into())
                        })?;
                    }
                    200..=299 | 304 => {
                        return Ok(Fetched {
                            status: h.status,
                            content_type: h.get("content-type").unwrap_or("").to_string(),
                            validators: Validators {
                                etag: h.get("etag").map(str::to_string),
                                last_modified: h.get("last-modified").map(str::to_string),
                            },
                            body,
                            url: u,
                        })
                    }
                    404 | 410 => return Err(FetchError::Gone),
                    429 | 503 if waits < 2 => {
                        waits += 1;
                        let s = h
                            .get("retry-after")
                            .and_then(|s| s.parse::<u64>().ok())
                            .unwrap_or(5 * waits);
                        if s > 60 {
                            return Err(FetchError::Refused(h.status));
                        }
                        tokio::time::sleep(Duration::from_secs(s)).await;
                    }
                    s => return Err(FetchError::Refused(s)),
                }
            }
        })
    }
}

/// Body bytes as text: a byte-order mark, then the charset of the header, then of the page's first kilobytes, then
/// UTF-8 if it is valid, then Windows-1252, which is what browsers assume.
pub fn decode(body: &[u8], content_type: &str) -> String {
    let named = |s: &str| {
        let low = s.to_ascii_lowercase();
        let i = low.find("charset=")? + 8;
        let v: String = low[i..]
            .trim_start_matches(['"', '\''])
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || "-_:".contains(*c))
            .collect();
        encoding_rs::Encoding::for_label(v.as_bytes())
    };
    let enc = encoding_rs::Encoding::for_bom(body)
        .map(|x| x.0)
        .or_else(|| named(content_type))
        .or_else(|| named(&String::from_utf8_lossy(&body[..body.len().min(4096)])))
        .unwrap_or_else(|| {
            if std::str::from_utf8(body).is_ok() {
                encoding_rs::UTF_8
            } else {
                encoding_rs::WINDOWS_1252
            }
        });
    enc.decode(body).0.into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_addresses_in_every_spelling() {
        for a in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "224.0.0.1",
            "255.255.255.255",
            "198.18.0.1",
            "::1",
            "::",
            "fe80::1",
            "fc00::1",
            "fd12::1",
            "ff02::1",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
            "64:ff9b::7f00:1",
            "2002:7f00:1::",
            "2001:db8::1",
            "2001::1",
            "::127.0.0.1",
        ] {
            assert!(!is_public(a.parse().unwrap()), "{a}");
        }
        for a in [
            "8.8.8.8",
            "208.80.154.224",
            "2620:0:861:ed1a::1",
            "2a00:1450:4001:82a::200e",
            "64:ff9b::808:808",
            "100.128.0.1",
        ] {
            assert!(is_public(a.parse().unwrap()), "{a}");
        }
    }

    #[test]
    fn number_spellings_of_loopback_are_seen() {
        // The URL parser turns these into 127.0.0.1, so the check above meets them.
        for s in [
            "http://2130706433/",
            "http://0x7f.1/",
            "http://0177.0.0.1/",
            "http://127.1/",
        ] {
            let u = Url::parse(s).unwrap();
            assert_eq!(u.host_str(), Some("127.0.0.1"), "{s}");
        }
    }

    #[tokio::test]
    async fn names_and_addresses_of_this_machine_are_refused() {
        let f = CurlFetcher::new(FetcherConfig::default());
        for s in [
            "http://127.0.0.1:8080/v1/kb",
            "http://localhost/",
            "http://[::1]/",
            "http://[::ffff:7f00:1]/",
            "http://169.254.169.254/latest/",
        ] {
            let r = f
                .get(&Url::parse(s).unwrap(), &Validators::default(), 1000)
                .await;
            assert!(matches!(r, Err(FetchError::Private(_))), "{s}: {r:?}");
        }
    }

    #[test]
    fn the_address_is_pinned_and_settings_files_are_ignored() {
        let f = CurlFetcher::new(FetcherConfig::default());
        let v = Validators {
            etag: Some("\"a\"".into()),
            last_modified: Some("x\r\nEvil: 1".into()),
        };
        let a = f.args(
            &Url::parse("https://a.org/x").unwrap(),
            "93.184.216.34".parse().unwrap(),
            &v,
            9,
        );
        assert_eq!(a[0], "-q");
        assert!(a.contains(&"a.org:443:93.184.216.34".to_string()));
        assert!(a.contains(&"If-None-Match: \"a\"".to_string()));
        assert!(!a.iter().any(|x| x.contains("Evil") || x == "-L"));
        assert_eq!(a[a.len() - 2], "--");
    }

    #[test]
    fn heads_and_charsets() {
        let (h, b) = split_head(b"HTTP/1.1 103 Early Hints\r\nA: b\r\n\r\nHTTP/2 200 \r\nContent-Type: text/html\r\n\r\nhi\r\n\r\nx").unwrap();
        assert_eq!(
            (h.status, h.get("content-type"), b.as_slice()),
            (200, Some("text/html"), &b"hi\r\n\r\nx"[..])
        );
        assert!(split_head(b"junk").is_none());
        assert_eq!(decode(b"caf\xe9", "text/html; charset=ISO-8859-1"), "café");
        assert_eq!(
            decode(b"<meta charset=\"windows-1251\">\xcf", "text/html"),
            "<meta charset=\"windows-1251\">П"
        );
        assert_eq!(decode("é".as_bytes(), ""), "é");
        assert_eq!(decode(b"\x93a\x94", ""), "\u{201c}a\u{201d}");
    }
}
