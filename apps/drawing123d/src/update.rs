//! 自動更新（0.33.8）：啟動時檢查 GitHub 最新 Release，有新版先詢問。
//!
//! - 桌面：使用者同意後背景下載對應平台資產，驗證大小後啟動外部
//!   helper 程序，等本程式結束再解壓替換並重新啟動新版。
//! - WASM：檢查到新版只提示重新載入（service worker 會換新快取）。
//! - 檢查失敗（離線、限流）啟動時靜默，不打擾使用者；手動按
//!   「檢查更新」才顯示結果。略過的版本與自動檢查開關存設定檔。

use i18n::I18n;
use eframe::egui;
#[cfg(not(target_arch = "wasm32"))]
use sha2::{Digest, Sha256};
#[cfg(not(target_arch = "wasm32"))]
use std::io::{Read, Write};
#[cfg(not(target_arch = "wasm32"))]
use std::path::{Path, PathBuf};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::mpsc::{Receiver, Sender};

pub(crate) const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
const LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/droger613-wq/drawing123d/releases/latest";

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ReleaseInfo {
    pub version: String,
    pub page_url: String,
    pub asset_name: String,
    pub asset_url: String,
    pub asset_size: u64,
    /// 小寫十六進位；API 沒提供時為空字串（下載後拒絕安裝）。
    pub asset_sha256: String,
}

#[cfg(not(target_arch = "wasm32"))]
enum UpdateEvent {
    Checked(Result<Option<ReleaseInfo>, String>),
    Progress(u64, u64),
    Downloaded(Result<PathBuf, String>),
}

pub(crate) struct UpdateState {
    started: bool,
    manual: bool,
    checking: bool,
    #[cfg(not(target_arch = "wasm32"))]
    rx: Option<Receiver<UpdateEvent>>,
    prompt: Option<ReleaseInfo>,
    downloading: bool,
    progress: Option<(u64, u64)>,
    downloaded: Option<std::path::PathBuf>,
    error: Option<String>,
    auto_check: bool,
}

impl Default for UpdateState {
    fn default() -> Self {
        Self {
            started: false,
            manual: false,
            checking: false,
            #[cfg(not(target_arch = "wasm32"))]
            rx: None,
            prompt: None,
            downloading: false,
            progress: None,
            downloaded: None,
            error: None,
            auto_check: crate::load_setting("update_check")
                .map(|v| v != "0" && v != "false")
                .unwrap_or(true),
        }
    }
}

/// 解析 "v0.33.8" / "0.33.8" 成 (0,33,8)；格式不符回 None。
pub(crate) fn parse_version(text: &str) -> Option<(u64, u64, u64)> {
    let t = text.trim().trim_start_matches(['v', 'V']);
    let mut parts = t.split('.');
    let major: u64 = parts.next()?.parse().ok()?;
    let minor: u64 = parts.next()?.parse().ok()?;
    let patch_text = parts.next()?;
    let patch: u64 = patch_text
        .split(['-', '+'])
        .next()?
        .parse()
        .ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

pub(crate) fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_version(latest), parse_version(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

/// 目前平台要下載的資產檔名片段；WASM 不下載，回空字串。
fn platform_asset_marker() -> &'static str {
    #[cfg(all(not(target_arch = "wasm32"), target_os = "windows"))]
    {
        "windows-x86_64.zip"
    }
    #[cfg(all(not(target_arch = "wasm32"), target_os = "macos", target_arch = "aarch64"))]
    {
        "macos-arm64.dmg"
    }
    #[cfg(all(not(target_arch = "wasm32"), target_os = "macos", not(target_arch = "aarch64")))]
    {
        "macos-x86_64.app.zip"
    }
    #[cfg(all(not(target_arch = "wasm32"), target_os = "linux"))]
    {
        "linux-x86_64.tar.gz"
    }
    #[cfg(target_arch = "wasm32")]
    {
        ""
    }
    #[cfg(all(
        not(target_arch = "wasm32"),
        not(any(target_os = "windows", target_os = "macos", target_os = "linux"))
    ))]
    {
        ""
    }
}

