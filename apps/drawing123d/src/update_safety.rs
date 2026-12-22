//! 自動更新的安全檢查（純函式）：更新檔 SHA256 與安裝腳本的字串引號。
//!
//! 雜湊取自 GitHub Release API 每個資產的 `digest` 欄位（`sha256:<hex>`），
//! 可擋下載毀損與中途被換掉的內容；它和資產出自同一個 GitHub 帳號，
//! 擋不了帳號或 Release 本身被入侵（那需要另外的簽章金鑰）。

/// 解析 `sha256:<64 位十六進位>`；格式不符回 None。
pub(crate) fn parse_sha256_digest(digest: &str) -> Option<String> {
    let hex = digest.strip_prefix("sha256:")?;
    (hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| hex.to_ascii_lowercase())
}

/// 比對下載內容的雜湊；沒有預期值一律失敗，不安裝無法驗證的檔案。
pub(crate) fn check_sha256(expected: &str, actual: &str) -> Result<(), String> {
    if expected.is_empty() {
        return Err("release asset has no sha256 digest".to_owned());
    }
    if expected != actual {
        return Err(format!("sha256 mismatch: {actual} != {expected}"));
    }
    Ok(())
}

/// POSIX sh 單引號字串（含外層引號）：`'` 換成 `'\''`。
#[cfg(any(unix, test))]
pub(crate) fn sh_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// PowerShell 單引號字串（含外層引號）：單引號重複一次。
/// PowerShell 把彎引號 ‘ ’ ‚ ‛ 也當單引號，同樣要重複。
#[cfg(any(target_os = "windows", test))]
pub(crate) fn ps_quote(text: &str) -> String {
    let mut out = String::from("'");
    for c in text.chars() {
        out.push(c);
        if matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}') {
            out.push(c);
        }
    }
    out.push('\'');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digest_parse_and_check() {
        let hex = "AB".repeat(32);
        let parsed = parse_sha256_digest(&format!("sha256:{hex}")).unwrap();
        assert_eq!(parsed, hex.to_ascii_lowercase());
        assert!(parse_sha256_digest("sha256:12").is_none());
        assert!(parse_sha256_digest(&hex).is_none());
        assert!(check_sha256(&parsed, &parsed).is_ok());
        assert!(check_sha256(&parsed, &"cd".repeat(32)).is_err());
        assert!(check_sha256("", &parsed).is_err());
    }

    #[test]
    fn quoting_doubles_or_escapes_single_quotes() {
        assert_eq!(sh_quote("a'b"), r"'a'\''b'");
        assert_eq!(ps_quote("a'b’c"), "'a''b’’c'");
    }

    /// 迴歸：路徑含單引號、空白、$ 時，sh 要原樣拿到。
    #[cfg(unix)]
    #[test]
    fn sh_quote_round_trips_through_sh() {
        let text = "/tmp/O'Brien $HOME `x` 中文";
        let out = std::process::Command::new("sh")
            .arg("-c")
            .arg(format!("printf %s {}", sh_quote(text)))
            .output()
            .unwrap();
        assert_eq!(String::from_utf8(out.stdout).unwrap(), text);
    }
}
