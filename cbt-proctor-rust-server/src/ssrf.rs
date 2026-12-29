use reqwest::redirect::Policy;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;
use url::Url;

pub const MAX_FETCH_BYTES: usize = 2 * 1024 * 1024; // 2 MB
pub const FETCH_TIMEOUT_SECS: u64 = 5;

#[derive(Debug, Clone)]
pub struct ValidatedTarget {
    pub url: Url,
    pub host: String,
    #[allow(dead_code)]
    pub port: u16,
    pub addr: SocketAddr,
}

pub fn load_lms_allowlist() -> Vec<String> {
    std::env::var("LMS_ALLOWLIST")
        .unwrap_or_default()
        .split(',')
        .map(|s| s.trim().trim_start_matches('.').to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

pub fn is_blocked_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_blocked_ipv4(v4),
        IpAddr::V6(v6) => is_blocked_ipv6(v6),
    }
}

fn is_blocked_ipv4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 10                                   // 10.0.0.0/8
        || (o[0] == 172 && (16..=31).contains(&o[1])) // 172.16.0.0/12
        || (o[0] == 192 && o[1] == 168)          // 192.168.0.0/16
        || o[0] == 127                           // 127.0.0.0/8 loopback
        || (o[0] == 169 && o[1] == 254)          // 169.254.0.0/16 link-local / cloud metadata
        || o[0] == 0                             // 0.0.0.0/8
        || ip.is_multicast()
        || ip.is_broadcast()
}

fn is_blocked_ipv6(ip: Ipv6Addr) -> bool {
    if let Some(mapped) = ip.to_ipv4_mapped() {
        return is_blocked_ipv4(mapped);
    }
    let seg = ip.segments();
    ip.is_loopback()                             // ::1
        || ip.is_unspecified()                   // ::
        || (seg[0] & 0xfe00) == 0xfc00           // fc00::/7 unique local
        || (seg[0] & 0xffc0) == 0xfe80           // fe80::/10 link-local
        || ip.is_multicast()
}

pub fn host_in_allowlist(host: &str, allowlist: &[String]) -> bool {
    let h = host.trim().trim_end_matches('.').to_ascii_lowercase();
    if h.is_empty() || allowlist.is_empty() {
        return false;
    }
    allowlist.iter().any(|allowed| {
        let a = allowed.trim().trim_start_matches('.').to_ascii_lowercase();
        !a.is_empty() && (h == a || h.ends_with(&format!(".{a}")))
    })
}

/// Validates scheme (`https`), allowlist, literal IP restrictions, and DNS resolution.
pub async fn validate_outbound_url(
    raw_url: &str,
    allowlist: &[String],
) -> Result<ValidatedTarget, String> {
    let parsed = Url::parse(raw_url.trim()).map_err(|e| format!("URL tidak valid: {e}"))?;

    if parsed.scheme() != "https" {
        return Err("Hanya protokol https:// yang diizinkan.".to_string());
    }
    let Some(host_raw) = parsed.host_str() else {
        return Err("URL tidak memiliki host yang valid.".to_string());
    };
    let host = host_raw.trim_matches(['[', ']']).to_ascii_lowercase();
    let port = parsed.port_or_known_default().unwrap_or(443);

    // Reject literal private/loopback/metadata IPs immediately before checking allowlist
    if let Ok(ip) = host.parse::<IpAddr>() {
        if is_blocked_ip(ip) {
            return Err(format!("IP tujuan {ip} diblokir oleh SSRF guard."));
        }
    }

    if !host_in_allowlist(&host, allowlist) {
        return Err(format!(
            "Host '{host}' tidak terdaftar dalam LMS_ALLOWLIST."
        ));
    }

    // Resolve DNS and reject if ANY resolved address is private/loopback/link-local
    let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), port))
        .await
        .map_err(|e| format!("Resolusi DNS gagal untuk '{host}': {e}"))?
        .collect();
    if addrs.is_empty() {
        return Err(format!("Tidak ada alamat IP untuk host '{host}'."));
    }
    for addr in &addrs {
        if is_blocked_ip(addr.ip()) {
            return Err(format!(
                "Host '{host}' mengarah ke IP terlarang ({}).",
                addr.ip()
            ));
        }
    }

    Ok(ValidatedTarget {
        url: parsed,
        host,
        port,
        addr: addrs[0],
    })
}

