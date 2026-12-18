//! What the memory import never reads, and what it blanks out of text it does read.
//! Files are refused by path (secrets, keys, keychains); text keeps its meaning but loses
//! anything shaped like a credential before it reaches the Brain.

use regex::Regex;
use std::{path::Path, sync::LazyLock};

/// Folders nothing is read from: credentials, tool caches, version-control internals.
const PRIVATE_DIRS: &[&str] = &[
    ".ssh",
    ".aws",
    ".gnupg",
    ".gpg",
    "keychains",
    ".git",
    "node_modules",
    ".trash",
    "target",
    ".pnpm-store",
    ".cache",
    "__pycache__",
    ".venv",
    "venv",
];
/// File-name fragments that mark a file as holding credentials.
const PRIVATE_WORDS: &[&str] = &[
    "password",
    "passwd",
    "secret",
    "credential",
    "keychain",
    "private_key",
    "private-key",
    "apikey",
    "api_key",
    "api-key",
    "id_rsa",
    "id_ed25519",
    "id_ecdsa",
];
const PRIVATE_EXTENSIONS: &[&str] = &[
    "pem",
    "key",
    "p12",
    "pfx",
    "keychain",
    "keychain-db",
    "kdbx",
    "jks",
    "keystore",
    "crt",
    "cer",
    "gpg",
    "asc",
];

/// True for a folder name nothing should be read from.
pub fn private_dir(name: &str) -> bool {
    let lower = name.to_lowercase();
    PRIVATE_DIRS.contains(&lower.as_str())
}

/// True for a file the import must not open: `.env*`, keys and certificates, keychains, and
/// anything whose name says password, secret, credential or token.
pub fn private_file(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return true;
    };
    let lower = name.to_lowercase();
    if lower == ".env" || lower.starts_with(".env.") || lower == ".netrc" || lower == "auth.json" {
        return true;
    }
    if let Some(ext) = path.extension().and_then(|e| e.to_str())
        && PRIVATE_EXTENSIONS.contains(&ext.to_lowercase().as_str())
    {
        return true;
    }
    PRIVATE_WORDS.iter().any(|w| lower.contains(w)) || token_file(&lower, path)
}

/// A file named for a token. A note that only mentions the word ("token-economics.md") is fine;
/// `token.txt`, `tokens.json`, `github_token` are not.
fn token_file(lower: &str, path: &Path) -> bool {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();
    if !stem.contains("token") {
        return false;
    }
    let note = matches!(
        path.extension().and_then(|e| e.to_str()),
        Some("md" | "markdown" | "mdx")
    );
    let bare = stem.trim_end_matches('s') == "token"
        || stem.ends_with("-token")
        || stem.ends_with("_token")
        || stem.ends_with("-tokens")
        || stem.ends_with("_tokens");
    !note || bare || lower.starts_with(".token")
}

/// Whole runs that are a credential by themselves.
static WHOLE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?ix)
        -----BEGIN\x20[A-Z\x20]*PRIVATE\x20KEY-----[\s\S]*?(?:-----END\x20[A-Z\x20]*PRIVATE\x20KEY-----|\z)
        |\bbearer\x20+[A-Za-z0-9._~+/=-]{8,}
        |\b(?:sk[-_]|gh[pousr]_|github_pat_|xox[baprs]-|AIza|AKIA|ASIA|ya29\.|glpat-|npm_)[A-Za-z0-9_-]{12,}
        |\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}
        |\b[a-z][a-z0-9_.-]*://[^\s/:@]+:[^\s/@]+@[^\s]+
        "#,
    )
    .unwrap()
});
/// `password: value` style lines: the key stays, the value goes.
static KEYED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?ix)
        (
          (?:\b(?:password|passwd|passphrase|pwd|secret|client[\x20_-]?secret|api[\x20_-]?key|apikey|(?:access|refresh|auth|bot)[\x20_-]?token|token)\b|비밀번호|비번)
          [\x22\x27]?[\t\x20]*[:=][\t\x20]*[\x22\x27]?
        )
        [^\s\x22\x27,;]{4,}
        "#,
    )
    .unwrap()
});

/// The text with every credential-shaped run replaced by `[redacted]`. A `key: value` line keeps
/// its key, so a note about a password still reads as one without carrying the password.
pub fn text(input: &str) -> String {
    let whole = WHOLE.replace_all(input, "[redacted]");
    KEYED.replace_all(&whole, "${1}[redacted]").into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_files_and_folders_are_refused_by_name() {
        for name in [
            ".env",
            ".env.local",
            "server.pem",
            "id_rsa",
            "id_ed25519.pub",
            "login.keychain-db",
            "Passwords.md",
            "my-token-notes.txt",
            "github_token.md",
            "tokens.md",
            "client_secret.json",
            "backup.kdbx",
            "credentials.json",
            "auth.json",
        ] {
            assert!(private_file(Path::new("/x").join(name).as_path()), "{name}");
        }
        for name in [
            "README.md",
            "People/Ana.md",
            "meeting.txt",
            "CLAUDE.md",
            "environment.md",
            "token-economics-setup.md",
        ] {
            assert!(
                !private_file(Path::new("/x").join(name).as_path()),
                "{name}"
            );
        }
        for dir in [".ssh", ".AWS", "Keychains", "node_modules", ".git"] {
            assert!(private_dir(dir), "{dir}");
        }
        assert!(!private_dir("Projects"));
    }

    #[test]
    fn credentials_are_blanked_but_the_sentence_survives() {
        let input = "Call Ana on Monday.\npassword: hunter2hunter2\nAPI key = sk-live1234567890abcdef\nauthorization: Bearer abcDEF123456xyz\n\
                     ghp_abcdefghijklmnopqrstuvwxyz0123456789\nvisit postgres://user:pa55word@db.example.com/app now\n\
                     비밀번호: abc12345\n-----BEGIN RSA PRIVATE KEY-----\nMIIBOgIBAAJBAK\n-----END RSA PRIVATE KEY-----\nSee you at 20261205.";
        let out = text(input);
        for leaked in [
            "hunter2",
            "sk-live",
            "abcDEF123456",
            "ghp_abc",
            "pa55word",
            "abc12345",
            "MIIBOg",
        ] {
            assert!(!out.contains(leaked), "{leaked} leaked in {out}");
        }
        assert!(out.contains("Call Ana on Monday."));
        assert!(out.contains("password:"), "{out}");
        assert!(out.contains("20261205"), "plain numbers are not secrets");
    }
}
