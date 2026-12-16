//! 系統種類與應用程式設定資料夾。桌面版與命令列工具共用，
//! 個人材質庫等設定檔才會落在同一個位置。

use std::ffi::OsString;
use std::path::PathBuf;

/// 執行中的系統種類。`current_os` 只在啟動時用一次，其餘程式碼都接收這個值。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Windows,
    Mac,
    Linux,
}

pub fn current_os() -> Os {
    if cfg!(windows) {
        Os::Windows
    } else if cfg!(target_os = "macos") {
        Os::Mac
    } else {
        Os::Linux
    }
}

/// 應用程式的設定資料夾。環境變數缺少時回傳 `None`，由呼叫端決定不存設定。
///
/// - Windows：`%LOCALAPPDATA%\Drawing123D`（與改版前相同）
/// - macOS：`$HOME/Library/Application Support/Drawing123D`
/// - Linux：`$XDG_CONFIG_HOME/drawing123d`；沒設或不是絕對路徑時退回 `$HOME/.config/drawing123d`。
///   XDG 規範要求相對路徑要忽略，所以不採用。
pub fn config_dir(os: Os, var: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let non_empty = |k: &str| var(k).filter(|v| !v.is_empty());
    match os {
        Os::Windows => Some(PathBuf::from(non_empty("LOCALAPPDATA")?).join("Drawing123D")),
        Os::Mac => Some(
            PathBuf::from(non_empty("HOME")?)
                .join("Library")
                .join("Application Support")
                .join("Drawing123D"),
        ),
        Os::Linux => {
            if let Some(xdg) = non_empty("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
            {
                return Some(xdg.join("drawing123d"));
            }
            Some(
                PathBuf::from(non_empty("HOME")?)
                    .join(".config")
                    .join("drawing123d"),
            )
        }
    }
}

/// 個人材質庫檔案（桌面版與命令列共用）。
pub fn material_library_file(os: Os, var: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    config_dir(os, var).map(|d| d.join(crate::material_lib::LIBRARY_FILE))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 材質庫檔在設定資料夾下() {
        let got = material_library_file(Os::Mac, |k| {
            (k == "HOME").then(|| OsString::from("/Users/x"))
        });
        assert_eq!(
            got,
            Some(PathBuf::from(
                "/Users/x/Library/Application Support/Drawing123D/material_library.json"
            ))
        );
        assert_eq!(material_library_file(Os::Linux, |_| None), None);
    }
}
