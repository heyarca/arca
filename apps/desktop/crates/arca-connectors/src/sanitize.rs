use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

static SECRETS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r#"(?ix)
    \b(?:password|passwd|passphrase|api[\x20_-]?key|(?:access[\x20_-]?|refresh[\x20_-]?)token|secret|otp|one[\x20-]time[\x20-](?:passcode|code)|verification[\x20-]code|pin)\b
      (?:[\t\x20]*["']?[\t\x20]*[:=][\t\x20]*|[\t\x20]+is[\t\x20]+|[\t\x20]+)[\x22\x27]?[^\r\n]+
    |(?:비밀번호|인증\s*번호|인증\s*코드)\s*[:=]?\s*[^\r\n]+
    |\bbearer\s+[^\s"',;]+
    |\b(?:sk[-_]|gh[pousr]_|github_pat_|xox[baprs]-|AIza|AKIA|ASIA)[A-Za-z0-9_-]{12,}\b
    |\beyJ[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+\b
    |\b[0-9]{6,8}\b
    "#).unwrap()
});

pub fn text(input: &str) -> String {
    SECRETS.replace_all(input, "[redacted]").into_owned()
}

pub fn value(input: &mut Value) {
    match input {
        Value::Object(fields) => fields.retain(|key, field| {
            let compact: String = key
                .chars()
                .filter(|c| c.is_alphanumeric())
                .flat_map(char::to_lowercase)
                .collect();
            if [
                "password",
                "passwd",
                "passphrase",
                "token",
                "apikey",
                "secret",
                "credential",
                "otp",
                "onetimecode",
                "verificationcode",
                "authorization",
                "비밀번호",
                "인증번호",
                "인증코드",
            ]
            .iter()
            .any(|label| compact.contains(label))
                || compact == "pin"
                || text(key) != *key
            {
                return false;
            }
            value(field);
            true
        }),
        Value::Array(values) => values.iter_mut().for_each(value),
        Value::String(raw) => *raw = text(raw),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{text, value};

    #[test]
    fn masks_credentials_in_text_and_drops_secret_fields_recursively() {
        let fixture = "agenda\nBearer fixture-token\nAPI key = demo-secret\nverification code 654321\n인증번호 987654\nxoxb-fixtureOnly1234567890\nnext topic";
        assert_eq!(
            text(fixture),
            "agenda\n[redacted]\n[redacted]\n[redacted]\n[redacted]\n[redacted]\nnext topic"
        );
        let mut fields =
            json!({"note":[{"refreshToken":"fixture", "pin":4321, "text":"OTP 123456"}]});
        value(&mut fields);
        assert_eq!(fields, json!({"note":[{"text":"[redacted]"}]}));
    }
}
