//! A small blocking HTTP layer over ureq. Every call here runs on a worker
//! thread (see `crate::task`), never on the GTK main thread.

use std::sync::LazyLock;
use std::time::Duration;

pub const WEB_UA: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 \
    (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36";

static AGENT: LazyLock<ureq::Agent> = LazyLock::new(|| {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .user_agent(WEB_UA)
        // The system OpenSSL: rustls would pull in aws-lc, heavy to build here.
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .provider(ureq::tls::TlsProvider::NativeTls)
                .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                .build(),
        )
        .build()
        .into()
});

pub type Result<T> = std::result::Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// POSTs a JSON body and returns the parsed JSON reply.
pub fn post_json(url: &str, headers: &[(&str, &str)], body: &serde_json::Value) -> Result<serde_json::Value> {
    let mut req = AGENT.post(url).header("Content-Type", "application/json");
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let mut resp = req.send(body.to_string()).map_err(err)?;
    let text = resp
        .body_mut()
        .with_config()
        .limit(32 * 1024 * 1024)
        .read_to_string()
        .map_err(err)?;
    serde_json::from_str(&text).map_err(err)
}

/// GETs a URL and parses the reply as JSON. A 404 comes back as `Ok(None)`.
pub fn get_json(url: &str, headers: &[(&str, &str)]) -> Result<Option<serde_json::Value>> {
    let mut req = AGENT.get(url);
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    match req.call() {
        Ok(mut resp) => {
            let text = resp.body_mut().read_to_string().map_err(err)?;
            serde_json::from_str(&text).map(Some).map_err(err)
        }
        Err(ureq::Error::StatusCode(404)) => Ok(None),
        Err(e) => Err(err(e)),
    }
}

/// GETs raw bytes (artwork).
pub fn get_bytes(url: &str) -> Result<Vec<u8>> {
    let mut resp = AGENT.get(url).call().map_err(err)?;
    resp.body_mut()
        .with_config()
        .limit(16 * 1024 * 1024)
        .read_to_vec()
        .map_err(err)
}

/// Percent-encodes a query component.
pub fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}
