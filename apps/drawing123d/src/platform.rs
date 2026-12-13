//! 平台差異集中在這裡；判斷邏輯寫成可傳入系統種類與環境變數的函式，任何平台都能測。

use geom::text::FONT_LIST;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, RwLock};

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

/// 文字擠出可用的字型。`file` 是識別用的檔名（內建字型為空字串）；`label` 是顯示名稱，
/// 內建字型是 `None`，由呼叫端查翻譯。系統字型內容第一次要用時才讀檔，避免啟動時
/// 讀取幾十 MB；使用者載入的字型檔（桌面選檔／WASM 上傳）內容直接存在記憶體，
/// 不寫入 .d123，關閉程式即消失。
pub struct TextFont {
    pub file: String,
    pub label: Option<String>,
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

    fn system(file: String, label: String, path: PathBuf) -> Self {
        Self { file, label: Some(label), path: Some(path), data: OnceLock::new() }
    }

    fn builtin() -> Self {
        Self {
            file: String::new(),
            label: None,
            path: None,
            data: OnceLock::from(Some(Arc::new(ui_kit::CJK_EMBEDDED_TC.to_vec()))),
        }
    }

    /// 使用者載入的字型檔：顯示名稱取檔名去副檔名，內容直接存記憶體。
    fn uploaded(file: String, bytes: Vec<u8>) -> Self {
        let label = Path::new(&file)
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(&file)
            .to_owned();
        Self {
            file,
            label: Some(label),
            path: None,
            data: OnceLock::from(Some(Arc::new(bytes))),
        }
    }
}

/// 已知字型的顯示名稱與優先順序（各系統）：全掃系統字型資料夾
/// 之後，這些排在最前面並用友善名稱（例如 Windows 預設第一支
/// 微軟正黑體、macOS Arial、Linux DejaVu Sans），其餘字型以
/// 檔名（去副檔名）為顯示名稱、依名稱排序接在後面。
/// Windows 的已知清單就是 `geom::text::FONT_LIST`（舊版白名單，
/// 現在只作優先排序與命名，不再限制掃描範圍）。
fn known_fonts(os: Os) -> Vec<(&'static str, &'static str)> {
    match os {
        Os::Windows => FONT_LIST.to_vec(),
        Os::Mac => vec![
            ("Arial.ttf", "Arial"),
            ("Arial Bold.ttf", "Arial Bold"),
            ("Times New Roman.ttf", "Times New Roman"),
            ("Courier New.ttf", "Courier New"),
        ],
        Os::Linux => vec![
            ("DejaVuSans.ttf", "DejaVu Sans"),
            ("NotoSansCJK-Regular.ttc", "Noto Sans CJK"),
            ("LiberationSans-Regular.ttf", "Liberation Sans"),
        ],
    }
}

/// 各系統要全掃的字型資料夾（遞迴）：
/// - Windows：`%WINDIR%\Fonts`（缺 WINDIR 退回 `C:\Windows\Fonts`）
///   ＋使用者字型 `%LOCALAPPDATA%\Microsoft\Windows\Fonts`
///   （Windows 10 起「為我安裝」的字型放這裡，不掃會漏）。
/// - macOS：`/System/Library/Fonts`（含 Supplemental 子夾）、
///   `/Library/Fonts`、`~/Library/Fonts`。
/// - Linux：`/usr/share/fonts`、`/usr/local/share/fonts`、
///   `~/.local/share/fonts`、`~/.fonts`。
fn font_dirs(os: Os, var: &impl Fn(&str) -> Option<OsString>) -> Vec<PathBuf> {
    let non_empty = |k: &str| var(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    match os {
        Os::Windows => {
            let windir = non_empty("WINDIR").unwrap_or_else(|| PathBuf::from("C:\\Windows"));
            let mut dirs = vec![windir.join("Fonts")];
            if let Some(local) = non_empty("LOCALAPPDATA") {
                dirs.push(local.join("Microsoft").join("Windows").join("Fonts"));
            }
            dirs
        }
        Os::Mac => {
            let mut dirs = vec![
                PathBuf::from("/System/Library/Fonts"),
                PathBuf::from("/Library/Fonts"),
            ];
            if let Some(home) = non_empty("HOME") {
                dirs.push(home.join("Library").join("Fonts"));
            }
            dirs
        }
        Os::Linux => {
            let mut dirs = vec![
                PathBuf::from("/usr/share/fonts"),
                PathBuf::from("/usr/local/share/fonts"),
            ];
            if let Some(home) = non_empty("HOME") {
                dirs.push(home.join(".local").join("share").join("fonts"));
                dirs.push(home.join(".fonts"));
            }
            dirs
        }
    }
}

/// 可用的字型副檔名（ttf-parser 能解析）：`.ttf`／`.otf`／`.ttc`
/// （大小寫不敏感）。`.fon`／`.woff` 等不支援，不列入。
/// `.ttc` 只取第一面（`Face::parse(bytes, 0)`，與既有行為相同），
/// 集合內其他字面不另外列出。
fn is_font_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| {
            e.eq_ignore_ascii_case("ttf")
                || e.eq_ignore_ascii_case("otf")
                || e.eq_ignore_ascii_case("ttc")
        })
}

