//! Zero-dependency pure-Rust byte scanner for redacting secrets and PII before
//! sending context to LLMs, persisting learning samples, or writing logs.
//! Explicitly preserves semantic versions, timestamps, IPs, and non-Luhn numbers.

const API_KEY_PREFIXES: &[(&str, usize)] = &[
    ("sk-proj-", 16),
    ("sk-ant-", 16),
    ("github_pat_", 20),
    ("sk-", 16),
    ("gsk_", 16),
    ("ghp_", 16),
    ("gho_", 16),
    ("ghu_", 16),
    ("ghs_", 16),
    ("ghr_", 16),
    ("AIza", 20),
    ("xoxb-", 16),
    ("xoxp-", 16),
    ("xoxe-", 16),
    ("xoxa-", 16),
    ("xoxr-", 16),
    ("xoxs-", 16),
    ("AKIA", 16),
    ("ASIA", 16),
    ("LTAI", 16),
];

const URL_SECRET_KEYS: &[&str] = &[
    "access_token=",
    "api_key=",
    "apikey=",
    "token=",
    "secret=",
    "password=",
    "auth=",
];

pub fn redact_sensitive_text(input: &str) -> String {
    if input.is_empty() {
        return String::new();
    }

    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0;

    while i < len {
        // 1. PEM private key block
        if let Some(end) = match_pem_private_key(input, i) {
            out.push_str("[已脱敏私钥]");
            i = end;
            continue;
        }

        // 2. Authorization Bearer / Basic
        if let Some((prefix_len, end, label)) = match_auth_scheme(input, i) {
            out.push_str(&input[i..i + prefix_len]);
            out.push_str(label);
            i = end;
            continue;
        }

        // 3. URL query/fragment secret params (?token=... or #access_token=... or &api_key=...)
        if let Some((key_end, val_end)) = match_url_secret_param(input, i) {
            out.push_str(&input[i..key_end]);
            out.push_str("[已脱敏密钥]");
            i = val_end;
            continue;
        }

        // 4. Bare JWT (eyJ<b64>.<b64>.<b64>)
        if let Some(end) = match_jwt(bytes, i) {
            out.push_str("[已脱敏令牌]");
            i = end;
            continue;
        }

        // 5. Known API key prefixes
        if let Some(end) = match_api_key_prefix(bytes, i) {
            out.push_str("[已脱敏密钥]");
            i = end;
            continue;
        }

        // 6. PRC 18-digit Resident ID card (before phone/card so date-valid IDs match cleanly)
        if let Some(end) = match_cn_id_card(bytes, i) {
            out.push_str("[已脱敏证件号]");
            i = end;
            continue;
        }

        // 7. Luhn-validated 15..=19 digit bank card number
        if let Some(end) = match_luhn_bank_card(bytes, i) {
            out.push_str("[已脱敏卡号]");
            i = end;
            continue;
        }

        // 8. PRC 11-digit mobile number (+86 optional, spaces/hyphens allowed)
        if let Some(end) = match_cn_mobile(bytes, i) {
            out.push_str("[已脱敏手机号]");
            i = end;
            continue;
        }

        // Advance one UTF-8 char
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

fn is_token_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.')
}

fn is_secret_boundary_before(bytes: &[u8], idx: usize) -> bool {
    idx == 0 || !bytes[idx - 1].is_ascii_alphanumeric()
}

fn match_pem_private_key(input: &str, i: usize) -> Option<usize> {
    let rest = &input[i..];
    if !rest.starts_with("-----BEGIN ") {
        return None;
    }
    let header_end = rest.find("-----")?;
    let after_begin = &rest[header_end + 5..];
    let second_marker = after_begin.find("-----")?;
    let header_body = &after_begin[..second_marker];
    if !header_body.contains("PRIVATE KEY") {
        return None;
    }
    if let Some(end_pos) = rest.find("-----END ") {
        let tail = &rest[end_pos + 9..];
        if let Some(close) = tail.find("-----") {
            return Some(i + end_pos + 9 + close + 5);
        }
    }
    Some(input.len())
}

fn match_auth_scheme(input: &str, i: usize) -> Option<(usize, usize, &'static str)> {
    let bytes = input.as_bytes();
    if !is_secret_boundary_before(bytes, i) {
        return None;
    }
    let rest = &input[i..];
    let has_auth_header = i >= 14
        && input[..i]
            .to_ascii_lowercase()
            .trim_end()
            .ends_with("authorization:");

    for (scheme, min_with_header, min_bare, label) in [
        ("Bearer ", 12usize, 20usize, "[已脱敏密钥]"),
        ("bearer ", 12, 20, "[已脱敏密钥]"),
        ("Basic ", 8, 16, "[已脱敏凭据]"),
        ("basic ", 8, 16, "[已脱敏凭据]"),
    ] {
        if rest.starts_with(scheme) {
            let start = i + scheme.len();
            let mut end = start;
            while end < bytes.len()
                && (is_token_char(bytes[end]) || matches!(bytes[end], b'+' | b'/' | b'='))
            {
                end += 1;
            }
            let min_len = if has_auth_header {
                min_with_header
            } else {
                min_bare
            };
            if end - start >= min_len {
                return Some((scheme.len(), end, label));
            }
        }
    }
    None
}

fn match_url_secret_param(input: &str, i: usize) -> Option<(usize, usize)> {
    let bytes = input.as_bytes();
    if i == 0 || !matches!(bytes[i - 1], b'?' | b'&' | b'#') {
        return None;
    }
    let rest_lower = input[i..].to_ascii_lowercase();
    for key in URL_SECRET_KEYS {
        if rest_lower.starts_with(key) {
            let val_start = i + key.len();
            let mut val_end = val_start;
            while val_end < bytes.len()
                && !matches!(
                    bytes[val_end],
                    b'&' | b'#' | b' ' | b'\t' | b'\n' | b'\r' | b'"' | b'\'' | b')' | b'>'
                )
            {
                val_end += 1;
            }
            if val_end - val_start >= 8 {
                return Some((val_start, val_end));
            }
        }
    }
    None
}

fn match_jwt(bytes: &[u8], i: usize) -> Option<usize> {
    if !is_secret_boundary_before(bytes, i) || !bytes[i..].starts_with(b"eyJ") {
        return None;
    }
    let mut end = i;
    let mut dots = 0usize;
    let mut seg_len = 0usize;
    while end < bytes.len() {
        let b = bytes[end];
        if b == b'.' {
            if seg_len < 4 {
                return None;
            }
            dots += 1;
            seg_len = 0;
            end += 1;
        } else if b.is_ascii_alphanumeric() || b == b'_' || b == b'-' {
            seg_len += 1;
            end += 1;
        } else {
            break;
        }
    }
    if dots == 2 && seg_len >= 6 && end - i >= 32 {
        Some(end)
    } else {
        None
    }
}

fn match_api_key_prefix(bytes: &[u8], i: usize) -> Option<usize> {
    if !is_secret_boundary_before(bytes, i) {
        return None;
    }
    for (prefix, min_tail) in API_KEY_PREFIXES {
        let pb = prefix.as_bytes();
        if bytes[i..].starts_with(pb) {
            let start = i + pb.len();
            let mut end = start;
            while end < bytes.len() && is_token_char(bytes[end]) {
                end += 1;
            }
            if end - start >= *min_tail {
                return Some(end);
            }
        }
    }
    None
}

fn match_cn_id_card(bytes: &[u8], i: usize) -> Option<usize> {
    if !is_digit_boundary_before(bytes, i) || i + 18 > bytes.len() {
        return None;
    }
    if i + 18 < bytes.len() && bytes[i + 18].is_ascii_alphanumeric() {
        return None;
    }
    let slice = &bytes[i..i + 18];
    if slice[0] == b'0' || !slice[..17].iter().all(u8::is_ascii_digit) {
        return None;
    }
    if !matches!(slice[17], b'0'..=b'9' | b'X' | b'x') {
        return None;
    }
    let year: u16 = std::str::from_utf8(&slice[6..10]).ok()?.parse().ok()?;
    let month: u8 = std::str::from_utf8(&slice[10..12]).ok()?.parse().ok()?;
    let day: u8 = std::str::from_utf8(&slice[12..14]).ok()?.parse().ok()?;
    if !(1900..=2099).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    Some(i + 18)
}

fn match_luhn_bank_card(bytes: &[u8], i: usize) -> Option<usize> {
    if !is_digit_boundary_before(bytes, i) || !bytes[i].is_ascii_digit() {
        return None;
    }
    // Avoid mistaking ISO timestamps like 2026-12-15T09:44:19Z for card spans.
    let mut digits = Vec::with_capacity(20);
    let mut end = i;
    let mut last_sep = false;
    while end < bytes.len() && digits.len() <= 20 {
        let b = bytes[end];
        if b.is_ascii_digit() {
            digits.push(b - b'0');
            last_sep = false;
            end += 1;
        } else if matches!(b, b' ' | b'-') && !last_sep && !digits.is_empty() {
            // Only consume separator if followed by a digit
            if end + 1 < bytes.len() && bytes[end + 1].is_ascii_digit() {
                last_sep = true;
                end += 1;
            } else {
                break;
            }
        } else {
            break;
        }
    }
    if end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'.') {
        return None;
    }
    if !(15..=19).contains(&digits.len()) {
        return None;
    }
    // Reject obvious version/timestamp-like patterns (e.g., 4-2-2 date prefix)
    if digits.len() >= 8 && bytes.get(i + 4) == Some(&b'-') && bytes.get(i + 7) == Some(&b'-') {
        return None;
    }
    if luhn_valid(&digits) {
        Some(end)
    } else {
        None
    }
}

