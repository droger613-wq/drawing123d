//! 把 V16 的 .ico 編譯成 Windows 資源並鏈進 exe，讓檔案總管與工作列顯示圖示。
//! 只用標準函式庫，避免為一個圖示拉進 windows-resource 之類的依賴。

use std::path::{Path, PathBuf};
use std::process::Command;

/// Windows SDK 的 bin 目錄：底下每個子資料夾是一個版本號，裡面才有 x64\rc.exe。
const SDK_BIN_ROOT: &str = r"C:\Program Files (x86)\Windows Kits\10\bin";

fn main() {
    // ico 換掉就要重新編譯資源，否則會沿用舊圖示。
    println!("cargo:rerun-if-changed=assets/design123.ico");

    // 非 Windows 沒有 .ico 資源這回事，直接跳過。
    if std::env::var_os("CARGO_CFG_TARGET_OS").as_deref() != Some(std::ffi::OsStr::new("windows")) {
        return;
    }

    let Some(rc) = find_rc_exe() else { return };

    let Some(out_dir) = std::env::var_os("OUT_DIR") else { return };
    let out_dir = PathBuf::from(out_dir);

    // rc.exe 吃的是 .rc 文字檔；路徑寫死在 .rc 裡，所以要絕對路徑。
    let Some(manifest_dir) = std::env::var_os("CARGO_MANIFEST_DIR") else { return };
    let ico = PathBuf::from(manifest_dir).join("assets").join("design123.ico");

    // .rc 裡的分隔線用斜線：反斜線在字串裡是跳脫字元，容易出錯。
    let ico_fwd = ico.to_string_lossy().replace('\\', "/");
    let rc_src = out_dir.join("icon.rc");
    let res = out_dir.join("icon.res");

    // ID 1 是 Windows 尋找 exe 圖示的預設位置（等同 ICON 資源的第一個名稱）。
    let rc_body = format!("1 ICON \"{ico_fwd}\"\n");
    if std::fs::write(&rc_src, rc_body).is_err() {
        return;
    }

    // 編譯失敗就當沒圖示，繼續建置：缺工具鏈不該讓整個專案建置掛掉。
    let Ok(status) = Command::new(&rc).args(["/nologo", "/fo"]).arg(&res).arg(&rc_src).status() else {
        return;
    };
    if !status.success() {
        return;
    }

    println!("cargo:rustc-link-arg-bins={}", res.to_string_lossy());
}

/// 在 SDK bin 根目錄下找版本最新的 rc.exe；找不到回 None（讓建置繼續，不報警告）。
fn find_rc_exe() -> Option<PathBuf> {
    let versions = std::fs::read_dir(SDK_BIN_ROOT).ok()?;
    let mut candidates: Vec<PathBuf> = versions
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|dir| dir.is_dir())
        .map(|dir| dir.join("x64").join("rc.exe"))
        .filter(|rc| rc.is_file())
        .collect();

    match candidates.len() {
        0 => None,
        1 => candidates.pop(),
        _ => {
            candidates.sort_by(|a, b| version_key(a).cmp(&version_key(b)));
            candidates.pop()
        }
    }
}

/// 從 rc.exe 路徑取出版本資料夾，轉成可排序的數字鍵。
/// 版本是 "10.0.22621.0" 這種格式，純字串排序會把 9 排在 10 後面，所以要逐段比數字。
fn version_key(rc: &Path) -> Vec<u64> {
    let dir = rc.parent().and_then(|p| p.file_name()).unwrap_or_default();
    dir.to_string_lossy()
        .split('.')
        .map(|part| part.parse::<u64>().unwrap_or(u64::MAX))
        .collect()
}