/// 解析 GitHub releases/latest JSON；比目前版新才回 Some。
pub(crate) fn parse_release_json(text: &str, current: &str) -> Result<Option<ReleaseInfo>, String> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("release JSON: {e}"))?;
    let tag = value
        .get("tag_name")
        .and_then(|v| v.as_str())
        .ok_or("release JSON missing tag_name")?;
    let version = tag.trim_start_matches(['v', 'V']).to_string();
    if !is_newer(&version, current) {
        return Ok(None);
    }
    let page_url = value
        .get("html_url")
        .and_then(|v| v.as_str())
        .unwrap_or("https://github.com/droger613-wq/drawing123d/releases")
        .to_string();
    let marker = platform_asset_marker();
    let mut asset_name = String::new();
    let mut asset_url = String::new();
    let mut asset_size = 0u64;
    let mut asset_sha256 = String::new();
    if !marker.is_empty() {
        if let Some(assets) = value.get("assets").and_then(|v| v.as_array()) {
            for asset in assets {
                let name = asset.get("name").and_then(|v| v.as_str()).unwrap_or("");
                if name.ends_with(marker) {
                    asset_name = name.to_string();
                    asset_url = asset
                        .get("browser_download_url")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    asset_size = asset.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
                    asset_sha256 = asset
                        .get("digest")
                        .and_then(|v| v.as_str())
                        .and_then(crate::update_safety::parse_sha256_digest)
                        .unwrap_or_default();
                    break;
                }
            }
        }
    }
    Ok(Some(ReleaseInfo {
        version,
        page_url,
        asset_name,
        asset_url,
        asset_size,
        asset_sha256,
    }))
}

#[cfg(not(target_arch = "wasm32"))]
fn http_agent(timeout_secs: u64) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(timeout_secs)))
        .http_status_as_error(false)
        .build()
        .into()
}

#[cfg(not(target_arch = "wasm32"))]
fn fetch_latest() -> Result<Option<ReleaseInfo>, String> {
    let agent = http_agent(20);
    let mut resp = agent
        .get(LATEST_RELEASE_API)
        .header("accept", "application/vnd.github+json")
        .header(
            "user-agent",
            &format!("Drawing123D/{CURRENT_VERSION}"),
        )
        .call()
        .map_err(|e| e.to_string())?;
    let status = resp.status().as_u16();
    let text = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| e.to_string())?;
    if !(200..300).contains(&status) {
        return Err(format!("HTTP {status}"));
    }
    parse_release_json(&text, CURRENT_VERSION)
}

#[cfg(not(target_arch = "wasm32"))]
fn download_asset(info: &ReleaseInfo, tx: &Sender<UpdateEvent>) -> Result<PathBuf, String> {
    if info.asset_url.is_empty() || info.asset_name.is_empty() {
        return Err("no asset for this platform".to_string());
    }
    let dir = crate::platform::config_dir(crate::platform::current_os(), |k| {
        std::env::var_os(k)
    })
    .map(|d| d.join("update"))
    .unwrap_or_else(std::env::temp_dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let dest = dir.join(&info.asset_name);
    let part = dir.join(format!("{}.part", info.asset_name));
    let agent = http_agent(1800);
    let mut resp = agent
        .get(&info.asset_url)
        .header(
            "user-agent",
            &format!("Drawing123D/{CURRENT_VERSION}"),
        )
        .call()
        .map_err(|e| e.to_string())?;
    let status = resp.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(format!("HTTP {status}"));
    }
    let mut reader = resp.body_mut().as_reader();
    let mut file = std::fs::File::create(&part).map_err(|e| e.to_string())?;
    let mut done: u64 = 0;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        hasher.update(&buf[..n]);
        done += n as u64;
        let _ = tx.send(UpdateEvent::Progress(done, info.asset_size));
    }
    file.flush().map_err(|e| e.to_string())?;
    drop(file);
    if info.asset_size > 0 && done != info.asset_size {
        let _ = std::fs::remove_file(&part);
        return Err(format!("size mismatch: {done} != {}", info.asset_size));
    }
    let actual = format!("{:x}", hasher.finalize());
    if let Err(e) = crate::update_safety::check_sha256(&info.asset_sha256, &actual) {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    let _ = std::fs::remove_file(&dest);
    std::fs::rename(&part, &dest).map_err(|e| e.to_string())?;
    Ok(dest)
}