pub fn luhn_valid(digits: &[u8]) -> bool {
    if digits.is_empty() {
        return false;
    }
    let mut sum = 0u32;
    let mut double = false;
    for &d in digits.iter().rev() {
        let mut v = d as u32;
        if double {
            v *= 2;
            if v > 9 {
                v -= 9;
            }
        }
        sum += v;
        double = !double;
    }
    sum.is_multiple_of(10)
}

fn match_cn_mobile(bytes: &[u8], i: usize) -> Option<usize> {
    if i > 0 && bytes[i - 1].is_ascii_alphanumeric() {
        return None;
    }
    let mut pos = i;
    if bytes[pos..].starts_with(b"+86") {
        pos += 3;
        while pos < bytes.len() && matches!(bytes[pos], b' ' | b'-') {
            pos += 1;
        }
    } else if i > 0 && bytes[i - 1] == b'.' {
        return None;
    }

    if pos >= bytes.len() || bytes[pos] != b'1' {
        return None;
    }

    let mut digits = [0u8; 11];
    let mut count = 0usize;
    let mut end = pos;
    let mut prev_sep = false;
    while end < bytes.len() && count < 11 {
        let b = bytes[end];
        if b.is_ascii_digit() {
            digits[count] = b;
            count += 1;
            prev_sep = false;
            end += 1;
        } else if matches!(b, b' ' | b'-') && !prev_sep && count > 0 {
            if end + 1 < bytes.len() && bytes[end + 1].is_ascii_digit() {
                prev_sep = true;
                end += 1;
            } else {
                break;
            }
        } else {
            break;
        }
    }

    if count != 11 {
        return None;
    }
    if !(b'3'..=b'9').contains(&digits[1]) {
        return None;
    }
    if end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'.') {
        return None;
    }
    Some(end)
}

