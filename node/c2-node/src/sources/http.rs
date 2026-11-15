//! A small HTTP/1.1 client for fetching sources: one connection per fetch, TLS from the web's roots, redirects
//! followed, the answer capped in size and time. Sources are fetched every few minutes at most, so a kept
//! connection would buy nothing.
#![cfg_attr(not(feature = "fetch"), allow(unused_imports, dead_code))]

use std::sync::{Arc, OnceLock};
use std::time::Duration;

#[cfg(feature = "fetch")]
use bytes::Bytes;
#[cfg(feature = "fetch")]
use http_body_util::{BodyExt, Full, Limited};
#[cfg(feature = "fetch")]
use hyper::client::conn::http1;
#[cfg(feature = "fetch")]
use hyper::header::{ACCEPT, CONTENT_TYPE, HOST, LOCATION, RANGE, USER_AGENT};
#[cfg(feature = "fetch")]
use hyper::{Method, Uri};
#[cfg(feature = "fetch")]
use hyper_util::rt::TokioIo;
#[cfg(feature = "fetch")]
use tokio::io::{AsyncRead, AsyncWrite};
#[cfg(feature = "fetch")]
use tokio::net::TcpStream;

/// What we say we are. Overpass and others refuse a request without one.
pub const AGENT: &str = concat!(
    "c2-node/",
    env!("CARGO_PKG_VERSION"),
    " (gateway data sources)"
);
#[cfg(feature = "fetch")]
const MAX_REDIRECTS: usize = 4;

#[cfg(feature = "fetch")]
fn tls() -> tokio_rustls::TlsConnector {
    static TLS: OnceLock<tokio_rustls::TlsConnector> = OnceLock::new();
    TLS.get_or_init(|| {
        let roots = rustls::RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.into(),
        };
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let mut config = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("ring supports the default versions")
            .with_root_certificates(roots)
            .with_no_client_auth();
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        tokio_rustls::TlsConnector::from(Arc::new(config))
    })
    .clone()
}

#[cfg(feature = "fetch")]
/// A request: GET with no body, or POST with a form body (Overpass).
pub struct Request<'a> {
    pub url: &'a str,
    pub form: Option<String>,
    pub timeout: Duration,
    /// The most bytes taken; a larger answer is refused, not cut short.
    pub max_bytes: usize,
    /// Only these bytes of it, first to last inclusive (a GRIB field out of a model's file).
    pub range: Option<(u64, u64)>,
}

/// Set by `--no-internet` (CRITICAL_DATA_PLAN.md step 5): every outside fetch is refused, so a cut is tested at will.
static NO_INTERNET: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// What a fetch says when the node was started with `--no-internet`.
pub const NO_INTERNET_WHY: &str = "No internet: this node was started with --no-internet";

