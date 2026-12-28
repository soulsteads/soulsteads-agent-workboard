//! WebKitGTK rejects Secure cookies on numerical loopback HTTP. Chromium
//! permits them there. Use the user agent only to select a compatible cookie
//! envelope, never to authenticate a client or grant a permission.
//!
//! Pass only the trusted service origin for a direct listener, never a Host,
//! Origin, forwarded header, proxy listener or externally supplied URL. Keep
//! the product's exact-host and CSRF gates, opaque token, server-side expiry,
//! HttpOnly, SameSite=Strict and host-only scope in both cases. Use the same
//! selection for reading, issuing and clearing. The alternative name must
//! never be read on another transport.

/// Select the direct-listener envelope from the complete request headers.
/// Callers still enforce their exact authority and request-origin policy.
/// Forwarding metadata or multiple user agents leave the Secure policy intact.
pub fn for_request<'a>(
    product: &str,
    configured_origin: &str,
    headers: impl IntoIterator<Item = (&'a str, &'a [u8])>,
) -> Option<String> {
    let mut agent = None;
    for (name, value) in headers {
        let name = name.to_ascii_lowercase();
        match name.as_str() {
            "user-agent" if agent.is_none() => agent = Some(std::str::from_utf8(value).ok()?),
            "user-agent" | "forwarded" | "via" | "x-real-ip" | "x-original-url"
            | "x-rewrite-url" | "x-original-host" => return None,
            key if key.starts_with("x-forwarded-") => return None,
            _ => {}
        }
    }
    webkit_name(product, configured_origin, agent?)
}

/// Return a distinct product and port scoped name on known WebKit builds.
/// None preserves the existing Secure cookie policy.
pub fn webkit_name(product: &str, configured_origin: &str, user_agent: &str) -> Option<String> {
    let raw_port = configured_origin.strip_prefix("http://127.0.0.1:")?;
    let port: u16 = raw_port.parse().ok()?;
    if port < 1024
        || raw_port != port.to_string()
        || !(1..=32).contains(&product.len())
        || !product
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
        || user_agent.len() > 1024
        || !user_agent.contains("AppleWebKit/")
        || !user_agent.contains("Version/")
        || !user_agent.contains("Safari/")
        || ["Chrome/", "Chromium/", "Edg/", "OPR/"]
            .iter()
            .any(|token| user_agent.contains(token))
    {
        return None;
    }
    Some(format!("soulsteads-{product}-local-{port}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WEBKIT: &str = "Mozilla/5.0 (X11; Ubuntu; Linux x86_64) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/60.5 Safari/605.1.15";
    const LOCAL: &str = "http://127.0.0.1:8787";

    #[test]
    fn ambiguous_and_forwarded_requests_keep_the_secure_policy() {
        let webkit = ("User-Agent", WEBKIT.as_bytes());
        assert_eq!(
            for_request("messaging", LOCAL, [webkit]),
            webkit_name("messaging", LOCAL, WEBKIT)
        );
        assert!(for_request("messaging", LOCAL, []).is_none());
        for other in [
            "user-agent",
            "Forwarded",
            "x-forwarded-port",
            "Via",
            "x-real-ip",
            "X-Original-URL",
            "x-rewrite-url",
            "x-original-host",
        ] {
            for headers in [
                [webkit, (other, b"".as_slice())],
                [(other, b"".as_slice()), webkit],
            ] {
                assert!(for_request("messaging", LOCAL, headers).is_none());
            }
        }
    }

    #[test]
    fn webkit_cookie_compatibility_is_bound_to_product_and_loopback_port() {
        let name = webkit_name("messaging", LOCAL, WEBKIT);
        assert_eq!(name.as_deref(), Some("soulsteads-messaging-local-8787"));
        assert_ne!(name, webkit_name("router", LOCAL, WEBKIT));
        assert_ne!(
            name,
            webkit_name("messaging", "http://127.0.0.1:9000", WEBKIT)
        );
        for origin in [
            "https://127.0.0.1:8787",
            "http://localhost:8787",
            "http://127.0.0.1:08787",
            "http://127.0.0.1:80",
            "http://127.0.0.1:65536",
            "http://127.0.0.1:8787/",
            "http://127.0.0.1:8787@other",
            "https://console.example",
            "http://100.64.0.1:8787",
        ] {
            assert!(webkit_name("messaging", origin, WEBKIT).is_none());
        }
        assert!(webkit_name("bad; name", LOCAL, WEBKIT).is_none());
        for agent in [
            "",
            "Firefox/128.0",
            "AppleWebKit/537.36 Chrome/140 Safari/537.36",
            "AppleWebKit/537.36 Version/4.0 Chrome/128 Mobile Safari/537.36",
        ] {
            assert!(webkit_name("messaging", LOCAL, agent).is_none());
        }
    }
}