fn is_digit_boundary_before(bytes: &[u8], idx: usize) -> bool {
    idx == 0 || (!bytes[idx - 1].is_ascii_alphanumeric() && bytes[idx - 1] != b'.')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_secrets_and_pii_while_preserving_versions_timestamps_and_non_luhn() {
        let sample = "\
            OpenAI sk-proj-AbCdEfGhIjKlMnOpQrStUvWxYz123456\n\
            GitHub ghp_1234567890abcdefghijklmnopQRSTUV\n\
            Google AIzaSyD8f9G0h1J2k3L4m5N6o7P8q9R0s1T2\n\
            AWS AKIAIOSFODNN7EXAMPLEKEY\n\
            Phone 13812345678 and +86 138-1234-5678\n\
            ID 11010519900307123X\n\
            URL https://app.example.com/cb#access_token=tok_secret_9876543210&state=ok\n\
            Card 4532015112830366 and OrderId 4532015112830367\n\
            Release v0.10.1 at 2026-12-15T09:44:19Z\n";

        let out = redact_sensitive_text(sample);
        assert!(!out.contains("sk-proj-AbCdEf"));
        assert!(!out.contains("ghp_123456"));
        assert!(!out.contains("AIzaSyD8"));
        assert!(!out.contains("AKIAIOSF"));
        assert!(!out.contains("13812345678"));
        assert!(!out.contains("138-1234-5678"));
        assert!(!out.contains("11010519900307123X"));
        assert!(!out.contains("tok_secret_9876543210"));
        assert!(!out.contains("4532015112830366"));

        assert!(out.contains("v0.10.1"));
        assert!(out.contains("2026-12-15T09:44:19Z"));
        assert!(out.contains("4532015112830367"));
    }

    #[test]
    fn redacts_pem_jwt_and_bearer() {
        let pem = "-----BEGIN PRIVATE KEY-----\nMIIEvAIBADANBg\n-----END PRIVATE KEY-----";
        assert_eq!(redact_sensitive_text(pem), "[已脱敏私钥]");

        let jwt = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U";
        assert_eq!(redact_sensitive_text(jwt), "[已脱敏令牌]");

        let auth = "Authorization: Bearer super_secret_token_999";
        assert_eq!(
            redact_sensitive_text(auth),
            "Authorization: Bearer [已脱敏密钥]"
        );
    }
}