/// Linux 更新包裡同時有主程式（drawing123d-版號）與 drawing123d-cli，
/// 只能挑主程式；`find` 的輸出順序不固定，不能靠 `head -n 1` 碰運氣。
#[cfg(any(target_os = "linux", all(test, unix)))]
fn find_new_exe_command(work: &str) -> String {
    format!(
        "find {work} -type f \\( -name 'drawing123d' -o -name 'drawing123d-[0-9]*' \\) | head -n 1"
    )
}

/// 寫出 .ps1：Windows PowerShell 5.1 讀無 BOM 的檔案會用系統 ANSI 字碼頁，
/// 中文路徑變亂碼、整支腳本解析失敗（視窗隱藏，使用者只看到程式關掉沒更新），
/// 所以一律帶 UTF-8 BOM。
#[cfg(target_os = "windows")]
fn write_ps1(path: &Path, content: &str) -> std::io::Result<()> {
    let mut bytes = b"\xEF\xBB\xBF".to_vec();
    bytes.extend_from_slice(content.as_bytes());
    std::fs::write(path, bytes)
}

/// 啟動外部 helper：等本程式結束後解壓替換並重啟新版。
/// 失敗時回 Err，呼叫端改開下載檔讓使用者手動安裝，不假裝成功。
#[cfg(not(target_arch = "wasm32"))]
fn spawn_install_helper(package: &Path) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    #[cfg(target_os = "windows")]
    use crate::update_safety::ps_quote;
    #[cfg(unix)]
    use crate::update_safety::sh_quote;
    let pid = std::process::id();
    let work = package
        .parent()
        .map(|p| p.join("extracted"))
        .ok_or("package path")?;
    #[cfg(target_os = "windows")]
    {
        let exe_dir = exe.parent().ok_or("exe dir")?.to_path_buf();
        let script = package
            .parent()
            .ok_or("package dir")?
            .join("install-update.ps1");
        let ps = format!(
            "$ErrorActionPreference='Stop'\n\
             while (Get-Process -Id {pid} -ErrorAction SilentlyContinue) {{ Start-Sleep -Milliseconds 300 }}\n\
             if (Test-Path {work}) {{ Remove-Item {work} -Recurse -Force }}\n\
             Expand-Archive -LiteralPath {pkg} -DestinationPath {work} -Force\n\
             $newExe = Get-ChildItem {work} -Recurse -Filter '*.exe' | Where-Object {{ $_.BaseName -notlike '*-cli' }} | Select-Object -First 1\n\
             if (-not $newExe) {{ throw 'no exe in package' }}\n\
             Copy-Item (Join-Path $newExe.DirectoryName '*') {exe_dir} -Recurse -Force\n\
             Start-Process (Join-Path {exe_dir} $newExe.Name)\n",
            work = ps_quote(&work.display().to_string()),
            pkg = ps_quote(&package.display().to_string()),
            exe_dir = ps_quote(&exe_dir.display().to_string()),
        );
        write_ps1(&script, &ps).map_err(|e| e.to_string())?;
        std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-WindowStyle",
                "Hidden",
                "-File",
            ])
            .arg(&script)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        // 目前 .app bundle：exe 在 Contents/MacOS/ 底下往上三層
        let app_bundle = exe
            .ancestors()
            .nth(3)
            .filter(|p| p.extension().is_some_and(|e| e == "app"))
            .map(|p| p.to_path_buf());
        let Some(app_bundle) = app_bundle else {
            return Err("not running from an .app bundle".to_string());
        };
        let script = package
            .parent()
            .ok_or("package dir")?
            .join("install-update.sh");
        let sh = format!(
            "#!/bin/sh\nset -e\n\
             while kill -0 {pid} 2>/dev/null; do sleep 0.3; done\n\
             rm -rf {work} && mkdir -p {work}\n\
             case {pkg} in\n\
             *.dmg) MNT=$(mktemp -d); hdiutil attach {pkg} -nobrowse -mountpoint \"$MNT\" >/dev/null; cp -R \"$MNT\"/*.app {work}/; hdiutil detach \"$MNT\" >/dev/null ;;\n\
             *) ditto -x -k {pkg} {work} ;;\n\
             esac\n\
             NEW_APP=$(find {work} -maxdepth 2 -name '*.app' | head -n 1)\n\
             [ -n \"$NEW_APP\" ] || exit 1\n\
             rm -rf {app}\n\
             cp -R \"$NEW_APP\" {app}\n\
             xattr -dr com.apple.quarantine {app} 2>/dev/null || true\n\
             open {app}\n",
            work = sh_quote(&work.display().to_string()),
            pkg = sh_quote(&package.display().to_string()),
            app = sh_quote(&app_bundle.display().to_string()),
        );
        std::fs::write(&script, sh).map_err(|e| e.to_string())?;
        std::process::Command::new("sh")
            .arg(&script)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    #[cfg(target_os = "linux")]
    {
        let exe_dir = exe.parent().ok_or("exe dir")?.to_path_buf();
        let script = package
            .parent()
            .ok_or("package dir")?
            .join("install-update.sh");
        let sh = format!(
            "#!/bin/sh\nset -e\n\
             while kill -0 {pid} 2>/dev/null; do sleep 0.3; done\n\
             rm -rf {work} && mkdir -p {work}\n\
             tar -xzf {pkg} -C {work}\n\
             NEW_EXE=$({find})\n\
             [ -n \"$NEW_EXE\" ] || exit 1\n\
             cp -R \"$(dirname \"$NEW_EXE\")\"/. {exe_dir}/\n\
             chmod +x {exe_dir}/\"$(basename \"$NEW_EXE\")\"\n\
             nohup {exe_dir}/\"$(basename \"$NEW_EXE\")\" >/dev/null 2>&1 &\n",
            find = find_new_exe_command(&sh_quote(&work.display().to_string())),
            work = sh_quote(&work.display().to_string()),
            pkg = sh_quote(&package.display().to_string()),
            exe_dir = sh_quote(&exe_dir.display().to_string()),
        );
        std::fs::write(&script, sh).map_err(|e| e.to_string())?;
        std::process::Command::new("sh")
            .arg(&script)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        let _ = (exe, pid, work);
        Err("unsupported platform".to_string())
    }
}