/// Performs an SSRF-hardened HTTPS GET (no redirects, 5s timeout, 2MB cap, DNS pinned).
pub async fn safe_fetch(
    raw_url: &str,
    allowlist: &[String],
    api_key: Option<&str>,
) -> Result<(u16, Vec<u8>), (bool, String)> {
    let target = validate_outbound_url(raw_url, allowlist)
        .await
        .map_err(|e| (true, e))?;

    let client = reqwest::Client::builder()
        .redirect(Policy::none())
        .timeout(Duration::from_secs(FETCH_TIMEOUT_SECS))
        .resolve(&target.host, target.addr)
        .build()
        .map_err(|e| (false, format!("HTTP client init failed: {e}")))?;

    let mut req = client
        .get(target.url.clone())
        .header("Accept", "application/json");
    if let Some(key) = api_key.map(|s| s.trim()).filter(|s| !s.is_empty()) {
        req = req
            .header("X-API-Key", key)
            .header("Authorization", format!("Bearer {key}"));
    }

    let mut resp = req
        .send()
        .await
        .map_err(|e| (false, format!("Gagal mengambil data LMS: {e}")))?;
    let status = resp.status().as_u16();
    if (300..400).contains(&status) {
        return Err((true, "Redirect diblokir oleh SSRF guard.".to_string()));
    }
    if let Some(cl) = resp.content_length() {
        if cl as usize > MAX_FETCH_BYTES {
            return Err((
                false,
                "Respons LMS melebihi batas maksimum 2 MB.".to_string(),
            ));
        }
    }
    let mut buf = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| (false, format!("Gagal membaca respons LMS: {e}")))?
    {
        if buf.len() + chunk.len() > MAX_FETCH_BYTES {
            return Err((
                false,
                "Respons LMS melebihi batas maksimum 2 MB.".to_string(),
            ));
        }
        buf.extend_from_slice(&chunk);
    }
    Ok((status, buf))
}

/// Checks URL syntax + scheme + literal IP + allowlist synchronously (for fast config validation).
#[cfg(test)]
pub fn validate_url_static(raw_url: &str, allowlist: &[String]) -> Result<(), String> {
    let parsed = Url::parse(raw_url.trim()).map_err(|e| format!("URL tidak valid: {e}"))?;
    if parsed.scheme() != "https" {
        return Err("Hanya protokol https:// yang diizinkan.".to_string());
    }
    let Some(host_raw) = parsed.host_str() else {
        return Err("URL tidak memiliki host yang valid.".to_string());
    };
    let host = host_raw.trim_matches(['[', ']']).to_ascii_lowercase();
    if let Ok(ip) = host.parse::<IpAddr>() {
        if is_blocked_ip(ip) {
            return Err(format!("IP tujuan {ip} diblokir oleh SSRF guard."));
        }
    }
    if !host_in_allowlist(&host, allowlist) {
        return Err(format!(
            "Host '{host}' tidak terdaftar dalam LMS_ALLOWLIST."
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allowlist() -> Vec<String> {
        vec!["lms.sman1.sch.id".to_string(), "sch.id".to_string()]
    }

    #[tokio::test]
    async fn sec04_blocks_metadata_169_254() {
        assert!(
            validate_outbound_url("https://169.254.169.254/latest/meta-data/", &allowlist())
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn sec05_blocks_loopback_127_and_ipv6() {
        assert!(validate_outbound_url("https://127.0.0.1/api", &allowlist())
            .await
            .is_err());
        assert!(validate_outbound_url("https://[::1]/api", &allowlist())
            .await
            .is_err());
        assert!(
            validate_outbound_url("https://[::ffff:127.0.0.1]/api", &allowlist())
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn sec06_blocks_private_rfc1918() {
        for url in [
            "https://10.0.0.5/api",
            "https://172.16.0.1/api",
            "https://192.168.1.10/api",
            "https://0.0.0.0/api",
        ] {
            assert!(
                validate_outbound_url(url, &allowlist()).await.is_err(),
                "expected block: {url}"
            );
        }
    }

    #[tokio::test]
    async fn sec07_blocks_non_allowlisted_evil_host() {
        assert!(
            validate_outbound_url("https://evil.com/bank.json", &allowlist())
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn sec28_sec29_blocks_http_and_private_webhook() {
        assert!(validate_url_static("http://lms.sman1.sch.id/webhook", &allowlist()).is_err());
        assert!(validate_url_static("https://10.1.2.3/webhook", &allowlist()).is_err());
        assert!(validate_url_static("https://lms.sman1.sch.id/webhook", &allowlist()).is_ok());
    }
}
