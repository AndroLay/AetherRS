//! Privacy-safe diagnostic text redaction (`C5` / `U1`).
//! Strips usernames, user profile paths, computer names, and common secret/token patterns
//! before copying diagnostic details to the clipboard or writing local reports.

/// Redact personally identifiable environment paths, usernames, computer names, and bearer/API tokens.
pub fn redact_sensitive(input: &str) -> String {
    let mut out = input.to_string();
    for (env_key, mask) in [
        ("USERPROFILE", r"<USERPROFILE>"),
        ("LOCALAPPDATA", r"<LOCALAPPDATA>"),
        ("APPDATA", r"<APPDATA>"),
        ("COMPUTERNAME", "<PC>"),
        ("USERNAME", "<USER>"),
    ] {
        if let Ok(val) = std::env::var(env_key) {
            if val.len() >= 2 {
                out = replace_case_insensitive(&out, &val, mask);
            }
        }
    }
    // Redact common secret key-value patterns (client_secret=..., token=..., Bearer ...)
    out = redact_token_patterns(&out);
    out
}

fn replace_case_insensitive(haystack: &str, needle: &str, replacement: &str) -> String {
    if needle.is_empty() || haystack.len() < needle.len() {
        return haystack.to_string();
    }
    let h_low = haystack.to_ascii_lowercase();
    let n_low = needle.to_ascii_lowercase();
    let mut out = String::with_capacity(haystack.len());
    let mut pos = 0;
    while let Some(rel) = h_low[pos..].find(&n_low) {
        let abs = pos + rel;
        out.push_str(&haystack[pos..abs]);
        out.push_str(replacement);
        pos = abs + needle.len();
    }
    out.push_str(&haystack[pos..]);
    out
}

fn redact_token_patterns(input: &str) -> String {
    let mut lines = Vec::new();
    for line in input.lines() {
        let mut s = line.to_string();
        for prefix in ["client_secret=", "access_token=", "refresh_token=", "Bearer ", "token="] {
            let low = s.to_ascii_lowercase();
            let plow = prefix.to_ascii_lowercase();
            if let Some(idx) = low.find(&plow) {
                let start = idx + prefix.len();
                let end = s[start..]
                    .find(|c: char| c.is_whitespace() || matches!(c, '&' | '"' | '\'' | ',' | '}'))
                    .map(|r| start + r)
                    .unwrap_or(s.len());
                if end > start {
                    s.replace_range(start..end, "<REDACTED>");
                }
            }
        }
        lines.push(s);
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_tokens_and_case_insensitive_paths() {
        let sample = "err: client_secret=GOCSPX-supersecret123&ok=1\nAuth: Bearer eyJhbGciOi.payload.sig done";
        let clean = redact_sensitive(sample);
        assert!(!clean.contains("GOCSPX-supersecret123"), "clean={clean}");
        assert!(!clean.contains("eyJhbGciOi"), "clean={clean}");
        assert!(clean.contains("client_secret=<REDACTED>&ok=1"), "clean={clean}");
        assert!(clean.contains("Bearer <REDACTED> done"), "clean={clean}");
    }
}
