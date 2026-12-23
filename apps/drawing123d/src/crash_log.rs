//! 桌面版的當機紀錄：啟動、顯示卡資訊、panic 與正常結束都寫進設定資料夾的 `crash_log.txt`。
//!
//! 顯示卡驅動讓整個行程直接結束時不會經過 panic，這時紀錄裡只有「啟動」沒有「正常結束」，
//! 這本身就是線索。

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const FILE: &str = "crash_log.txt";
/// 超過這個大小就把舊紀錄改名成 `.old`，只留一份。
const MAX_BYTES: u64 = 256 * 1024;

fn file() -> Option<PathBuf> {
    crate::platform::config_dir(crate::platform::current_os(), |k| std::env::var_os(k)).map(|d| d.join(FILE))
}

/// Unix 秒數轉成 `YYYY-MM-DD HH:MM:SS`（UTC）。
fn utc(secs: u64) -> String {
    // Howard Hinnant 的 civil_from_days
    let z = secs / 86_400 + 719_468;
    let era = z / 146_097;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    let t = secs % 86_400;
    format!("{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60)
}

/// 寫不進去就放棄：紀錄功能不能讓程式出錯。
fn append(path: &Path, text: &str) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if std::fs::metadata(path).is_ok_and(|m| m.len() > MAX_BYTES) {
        let _ = std::fs::rename(path, path.with_extension("old.txt"));
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "[{} UTC pid {}] {text}", utc(now), std::process::id());
    }
}

pub(crate) fn write(text: &str) {
    if let Some(path) = file() {
        append(&path, text);
    }
}

/// 記下啟動，並讓之後的 panic 也寫進紀錄（原本的處理照舊執行）。
pub(crate) fn install() {
    write(&format!("啟動 {} {} {}", env!("CARGO_PKG_VERSION"), std::env::consts::OS, std::env::consts::ARCH));
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        write(&format!("當機：{info}\n{}", std::backtrace::Backtrace::force_capture()));
        previous(info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_formats_known_times() {
        assert_eq!(utc(0), "1970-01-01 00:00:00");
        assert_eq!(utc(951_826_154), "2000-02-29 12:09:14");
        assert_eq!(utc(1_798_761_599), "2026-12-31 23:59:59");
    }

    #[test]
    fn appends_and_rolls_over_a_large_file() {
        let dir = std::env::temp_dir().join(format!("d123_crash_log_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join(FILE);
        append(&path, "第一行");
        append(&path, "第二行");
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("第一行") && text.contains("第二行"));
        append(&path, &"x".repeat(MAX_BYTES as usize));
        append(&path, "換檔後");
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("換檔後") && !text.contains("第一行"));
        assert!(path.with_extension("old.txt").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