/// 把掃到的字型檔路徑整理成清單：過濾副檔名、同檔名（大小寫
/// 不敏感）去重保留先掃到的（系統資料夾優先於使用者資料夾）、
/// 已知字型依 `known_fonts` 順序排前面並用友善名稱，其餘以
/// 檔名去副檔名為名稱、依名稱（大小寫不敏感）排序。
/// 純函式，方便測試；不讀檔案內容（內容第一次用時才讀）。
fn collect_text_fonts(os: Os, paths: Vec<PathBuf>) -> Vec<TextFont> {
    let known = known_fonts(os);
    let mut seen: Vec<String> = Vec::new();
    let mut found: Vec<(String, PathBuf)> = Vec::new();
    for path in paths {
        if !is_font_file(&path) {
            continue;
        }
        let Some(file) = path.file_name().and_then(|n| n.to_str()).map(str::to_owned) else {
            continue;
        };
        let key = file.to_lowercase();
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        found.push((file, path));
    }
    let mut out: Vec<TextFont> = Vec::new();
    for (file, label) in &known {
        if let Some(i) = found.iter().position(|(f, _)| f.eq_ignore_ascii_case(file)) {
            let (file, path) = found.remove(i);
            out.push(TextFont::system(file, (*label).to_owned(), path));
        }
    }
    found.sort_by(|a, b| {
        a.0.to_lowercase()
            .cmp(&b.0.to_lowercase())
            .then_with(|| a.0.cmp(&b.0))
    });
    for (file, path) in found {
        let label = Path::new(&file)
            .file_stem()
            .and_then(|stem| stem.to_str())
            .filter(|stem| !stem.is_empty())
            .unwrap_or(&file)
            .to_owned();
        out.push(TextFont::system(file, label, path));
    }
    out
}

/// 遞迴列出資料夾下的所有檔案（讀不到的資料夾／子夾跳過）。
/// WASM 沒有檔案系統，`read_dir` 失敗回空清單，只剩內建字型。
fn list_font_files(dirs: &[PathBuf]) -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, out);
            } else {
                out.push(path);
            }
        }
    }
    let mut out = Vec::new();
    for dir in dirs {
        walk(dir, &mut out);
    }
    out
}

/// 全掃系統字型資料夾挑出可用字型，最後固定加上內建字型。
/// `list` 可替換，方便測試（正式路徑用 `list_font_files`）。
fn scan_text_fonts(
    os: Os,
    var: &impl Fn(&str) -> Option<OsString>,
    list: impl Fn(&[PathBuf]) -> Vec<PathBuf>,
) -> Vec<TextFont> {
    let mut out = collect_text_fonts(os, list(&font_dirs(os, var)));
    out.push(TextFont::builtin());
    out
}