/// 自動更新唯讀 core：語系參照＋文件 dirty 蒸餾值（下載/安裝前檢查）。
/// 更新模組只碰 UpdateState，狀態列與關閉確認走出口。
pub(crate) struct UpdateCore<'a> {
    pub(crate) i18n: &'a I18n,
    pub(crate) dirty: bool,
}

pub(crate) enum UpdateExit {
    SetOk(String),
    SetErr(String),
    /// 安裝 helper 已啟動：adapter 設 close_confirmed（視窗關閉指令在 ctx 內送）。
    ConfirmClose,
}

pub(crate) struct UpdateCtx<'a> {
    pub(crate) state: &'a mut UpdateState,
    pub(crate) core: UpdateCore<'a>,
    pub(crate) exits: &'a mut Vec<UpdateExit>,
}

impl<'a> UpdateCtx<'a> {

    fn tr(&self, key: &'a str) -> &'a str {
        self.core.i18n.t(key)
    }
    fn tr_args(&self, key: &str, args: &[(&str, &str)]) -> String {
        self.core.i18n.t_args(key, args)
    }
    fn set_ok(&mut self, msg: impl Into<String>) {
        self.exits.push(UpdateExit::SetOk(msg.into()));
    }
    fn set_err(&mut self, msg: impl Into<String>) {
        self.exits.push(UpdateExit::SetErr(msg.into()));
    }

    /// 第一幀呼叫：自動檢查開著才在背景查新版（不擋啟動）。
    pub(crate) fn update_startup_tick(&mut self, ctx: &egui::Context) {
        if self.state.started {
            return;
        }
        self.state.started = true;
        if self.state.auto_check {
            self.start_update_check(ctx, false);
        }
    }

    pub(crate) fn start_update_check(&mut self, ctx: &egui::Context, manual: bool) {
        if self.state.checking || self.state.downloading {
            return;
        }
        self.state.checking = true;
        self.state.manual = manual;
        self.state.error = None;
        #[cfg(not(target_arch = "wasm32"))]
        {
            let (tx, rx) = std::sync::mpsc::channel();
            let ctx2 = ctx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(UpdateEvent::Checked(fetch_latest()));
                ctx2.request_repaint();
            });
            self.state.rx = Some(rx);
        }
        #[cfg(target_arch = "wasm32")]
        {
            crate::web::fetch_latest_release(ctx.clone(), LATEST_RELEASE_API);
        }
    }

    fn handle_checked(&mut self, result: Result<Option<ReleaseInfo>, String>) {
        self.state.checking = false;
        match result {
            Ok(Some(info)) => {
                let skipped = crate::load_setting("update_skip_version");
                if !self.state.manual && skipped.as_deref() == Some(info.version.as_str()) {
                    return;
                }
                self.state.prompt = Some(info);
            }
            Ok(None) => {
                if self.state.manual {
                    let msg = self
                        .tr_args(
                            "dialog.update.up_to_date",
                            &[("version", CURRENT_VERSION)],
                        );
                    self.set_ok(msg);
                }
            }
            Err(e) => {
                if self.state.manual {
                    let msg = self.tr_args("dialog.update.check_failed", &[("error", &e)]);
                    self.set_err(msg);
                }
            }
        }
        self.state.manual = false;
    }

    /// WASM fetch 回來時由 main 的 WebAction 分流呼叫。
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn update_checked_web(&mut self, result: Result<String, String>) {
        let parsed = result.and_then(|text| parse_release_json(&text, CURRENT_VERSION));
        self.handle_checked(parsed);
    }

    pub(crate) fn update_poll(&mut self, ctx: &egui::Context) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(rx) = &self.state.rx else { return };
            loop {
                match rx.try_recv() {
                    Ok(UpdateEvent::Checked(result)) => {
                        self.state.rx = None;
                        self.handle_checked(result);
                        return;
                    }
                    Ok(UpdateEvent::Progress(done, total)) => {
                        self.state.progress = Some((done, total));
                        ctx.request_repaint();
                    }
                    Ok(UpdateEvent::Downloaded(result)) => {
                        self.state.rx = None;
                        self.state.downloading = false;
                        match result {
                            Ok(path) => {
                                self.state.downloaded = Some(path);
                            }
                            Err(e) => {
                                self.state.error = Some(e);
                            }
                        }
                        return;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => return,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        self.state.rx = None;
                        self.state.checking = false;
                        self.state.downloading = false;
                        return;
                    }
                }
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = ctx;
        }
    }

    // dirty 檢查用 core 蒸餾值：對話框開啟期間文件不會被改，
    // 與原版即時讀 dirty() 結果相同；安裝順序（helper→關閉確認→Close）
    // 由出口佇列順序保證。
    fn start_download(&mut self, ctx: &egui::Context) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(info) = self.state.prompt.clone() else {
                return;
            };
            if info.asset_url.is_empty() {
                let msg = self.tr("dialog.update.no_asset").to_owned();
                self.set_err(msg);
                return;
            }
            self.state.downloading = true;
            self.state.error = None;
            self.state.progress = Some((0, info.asset_size));
            let (tx, rx) = std::sync::mpsc::channel();
            let ctx2 = ctx.clone();
            std::thread::spawn(move || {
                let result = download_asset(&info, &tx);
                let _ = tx.send(UpdateEvent::Downloaded(result));
                ctx2.request_repaint();
            });
            self.state.rx = Some(rx);
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = ctx;
        }
    }

    /// 有新版時詢問是否自動更新；下載中顯示進度；下載完詢問重啟安裝。
    pub(crate) fn update_dialog_ui(&mut self, ctx: &egui::Context) {
        if self.state.prompt.is_none() && self.state.error.is_none() {
            return;
        }
        let info = self.state.prompt.clone();
        let mut action = "";
        egui::Modal::new(egui::Id::unique("update_dialog")).show(ctx, |ui| {
            ui.set_width(400.0);
            ui.label(
                egui::RichText::new(self.tr("dialog.update.title"))
                    .strong()
                    .size(15.0),
            );
            if let Some(info) = &info {
                ui.label(self.tr_args(
                    "dialog.update.available",
                    &[
                        ("version", &info.version),
                        ("current", CURRENT_VERSION),
                    ],
                ));
                ui.hyperlink_to(self.tr("dialog.update.release_notes"), &info.page_url);
            }
            if let Some(error) = &self.state.error {
                ui.label(
                    egui::RichText::new(self.tr_args(
                        "dialog.update.failed",
                        &[("error", error)],
                    ))
                    .color(egui::Color32::from_rgb(190, 40, 40)),
                );
            }
            if self.state.downloading {
                let (done, total) = self.state.progress.unwrap_or((0, 0));
                let frac = if total > 0 {
                    done as f32 / total as f32
                } else {
                    0.0
                };
                ui.add(egui::ProgressBar::new(frac).show_percentage());
                ui.label(self.tr("dialog.update.downloading"));
                return;
            }
            if self.state.downloaded.is_some() {
                ui.label(self.tr("dialog.update.ready"));
                ui.horizontal(|ui| {
                    if ui.button(self.tr("dialog.update.restart_install")).clicked() {
                        action = "install";
                    }
                    if ui.button(self.tr("dialog.update.later")).clicked() {
                        action = "later";
                    }
                });
                return;
            }
            ui.horizontal(|ui| {
                #[cfg(target_arch = "wasm32")]
                {
                    if ui.button(self.tr("dialog.update.reload")).clicked() {
                        action = "reload";
                    }
                }
                #[cfg(not(target_arch = "wasm32"))]
                {
                    if ui.button(self.tr("dialog.update.update_now")).clicked() {
                        action = "download";
                    }
                }
                if ui.button(self.tr("dialog.update.later")).clicked() {
                    action = "later";
                }
                if ui.button(self.tr("dialog.update.skip")).clicked() {
                    action = "skip";
                }
            });
            let mut auto = self.state.auto_check;
            if ui
                .checkbox(&mut auto, self.tr("dialog.update.auto_check"))
                .changed()
            {
                action = if auto { "auto_on" } else { "auto_off" };
            }
        });
        match action {
            "download" => {
                if self.core.dirty {
                    let msg = self.tr("dialog.update.save_first").to_owned();
                    self.set_err(msg);
                } else {
                    self.start_download(ctx);
                }
            }
            "install" => {
                #[cfg(not(target_arch = "wasm32"))]
                {
                    if self.core.dirty {
                        let msg = self.tr("dialog.update.save_first").to_owned();
                        self.set_err(msg);
                    } else if let Some(path) = self.state.downloaded.clone() {
                        match spawn_install_helper(&path) {
                            Ok(()) => {
                                self.exits.push(UpdateExit::ConfirmClose);
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                            Err(e) => {
                                let msg = self.tr_args(
                                    "dialog.update.install_failed",
                                    &[("error", &e), ("path", &path.display().to_string())],
                                );
                                self.set_err(msg);
                            }
                        }
                    }
                }
            }
            "reload" => {
                #[cfg(target_arch = "wasm32")]
                crate::web::reload_page();
            }
            "later" => {
                self.state.prompt = None;
                self.state.error = None;
                self.state.downloaded = None;
            }
            "skip" => {
                if let Some(info) = &self.state.prompt {
                    crate::save_setting("update_skip_version", &info.version);
                }
                self.state.prompt = None;
                self.state.error = None;
            }
            "auto_on" | "auto_off" => {
                self.state.auto_check = action == "auto_on";
                crate::save_setting(
                    "update_check",
                    if self.state.auto_check { "1" } else { "0" },
                );
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_compare() {
        assert!(is_newer("0.33.8", "0.33.6"));
        assert!(is_newer("v0.34.0", "0.33.9"));
        assert!(!is_newer("0.33.6", "0.33.6"));
        assert!(!is_newer("0.33.5", "0.33.6"));
        assert!(!is_newer("garbage", "0.33.6"));
    }

    #[test]
    fn parse_release_picks_newer_only() {
        let json = r#"{"tag_name":"v0.33.8","html_url":"https://example.invalid/r","assets":[{"name":"drawing123d-0.33.8-windows-x86_64.zip","browser_download_url":"https://example.invalid/a.zip","size":123}]}"#;
        let info = parse_release_json(json, "0.33.6").unwrap().unwrap();
        assert_eq!(info.version, "0.33.8");
        assert!(info.asset_sha256.is_empty());
        assert!(parse_release_json(json, "0.33.8").unwrap().is_none());
        assert!(parse_release_json("{}", "0.33.6").is_err());
    }

    /// 迴歸：更新包裡的 CLI 不可被當成主程式安裝啟動。
    #[cfg(unix)]
    #[test]
    fn new_exe_search_skips_cli() {
        let root = std::env::temp_dir().join(format!("d123-findexe-{}", std::process::id()));
        let pkg = root.join("drawing123d-9.9.9-linux-x86_64");
        std::fs::create_dir_all(&pkg).unwrap();
        for name in ["drawing123d-cli", "drawing123d-9.9.9", "THIRD_PARTY_NOTICES.md"] {
            std::fs::write(pkg.join(name), "x").unwrap();
        }
        let out = std::process::Command::new("sh")
            .arg("-c")
            .arg(find_new_exe_command(&crate::update_safety::sh_quote(
                &root.display().to_string(),
            )))
            .output()
            .unwrap();
        let found = String::from_utf8(out.stdout).unwrap();
        assert!(found.trim_end().ends_with("/drawing123d-9.9.9"), "{found}");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// 迴歸：中文與單引號路徑的腳本要能被 Windows PowerShell 5.1 正確解析與執行。
    #[cfg(target_os = "windows")]
    #[test]
    fn ps1_with_non_ascii_path_runs_in_windows_powershell() {
        let dir = std::env::temp_dir().join(format!("d123-更新測試 O'Brien-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("install-update.ps1");
        let marker = dir.join("完成.txt");
        let ps = format!(
            "$ErrorActionPreference='Stop'\nSet-Content -LiteralPath {} -Value ok\n",
            crate::update_safety::ps_quote(&marker.display().to_string())
        );
        write_ps1(&script, &ps).unwrap();
        let status = std::process::Command::new("powershell")
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(&script)
            .status()
            .unwrap();
        assert!(status.success());
        assert!(marker.exists(), "腳本沒有在中文路徑寫出檔案");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
