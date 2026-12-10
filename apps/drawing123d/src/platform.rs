//! 平台差異集中在這裡；判斷邏輯寫成可傳入系統種類與環境變數的函式，任何平台都能測。

use geom::text::FONT_LIST;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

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
            if let Some(xdg) = non_empty("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute()) {
                return Some(xdg.join("drawing123d"));
            }
            Some(PathBuf::from(non_empty("HOME")?).join(".config").join("drawing123d"))
        }
    }
}

/// 文字擠出可用的字型。`file` 是識別用的檔名（內建字型為空字串）；`label` 是固定的顯示名稱，
/// 內建字型是 `None`，由呼叫端查翻譯。字型內容第一次要用時才讀檔，避免啟動時讀取幾十 MB。
pub struct TextFont {
    pub file: &'static str,
    pub label: Option<&'static str>,
    path: Option<PathBuf>,
    data: OnceLock<Option<Arc<Vec<u8>>>>,
}

impl TextFont {
    /// 回傳字型內容；第一次呼叫時讀檔，之後重複使用同一份。讀不到回 `None`。
    pub fn bytes(&self) -> Option<Arc<Vec<u8>>> {
        self.data
            .get_or_init(|| self.path.as_ref().and_then(|p| std::fs::read(p).ok()).map(Arc::new))
            .clone()
    }

    fn system(file: &'static str, label: &'static str, path: PathBuf) -> Self {
        Self { file, label: Some(label), path: Some(path), data: OnceLock::new() }
    }

    fn builtin() -> Self {
        Self {
            file: "",
            label: None,
            path: None,
            data: OnceLock::from(Some(Arc::new(ui_kit::CJK_EMBEDDED_TC.to_vec()))),
        }
    }
}

/// 一個候選字型：依序嘗試 `paths` 裡的完整路徑，第一個存在的就用。
struct FontCandidate {
    paths: Vec<PathBuf>,
    file: &'static str,
    label: &'static str,
}

/// 各系統要找的字型清單（只列位置，不檢查存在）。
fn font_candidates(os: Os, var: &impl Fn(&str) -> Option<OsString>) -> Vec<FontCandidate> {
    match os {
        Os::Windows => {
            let windir = var("WINDIR").filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("C:\\Windows"));
            let dir = windir.join("Fonts");
            FONT_LIST
                .iter()
                .map(|&(file, label)| FontCandidate { paths: vec![dir.join(file)], file, label })
                .collect()
        }
        Os::Mac => {
            let dirs: Vec<PathBuf> = ["/System/Library/Fonts", "/System/Library/Fonts/Supplemental", "/Library/Fonts"]
                .iter()
                .map(PathBuf::from)
                .collect();
            [
                ("Arial.ttf", "Arial"),
                ("Arial Bold.ttf", "Arial Bold"),
                ("Times New Roman.ttf", "Times New Roman"),
                ("Courier New.ttf", "Courier New"),
            ]
            .into_iter()
            .map(|(file, label)| FontCandidate { paths: dirs.iter().map(|d| d.join(file)).collect(), file, label })
            .collect()
        }
        Os::Linux => [
            ("truetype/dejavu/DejaVuSans.ttf", "DejaVu Sans"),
            ("opentype/noto/NotoSansCJK-Regular.ttc", "Noto Sans CJK"),
            ("truetype/liberation/LiberationSans-Regular.ttf", "Liberation Sans"),
        ]
        .into_iter()
        .map(|(rel, label)| FontCandidate {
            paths: vec![PathBuf::from("/usr/share/fonts").join(rel)],
            file: rel,
            label,
        })
        .collect(),
    }
}

/// 依候選清單挑出實際存在的字型，最後固定加上內建字型。`exists` 可替換，方便測試。
fn scan_text_fonts(os: Os, var: &impl Fn(&str) -> Option<OsString>, exists: impl Fn(&Path) -> bool) -> Vec<TextFont> {
    let mut out: Vec<TextFont> = Vec::new();
    for c in font_candidates(os, var) {
        if let Some(path) = c.paths.iter().find(|p| exists(p)) {
            out.push(TextFont::system(c.file, c.label, path.clone()));
        }
    }
    out.push(TextFont::builtin());
    out
}