/// Refuses every outside fetch from now on, or allows them again.
pub fn set_no_internet(on: bool) {
    NO_INTERNET.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub fn no_internet() -> bool {
    NO_INTERNET.load(std::sync::atomic::Ordering::Relaxed)
}

/// The last outside fetch's outcome (MESH_DATA_PLAN.md step 4): 0 none yet, 1 a server answered, 2 none did.
static REACHED: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

#[cfg_attr(not(feature = "fetch"), allow(dead_code))]
fn reached(answered: bool) {
    REACHED.store(if answered { 1 } else { 2 }, std::sync::atomic::Ordering::Relaxed);
}

/// Whether this node reaches the internet, from its own fetches: cut by `--no-internet`, up when a server last
/// answered at all (any status), down when none did, unknown when it never reached out.
/// Unknown again, until a fetch answers or fails: a standby taking a source over hasn't shown yet that it can fetch
/// (MESH_DATA_PLAN.md step 6), so it extends no lease until it has.
pub fn unknown() {
    REACHED.store(0, std::sync::atomic::Ordering::Relaxed);
}

pub fn internet() -> crate::pb::NodeInternet {
    internet_of(no_internet(), REACHED.load(std::sync::atomic::Ordering::Relaxed))
}

fn internet_of(no_internet: bool, reached: u8) -> crate::pb::NodeInternet {
    use crate::pb::NodeInternet;
    match (no_internet, reached) {
        (true, _) => NodeInternet::Cut,
        (_, 1) => NodeInternet::Up,
        (_, 2) => NodeInternet::Down,
        _ => NodeInternet::Unspecified,
    }
}

#[cfg(feature = "fetch")]
/// Fetches `req.url`, following redirects, and returns the body of a 2xx answer.
pub async fn fetch(req: &Request<'_>) -> Result<Bytes, String> {
    if no_internet() {
        return Err(NO_INTERNET_WHY.into());
    }
    let mut url = req.url.to_string();
    for _ in 0..=MAX_REDIRECTS {
        let fut = once(&url, req);
        let answer = tokio::time::timeout(req.timeout, fut).await.map_err(|_| {
            reached(false);
            format!("no answer within {} s", req.timeout.as_secs())
        })??;
        match answer {
            Answer::Body(b) => return Ok(b),
            Answer::Redirect(to) => url = to,
        }
    }
    Err("too many redirects".into())
}

#[cfg(feature = "fetch")]
enum Answer {
    Body(Bytes),
    Redirect(String),
}

#[cfg(feature = "fetch")]
async fn once(url: &str, req: &Request<'_>) -> Result<Answer, String> {
    let uri: Uri = url.parse().map_err(|e| format!("bad url: {e}"))?;
    let secure = match uri.scheme_str() {
        Some("https") => true,
        Some("http") => false,
        _ => return Err("the url must start with http:// or https://".into()),
    };
    let host = uri.host().ok_or("the url has no host")?.to_string();
    let port = uri.port_u16().unwrap_or(if secure { 443 } else { 80 });
    let tcp = TcpStream::connect((host.as_str(), port)).await.map_err(|e| {
        reached(false);
        format!("can't reach {host}: {e}")
    })?;
    let _ = tcp.set_nodelay(true);
    let path = uri.path_and_query().map_or("/", |p| p.as_str()).to_string();
    let authority = uri.authority().map_or(host.clone(), |a| a.to_string());
    if secure {
        let name =
            rustls::pki_types::ServerName::try_from(host.clone()).map_err(|e| e.to_string())?;
        let io = tls()
            .connect(name, tcp)
            .await
            .map_err(|e| format!("TLS with {host}: {e}"))?;
        send(io, &authority, &path, url, req).await
    } else {
        send(tcp, &authority, &path, url, req).await
    }
}

#[cfg(feature = "fetch")]
async fn send<T>(
    io: T,
    authority: &str,
    path: &str,
    url: &str,
    req: &Request<'_>,
) -> Result<Answer, String>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (mut sender, conn) = http1::handshake(TokioIo::new(io))
        .await
        .map_err(|e| e.to_string())?;
    tokio::spawn(async move {
        let _ = conn.await;
    });
    let mut builder = hyper::Request::builder()
        .uri(path)
        .header(HOST, authority)
        .header(USER_AGENT, AGENT)
        .header(ACCEPT, "*/*");
    if let Some((first, last)) = req.range {
        builder = builder.header(RANGE, format!("bytes={first}-{last}"));
    }
    let request = match &req.form {
        None => builder.method(Method::GET).body(Full::new(Bytes::new())),
        Some(form) => builder
            .method(Method::POST)
            .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(Full::new(Bytes::from(form.clone()))),
    }
    .map_err(|e| e.to_string())?;
    let response = sender
        .send_request(request)
        .await
        .map_err(|e| e.to_string())?;
    let status = response.status();
    // A server answered: the internet is up, whatever it said.
    reached(true);
    if status.is_redirection() {
        let to = response
            .headers()
            .get(LOCATION)
            .and_then(|v| v.to_str().ok())
            .ok_or_else(|| format!("{status} with nowhere to go"))?;
        return Ok(Answer::Redirect(join(url, to)));
    }
    if !status.is_success() {
        return Err(format!("{status}"));
    }
    if req.range.is_some() && status != hyper::StatusCode::PARTIAL_CONTENT {
        return Err(format!("{status}: the server ignored the byte range"));
    }
    let body = Limited::new(response.into_body(), req.max_bytes)
        .collect()
        .await
        .map_err(
            |e| match e.downcast_ref::<http_body_util::LengthLimitError>() {
                Some(_) => format!("larger than {} MB", req.max_bytes / 1_000_000),
                None => format!("the answer was cut off: {e}"),
            },
        )?;
    Ok(Answer::Body(body.to_bytes()))
}

#[cfg(feature = "fetch")]
/// Where a redirect goes: `to` as given if absolute, else on `from`'s host.
fn join(from: &str, to: &str) -> String {
    if to.starts_with("http://") || to.starts_with("https://") {
        return to.to_string();
    }
    let origin_end = from
        .find("://")
        .and_then(|i| from[i + 3..].find('/').map(|j| i + 3 + j))
        .unwrap_or(from.len());
    format!("{}/{}", &from[..origin_end], to.trim_start_matches('/'))
}

#[cfg(feature = "fetch")]
/// `s` as it goes in a URL's query or a form.
pub fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(all(test, feature = "fetch"))]
mod tests {
    use super::*;

    #[test]
    fn the_internet_is_cut_by_the_flag_else_as_the_last_fetch_found_it() {
        use crate::pb::NodeInternet;
        assert_eq!(internet_of(false, 0), NodeInternet::Unspecified);
        assert_eq!(internet_of(false, 1), NodeInternet::Up);
        assert_eq!(internet_of(false, 2), NodeInternet::Down);
        assert_eq!(internet_of(true, 1), NodeInternet::Cut);
    }

    #[test]
    fn a_relative_redirect_stays_on_the_host() {
        assert_eq!(join("https://a.org/x/y?z", "/b"), "https://a.org/b");
        assert_eq!(join("https://a.org", "b"), "https://a.org/b");
        assert_eq!(
            join("https://a.org/x", "https://c.org/d"),
            "https://c.org/d"
        );
    }

    #[test]
    fn encoding_keeps_only_the_safe_characters() {
        assert_eq!(encode("a b[c]=1;"), "a%20b%5Bc%5D%3D1%3B");
    }
}
