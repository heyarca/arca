use percent_encoding::percent_decode_str;
use unicode_general_category::{GeneralCategory, get_general_category};
use url::{Host, Url};

// Keep this policy in sync with packages/markdown/src/core/links.ts.
pub(crate) fn is_external_link(destination: &str) -> bool {
    if destination
        .chars()
        .any(|ch| is_control(ch) || ch.is_whitespace() || ch == '\\')
        || destination
            .as_bytes()
            .iter()
            .enumerate()
            .any(|(index, &byte)| {
                byte == b'%'
                    && !destination
                        .as_bytes()
                        .get(index + 1..index + 3)
                        .is_some_and(|octet| octet.iter().all(u8::is_ascii_hexdigit))
            })
    {
        return false;
    }
    let Ok(decoded) = percent_decode_str(destination).decode_utf8() else {
        return false;
    };
    if decoded.chars().any(is_control) {
        return false;
    }
    let Some((scheme, rest)) = destination.split_once(':') else {
        return false;
    };
    if scheme.eq_ignore_ascii_case("mailto") {
        return !destination.contains(['?', '#']) && valid_email(&decoded[7..]);
    }
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return false;
    }
    let Some(authority) = rest
        .strip_prefix("//")
        .and_then(|part| part.split(['/', '?', '#']).next())
    else {
        return false;
    };
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    Url::parse(destination).is_ok_and(|url| {
        url.username().is_empty()
            && url.password().is_none()
            && match url.host() {
                Some(Host::Ipv6(_) | Host::Ipv4(_)) => true,
                Some(Host::Domain(host)) => {
                    host.len() <= 254 && valid_domain(host.strip_suffix('.').unwrap_or(host))
                }
                None => false,
            }
    })
}

fn is_control(ch: char) -> bool {
    matches!(
        get_general_category(ch),
        GeneralCategory::Control | GeneralCategory::Format
    )
}

fn valid_email(address: &str) -> bool {
    let Some((local, host)) = address.split_once('@') else {
        return false;
    };
    local.len() <= 64
        && address.len() <= 254
        && local.split('.').all(|atom| {
            !atom.is_empty()
                && atom.bytes().all(|byte| {
                    byte.is_ascii_alphanumeric() || b"!#$&'*+/=^_`{|}~+-".contains(&byte)
                })
        })
        && host.contains('.')
        && valid_domain(host)
}

fn valid_domain(host: &str) -> bool {
    host.split('.').all(|label| {
        label.len() <= 63
            && label
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphanumeric)
            && label
                .as_bytes()
                .last()
                .is_some_and(u8::is_ascii_alphanumeric)
            && label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    })
}

#[cfg(test)]
mod tests {
    use super::is_external_link;

    #[test]
    fn accepts_supported_destinations_without_rewriting_them() {
        for destination in [
            "HtTpS://example.test/a%20b?q=%25#part",
            "http://[::1]:8000/",
            "http://0x7f.1/",
            "https://예시.test./한글",
            "MAILTO:person+notes%40example.test",
            "mailto:person%2Bnotes@example.test",
        ] {
            assert!(is_external_link(destination), "{destination}");
        }
    }

    #[test]
    fn rejects_unsafe_or_malformed_external_destinations() {
        for destination in [
            "javascript:alert(1)",
            "file:///tmp/test",
            "data:text/plain,hello",
            "arca-desktop://main",
            "//example.test",
            " https://example.test",
            "https:/example.test",
            "https:///example.test",
            "https://user@example.test",
            "https://@example.test",
            "https://bad_host.test",
            "https://example..test",
            "https://example.test/%%%",
            "https://example.test/%ff",
            "https://example.test/%0c",
            "https://example.test/%E2%80%8B",
            "https://example.test/\u{200f}",
            "https://example.test/\\abc",
            "mailto:name@example.test?subject=Notes",
            "mailto:name@example.test%0aBcc:",
            "mailto:name@localhost",
            "mailto:name@@example.test",
            "mailto:.name@example.test",
        ] {
            assert!(!is_external_link(destination), "{destination}");
        }
    }
}