/// 目前系統上可用的文字擠出字型；第一次呼叫時掃描，之後重複使用。最後一個一定是內建字型。
pub fn text_fonts() -> &'static [TextFont] {
    static FONTS: OnceLock<Vec<TextFont>> = OnceLock::new();
    FONTS.get_or_init(|| {
        let var = |k: &str| std::env::var_os(k);
        scan_text_fonts(current_os(), &var, |p| p.is_file())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// 用假的環境變數表代替真的環境，測試結果不受執行機器影響。
    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
        let map: HashMap<String, OsString> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), OsString::from(v)))
            .collect();
        move |k| map.get(k).cloned()
    }

    #[test]
    fn windows_uses_localappdata_like_before() {
        let got = config_dir(Os::Windows, env(&[("LOCALAPPDATA", "C:/Users/x/AppData/Local")]));
        assert_eq!(got, Some(PathBuf::from("C:/Users/x/AppData/Local").join("Drawing123D")));
    }

    #[test]
    fn windows_without_localappdata_is_none() {
        assert_eq!(config_dir(Os::Windows, env(&[("HOME", "/h")])), None);
    }

    #[test]
    fn mac_uses_application_support() {
        let got = config_dir(Os::Mac, env(&[("HOME", "/Users/x")]));
        assert_eq!(
            got,
            Some(PathBuf::from("/Users/x").join("Library").join("Application Support").join("Drawing123D"))
        );
    }

    #[test]
    fn linux_prefers_absolute_xdg_config_home() {
        // 絕對路徑要用當前系統能認得的寫法（Windows 的 "/cfg" 不算絕對路徑）
        let abs = std::env::temp_dir();
        let got = config_dir(Os::Linux, env(&[("XDG_CONFIG_HOME", abs.to_str().unwrap()), ("HOME", "/home/x")]));
        assert_eq!(got, Some(abs.join("drawing123d")));
    }

    #[test]
    fn linux_ignores_relative_xdg_config_home() {
        let got = config_dir(Os::Linux, env(&[("XDG_CONFIG_HOME", "relative/cfg"), ("HOME", "/home/x")]));
        assert_eq!(got, Some(PathBuf::from("/home/x").join(".config").join("drawing123d")));
    }

    #[test]
    fn linux_ignores_empty_xdg_config_home() {
        let got = config_dir(Os::Linux, env(&[("XDG_CONFIG_HOME", ""), ("HOME", "/home/x")]));
        assert_eq!(got, Some(PathBuf::from("/home/x").join(".config").join("drawing123d")));
    }

    #[test]
    fn linux_without_home_or_xdg_is_none() {
        assert_eq!(config_dir(Os::Linux, env(&[])), None);
    }

    #[test]
    fn mac_without_home_is_none() {
        assert_eq!(config_dir(Os::Mac, env(&[("LOCALAPPDATA", "C:/x")])), None);
    }

    #[test]
    fn windows_font_candidates_use_windir_then_default() {
        let c = font_candidates(Os::Windows, &env(&[("WINDIR", "D:\\W")]));
        assert_eq!(c.len(), FONT_LIST.len());
        assert_eq!(c[0].paths, vec![PathBuf::from("D:\\W").join("Fonts").join("msjh.ttc")]);
        let d = font_candidates(Os::Windows, &env(&[]));
        assert_eq!(d[0].paths, vec![PathBuf::from("C:\\Windows").join("Fonts").join("msjh.ttc")]);
    }

    #[test]
    fn scan_keeps_only_existing_fonts_and_ends_with_builtin() {
        // 假裝只有 Arial 與 Liberation 存在
        let fonts = scan_text_fonts(Os::Mac, &env(&[]), |p| p.ends_with("Arial.ttf"));
        let files: Vec<&str> = fonts.iter().map(|f| f.file).collect();
        assert_eq!(files, vec!["Arial.ttf", ""]);
        assert_eq!(fonts[0].label, Some("Arial"));
        assert_eq!(fonts.last().unwrap().label, None);
    }

    #[test]
    fn builtin_font_is_always_present_even_without_system_fonts() {
        let fonts = scan_text_fonts(Os::Linux, &env(&[]), |_| false);
        assert_eq!(fonts.len(), 1);
        let bytes = fonts[0].bytes().expect("內建字型應該有內容");
        assert!(bytes.len() > 1000);
    }

    #[test]
    fn linux_candidate_paths_are_full_file_paths() {
        let fonts = scan_text_fonts(Os::Linux, &env(&[]), |p| p.ends_with("DejaVuSans.ttf"));
        assert_eq!(fonts[0].file, "truetype/dejavu/DejaVuSans.ttf");
        assert_eq!(fonts[0].path.as_deref(), Some(Path::new("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf")));
    }
}