fn font_list() -> &'static RwLock<Vec<Arc<TextFont>>> {
    static FONTS: OnceLock<RwLock<Vec<Arc<TextFont>>>> = OnceLock::new();
    FONTS.get_or_init(|| {
        let var = |k: &str| std::env::var_os(k);
        RwLock::new(scan_text_fonts(current_os(), &var, list_font_files).into_iter().map(Arc::new).collect())
    })
}

/// 目前可用的文字擠出字型快照（系統字型＋內建字型＋使用者載入的字型）。
/// 回傳快照而非借用，清單可在執行中加入上傳字型而不影響已取得的參照；
/// 內建字型以 `file` 為空字串識別，不保證在最後（上傳字型接在後面，
/// 既有索引不位移）。
pub fn text_fonts() -> Vec<Arc<TextFont>> {
    font_list().read().map(|g| g.clone()).unwrap_or_default()
}

/// 把使用者載入的字型檔加入清單，回傳它在清單中的索引。
/// 同檔名再載入視為更新同一支字型（原地換內容，索引不變）。
/// 呼叫端應先驗證內容可解析（`geom::text::font_parseable`）。
pub fn add_uploaded_font(file: String, bytes: Vec<u8>) -> usize {
    let mut guard = font_list().write().unwrap_or_else(|e| e.into_inner());
    insert_uploaded(&mut guard, TextFont::uploaded(file, bytes))
}

/// `add_uploaded_font` 的清單邏輯（抽出來方便測試，不碰全域狀態）。
fn insert_uploaded(fonts: &mut Vec<Arc<TextFont>>, font: TextFont) -> usize {
    if let Some(i) = fonts.iter().position(|f| !f.file.is_empty() && f.file == font.file) {
        fonts[i] = Arc::new(font);
        return i;
    }
    fonts.push(Arc::new(font));
    fonts.len() - 1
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
    fn windows_font_dirs_use_windir_and_user_fonts() {
        let dirs = font_dirs(
            Os::Windows,
            &env(&[("WINDIR", "D:\\W"), ("LOCALAPPDATA", "C:\\Users\\x\\AppData\\Local")]),
        );
        assert_eq!(
            dirs,
            vec![
                PathBuf::from("D:\\W").join("Fonts"),
                PathBuf::from("C:\\Users\\x\\AppData\\Local")
                    .join("Microsoft")
                    .join("Windows")
                    .join("Fonts"),
            ]
        );
        // 缺環境變數：退回 C:\\Windows\\Fonts，不加使用者資料夾
        let d = font_dirs(Os::Windows, &env(&[]));
        assert_eq!(d, vec![PathBuf::from("C:\\Windows").join("Fonts")]);
    }

    #[test]
    fn mac_and_linux_font_dirs_cover_system_and_user() {
        let mac = font_dirs(Os::Mac, &env(&[("HOME", "/Users/x")]));
        assert_eq!(
            mac,
            vec![
                PathBuf::from("/System/Library/Fonts"),
                PathBuf::from("/Library/Fonts"),
                PathBuf::from("/Users/x/Library/Fonts"),
            ]
        );
        let linux = font_dirs(Os::Linux, &env(&[("HOME", "/home/x")]));
        assert_eq!(
            linux,
            vec![
                PathBuf::from("/usr/share/fonts"),
                PathBuf::from("/usr/local/share/fonts"),
                PathBuf::from("/home/x/.local/share/fonts"),
                PathBuf::from("/home/x/.fonts"),
            ]
        );
    }

    #[test]
    fn scan_lists_all_font_files_not_just_whitelist() {
        // 模擬 Windows Fonts 資料夾：白名單外字型也要列出，
        // .fon 等不支援副檔名過濾、同檔名去重、已知字型排前面
        let listing = vec![
            PathBuf::from("C:/Windows/Fonts/segoeui.ttf"),
            PathBuf::from("C:/Windows/Fonts/msjh.ttc"),
            PathBuf::from("C:/Windows/Fonts/arial.ttf"),
            PathBuf::from("C:/Windows/Fonts/DFKai-SB.ttf"),
            PathBuf::from("C:/Windows/Fonts/vgasys.fon"),
            PathBuf::from("C:/Windows/Fonts/cambria.ttc"),
            PathBuf::from("C:/Users/x/AppData/Local/Microsoft/Windows/Fonts/SEGOEUI.TTF"),
            PathBuf::from("C:/Windows/Fonts/MyFont.OTF"),
        ];
        let fonts = scan_text_fonts(Os::Windows, &env(&[]), |_| listing.clone());
        let files: Vec<&str> = fonts.iter().map(|f| f.file.as_str()).collect();
        assert_eq!(
            files,
            vec![
                "msjh.ttc",   // 已知優先（微軟正黑體，預設第一支）
                "arial.ttf",  // 已知優先（Arial）
                "cambria.ttc",
                "DFKai-SB.ttf",
                "MyFont.OTF",
                "segoeui.ttf", // 使用者資料夾同名大寫版被去重
                "",            // 內建字型固定最後
            ]
        );
        assert_eq!(fonts[0].label.as_deref(), Some("微軟正黑體"));
        assert_eq!(fonts[1].label.as_deref(), Some("Arial"));
        assert_eq!(fonts[2].label.as_deref(), Some("cambria"));
        assert_eq!(fonts[4].label.as_deref(), Some("MyFont"));
        assert_eq!(fonts.last().unwrap().label, None);
    }

    #[test]
    fn builtin_font_is_always_present_even_without_system_fonts() {
        let fonts = scan_text_fonts(Os::Linux, &env(&[]), |_| Vec::new());
        assert_eq!(fonts.len(), 1);
        let bytes = fonts[0].bytes().expect("內建字型應該有內容");
        assert!(bytes.len() > 1000);
    }

    #[test]
    fn linux_known_fonts_first_with_friendly_labels() {
        let listing = vec![
            PathBuf::from("/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf"),
            PathBuf::from("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"),
            PathBuf::from("/home/x/.fonts/Custom.ttf"),
        ];
        let fonts = scan_text_fonts(Os::Linux, &env(&[("HOME", "/home/x")]), |_| listing.clone());
        let labels: Vec<Option<&str>> = fonts.iter().map(|f| f.label.as_deref()).collect();
        assert_eq!(labels, vec![Some("DejaVu Sans"), Some("Liberation Sans"), Some("Custom"), None]);
        assert_eq!(
            fonts[0].path.as_deref(),
            Some(Path::new("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"))
        );
    }

    #[test]
    fn uploaded_font_keeps_bytes_in_memory_and_label_from_stem() {
        let f = TextFont::uploaded("My Font.otf".into(), vec![1, 2, 3]);
        assert_eq!(f.file, "My Font.otf");
        assert_eq!(f.label.as_deref(), Some("My Font"));
        assert_eq!(f.bytes().unwrap().as_slice(), &[1, 2, 3][..]);
        assert!(f.path.is_none(), "上傳字型不綁路徑、不寫入專案檔");
    }

    #[test]
    fn insert_uploaded_appends_after_builtin_without_shifting_indices() {
        let mut fonts: Vec<Arc<TextFont>> = vec![Arc::new(TextFont::builtin())];
        let i = insert_uploaded(&mut fonts, TextFont::uploaded("a.ttf".into(), vec![9]));
        assert_eq!(i, 1);
        assert_eq!(fonts.len(), 2);
        assert!(fonts[0].file.is_empty(), "內建字型索引不位移");
        assert_eq!(fonts[1].bytes().unwrap().as_slice(), &[9][..]);
    }

    #[test]
    fn insert_uploaded_same_name_replaces_in_place() {
        let mut fonts: Vec<Arc<TextFont>> = vec![Arc::new(TextFont::builtin())];
        let i = insert_uploaded(&mut fonts, TextFont::uploaded("a.ttf".into(), vec![1]));
        let j = insert_uploaded(&mut fonts, TextFont::uploaded("a.ttf".into(), vec![2, 2]));
        assert_eq!(i, j);
        assert_eq!(fonts.len(), 2, "同檔名不重複加入");
        assert_eq!(fonts[j].bytes().unwrap().as_slice(), &[2, 2][..]);
    }
}
