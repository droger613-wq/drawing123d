mod cli;
mod output;

use automation::{
    Api, ApiError, Code, CollisionArgs, ExportArgs, FramesArgs, InfoArgs, LintArgs, MaterialAction,
    ApiResult, MaterialArgs, ModelArgs, NewArgs, OpsArgs, Paths, PhysicsArgs, QueryArgs, RunArgs,
    ScheduleArgs, SectionArgs, SnapshotArgs,
};
use std::process::ExitCode;

fn main() -> ExitCode {
    // 擬真算繪：有 GPU 用 GPU（第一次算圖才建立裝置），沒有或失敗退回 CPU
    pathtrace_gpu::install();
    let args: Vec<String> = std::env::args().collect();
    let wants_json = args.iter().any(|a| a == "--json");
    let matches = match cli::command().try_get_matches_from(&args) {
        Ok(m) => m,
        Err(e) => {
            // 說明與版本走標準輸出、結束碼 0；用法錯誤結束碼 2
            if !e.use_stderr() {
                let _ = e.print();
                return ExitCode::SUCCESS;
            }
            if wants_json {
                return output::finish(true, "", Err(ApiError::new(Code::Usage, e.to_string())));
            }
            let _ = e.print();
            return ExitCode::from(Code::Usage.exit_code());
        }
    };
    let json = matches.get_flag("json");
    let Some((name, m)) = matches.subcommand() else {
        return ExitCode::from(Code::Usage.exit_code());
    };
    if name == "mcp" {
        return run_mcp(m.get_one::<String>("root").cloned());
    }
    let mut api = Api::new(Paths::unrestricted());
    let result = if is_basic_command(name) {
        dispatch_basic(&mut api, m, name)
    } else if is_check_command(name) {
        dispatch_check(&mut api, m, name)
    } else if is_output_command(name) {
        dispatch_output(&mut api, m, name)
    } else if is_anim_command(name) {
        dispatch_anim(&mut api, m, name)
    } else {
        dispatch_rest(&mut api, m, name)
    };
    // lint 的結束碼看報告內容：error 級非 0，--strict 時 warning 也非 0。
    // 報告本身照常輸出（JSON 外殼 ok 仍為 true，問題在 data.summary）。
    let lint_failed = name == "lint"
        && result.as_ref().is_ok_and(|data| {
            let errors = data["summary"]["errors"].as_u64().unwrap_or(0);
            let warnings = data["summary"]["warnings"].as_u64().unwrap_or(0);
            errors > 0 || (m.get_flag("strict") && warnings > 0)
        });
    let collision_failed = name == "collision"
        && m.get_flag("strict")
        && result.as_ref().is_ok_and(|data| {
            data["summary"]["interference"].as_u64().unwrap_or(0) > 0
                || data["summary"]["contacts"].as_u64().unwrap_or(0) > 0
                || data["summary"]["undetermined"].as_u64().unwrap_or(0) > 0
        });
    let code = output::finish(json, name, result);
    if lint_failed || collision_failed {
        ExitCode::from(1)
    } else {
        code
    }
}

// 指令分派依群組拆分；predicate 清單必須與對應 dispatch 的 arm 同步，
// 漏加的指令會落到 dispatch_rest 回 unsupported，不會默默被吞掉。
fn is_basic_command(name: &str) -> bool {
    matches!(name, "new" | "info" | "run" | "query")
}

fn is_check_command(name: &str) -> bool {
    matches!(name, "lint" | "section" | "schedule" | "model" | "ops")
}

fn is_output_command(name: &str) -> bool {
    matches!(name, "export" | "snapshot")
}

fn is_anim_command(name: &str) -> bool {
    matches!(name, "frames" | "collision")
}

fn dispatch_basic(api: &mut Api, m: &clap::ArgMatches, name: &str) -> ApiResult {
    let text = |key: &str| m.get_one::<String>(key).cloned().unwrap_or_default();
    match name {
        "new" => api.create(&NewArgs {
            file: text("file"),
            force: m.get_flag("force"),
        }),
        "info" => api.info(&InfoArgs { file: text("file") }),
        "run" => read_ops(&text("ops")).and_then(|ops| {
            api.run(&RunArgs {
                file: text("file"),
                ops,
                out: m.get_one::<String>("out").cloned(),
                in_place: m.get_flag("in_place"),
                dry_run: m.get_flag("dry_run"),
                force: m.get_flag("force"),
            })
        }),
        "query" => api.query(&QueryArgs {
            file: text("file"),
            ids: m
                .get_many::<String>("id")
                .map(|v| v.cloned().collect())
                .unwrap_or_default(),
            faces: m.get_flag("faces"),
            edges: m.get_flag("edges"),
            limit: m.get_one::<usize>("limit").copied(),
            offset: m.get_one::<usize>("offset").copied().unwrap_or(0),
            select: m.get_one::<String>("select").map(|s| parse_select(s)),
            anim: m.get_flag("anim"),
            clip: m.get_one::<String>("clip").cloned(),
            t: m.get_one::<f64>("t").copied(),
            deviation: m.get_one::<String>("deviation").cloned(),
            tolerance: m.get_one::<f64>("tolerance").copied(),
        }),
        _ => unreachable!("dispatch predicate 與 arm 清單不一致"),
    }
}

fn dispatch_check(api: &mut Api, m: &clap::ArgMatches, name: &str) -> ApiResult {
    let text = |key: &str| m.get_one::<String>(key).cloned().unwrap_or_default();
    match name {
        "lint" => api.lint(&LintArgs {
            file: text("file"),
            min_wall: m.get_one::<f64>("min_wall").copied(),
            min_hole_d: m.get_one::<f64>("min_hole_d").copied(),
            min_fillet_r: m.get_one::<f64>("min_fillet_r").copied(),
            min_chamfer_d: m.get_one::<f64>("min_chamfer_d").copied(),
            tiny_face_area: m.get_one::<f64>("tiny_face_area").copied(),
            short_edge: m.get_one::<f64>("short_edge").copied(),
            interference: if m.get_flag("interference") {
                Some(true)
            } else if m.get_flag("no_interference") {
                Some(false)
            } else {
                None
            },
            near_gap: m.get_one::<f64>("near_gap").copied(),
            contact_tol: m.get_one::<f64>("contact_tol").copied(),
            strict: m.get_flag("strict"),
        }),
        "section" => api.section(&SectionArgs {
            file: text("file"),
            axis: m.get_one::<String>("axis").cloned(),
            offset: m.get_one::<f64>("offset").copied().unwrap_or(0.0),
            out: m.get_one::<String>("out").cloned(),
            force: m.get_flag("force"),
        }),
        "schedule" => api.schedule(&ScheduleArgs {
            file: text("file"),
            by_storey: m.get_flag("by_storey"),
            tag: m.get_one::<String>("tag").cloned(),
            unit: m.get_one::<String>("unit").cloned(),
            out: m.get_one::<String>("out").cloned(),
            force: m.get_flag("force"),
        }),
        "model" => api.model(&ModelArgs {
            file: text("file"),
            id: text("id"),
            op: text("op"),
            target_faces: m.get_one::<usize>("target_faces").copied(),
            ratio: m.get_one::<f64>("ratio").copied(),
            thickness: m.get_one::<f64>("thickness").copied(),
            open_top: m.get_flag("open_top"),
            width: m.get_one::<f64>("width").copied(),
            levels: m.get_one::<u32>("levels").copied(),
            out: m.get_one::<String>("out").cloned(),
            in_place: m.get_flag("in_place"),
            dry_run: m.get_flag("dry_run"),
            force: m.get_flag("force"),
        }),
        "ops" => api.ops(&OpsArgs {
            name: m.get_one::<String>("name").cloned(),
            detail: m.get_flag("detail"),
        }),
        _ => unreachable!("dispatch predicate 與 arm 清單不一致"),
    }
}

fn dispatch_output(api: &mut Api, m: &clap::ArgMatches, name: &str) -> ApiResult {
    let text = |key: &str| m.get_one::<String>(key).cloned().unwrap_or_default();
    match name {
        "export" => api.export(&ExportArgs {
            file: text("file"),
            out: text("out"),
            ids: m
                .get_many::<String>("id")
                .map(|v| v.cloned().collect())
                .unwrap_or_default(),
            view: m.get_one::<String>("view").cloned(),
            linear: m.get_one::<f64>("linear").copied(),
            unit: m.get_one::<String>("unit").cloned(),
            clips: m
                .get_many::<String>("clip")
                .map(|v| v.cloned().collect())
                .unwrap_or_default(),
            sequence: m.get_flag("sequence"),
            lang: m.get_one::<String>("lang").cloned(),
            style: m.get_one::<String>("style").cloned(),
            include: m.get_one::<String>("include").cloned(),
            model_only: m.get_flag("model_only"),
            scenes: m.get_one::<String>("scenes").cloned(),
            force: m.get_flag("force"),
        }),
        "snapshot" => parse_size(&text("size")).and_then(|(width, height)| {
            api.snapshot(&SnapshotArgs {
                file: text("file"),
                out: m.get_one::<String>("out").cloned(),
                ids: m
                    .get_many::<String>("id")
                    .map(|v| v.cloned().collect())
                    .unwrap_or_default(),
                view: m.get_one::<String>("view").cloned(),
                width: Some(width),
                height: Some(height),
                render: m.get_flag("render"),
                engine: m.get_one::<String>("engine").cloned(),
                spp: m.get_one::<u32>("spp").copied(),
                denoise: Some(!m.get_flag("no_denoise")),
                force: m.get_flag("force"),
            })
            .map(|(data, _)| data)
        }),
        _ => unreachable!("dispatch predicate 與 arm 清單不一致"),
    }
}

fn dispatch_anim(api: &mut Api, m: &clap::ArgMatches, name: &str) -> ApiResult {
    let text = |key: &str| m.get_one::<String>(key).cloned().unwrap_or_default();
    match name {
        "frames" => {
            let size = text("size");
            let size = if size.is_empty() {
                Ok((1280, 720))
            } else {
                parse_size(&size)
            };
            size.and_then(|(width, height)| {
                api.frames(&FramesArgs {
                    file: text("file"),
                    clip: text("clip"),
                    out: text("out"),
                    fps: m
                        .get_one::<String>("fps")
                        .map(|f| serde_json::Value::String(f.clone())),
                    view: m.get_one::<String>("view").cloned(),
                    width: Some(width),
                    height: Some(height),
                    render: m.get_flag("render"),
                    force: m.get_flag("force"),
                    format: m.get_one::<String>("format").cloned(),
                    engine: m.get_one::<String>("engine").cloned(),
                    spp: m.get_one::<u32>("spp").copied(),
                    denoise: Some(!m.get_flag("no_denoise")),
                    sequence: m.get_flag("sequence"),
                })
            })
        }
        "collision" => api.collision(&CollisionArgs {
            file: text("file"),
            clip: m.get_one::<String>("clip").cloned(),
            t: m.get_one::<f64>("t").copied(),
            tolerance_mm: m.get_one::<f64>("tolerance_mm").copied(),
            volume_tolerance_mm3: m.get_one::<f64>("volume_tolerance_mm3").copied(),
            ignore: m
                .get_many::<String>("ignore")
                .map(|v| v.cloned().collect())
                .unwrap_or_default(),
            stop_at_contact: m.get_flag("stop_at_contact"),
            shape_mode: m.get_one::<String>("shape_mode").cloned(),
            strict: m.get_flag("strict"),
        }),
        _ => unreachable!("dispatch predicate 與 arm 清單不一致"),
    }
}

fn dispatch_rest(api: &mut Api, m: &clap::ArgMatches, name: &str) -> ApiResult {
    let text = |key: &str| m.get_one::<String>(key).cloned().unwrap_or_default();
    match name {
        "physics" => read_setup(m.get_one::<String>("setup")).and_then(|setup| {
            api.physics(&PhysicsArgs {
                file: text("file"),
                setup,
                duration: m.get_one::<f64>("duration").copied(),
                density: m.get_one::<f64>("density").copied(),
                bake: m.get_flag("bake"),
                clip_name: m.get_one::<String>("clip_name").cloned(),
                handoff_clip: m.get_one::<String>("handoff_clip").cloned(),
                no_ground: m.get_flag("no_ground"),
                ground_height: m.get_one::<f64>("ground_height").copied(),
                out: m.get_one::<String>("out").cloned(),
                in_place: m.get_flag("in_place"),
                force: m.get_flag("force"),
            })
        }),
        "material" => material_args(m).and_then(|a| api.material(&a)),
        "update" => update_check(),
        other => Err(ApiError::new(
            Code::Unsupported,
            format!("尚未支援的指令：{other}"),
        )),
    }
}

/// `material` 的子指令轉成參數。
fn material_args(m: &clap::ArgMatches) -> Result<MaterialArgs, ApiError> {
    let Some((sub, s)) = m.subcommand() else {
        return Err(ApiError::new(Code::Usage, "請指定 material 的子指令"));
    };
    let text = |key: &str| s.get_one::<String>(key).cloned().unwrap_or_default();
    let many = |key: &str| {
        s.get_many::<String>(key)
            .map(|v| v.cloned().collect())
            .unwrap_or_default()
    };
    let action = match sub {
        "list" => MaterialAction::List,
        "check" => MaterialAction::Check {
            files: many("files"),
            slots: many("slot"),
            preview: s.get_one::<String>("preview").cloned(),
            shape: match s.get_one::<String>("shape").map(String::as_str) {
                Some("cube") => automation::PreviewShape::Cube,
                _ => automation::PreviewShape::Sphere,
            },
            force: s.get_flag("force"),
        },
        "import" => MaterialAction::Import {
            files: many("files"),
            name: s.get_one::<String>("name").cloned(),
            size: match s.get_one::<String>("size") {
                None => None,
                Some(v) if v == "keep" || v == "0" => Some(0),
                Some(v) => Some(v.parse::<u32>().ok().filter(|n| *n > 0).ok_or_else(|| {
                    ApiError::new(
                        Code::Usage,
                        format!("--size 應為 keep 或正整數（收到：{v}）"),
                    )
                })?),
            },
            scale_mm: s.get_one::<f32>("scale").copied(),
            slots: many("slot"),
        },
        "remove" => MaterialAction::Remove {
            material: text("material"),
        },
        "export" => MaterialAction::Export {
            out: text("out"),
            force: s.get_flag("force"),
        },
        "merge" => MaterialAction::Merge { file: text("file") },
        "apply" => MaterialAction::Apply {
            file: text("file"),
            material: text("material"),
            ids: many("id"),
            out: s.get_one::<String>("out").cloned(),
            in_place: s.get_flag("in_place"),
            force: s.get_flag("force"),
        },
        "add-from-file" => MaterialAction::AddFromFile {
            file: text("file"),
            material: text("material"),
        },
        other => {
            return Err(ApiError::new(
                Code::Usage,
                format!("material 沒有這個子指令：{other}"),
            ));
        }
    };
    let lib = s
        .get_one::<String>("lib")
        .or_else(|| m.get_one::<String>("lib"))
        .cloned();
    Ok(MaterialArgs { action, lib })
}

/// 解析 `--select`：合法 JSON 就用 JSON 值（物件形式或帶引號字串），
/// 不是 JSON 就當選擇器名稱簡寫（`--select top_face`）。
fn parse_select(s: &str) -> serde_json::Value {
    serde_json::from_str(s).unwrap_or_else(|_| serde_json::Value::String(s.to_owned()))
}

/// 解析 `寬x高`；沒給就用 800x600。格式錯誤是用法錯誤（結束碼 2）。
fn parse_size(s: &str) -> Result<(u32, u32), ApiError> {
    if s.is_empty() {
        return Ok((800, 600));
    }
    let lower = s.to_ascii_lowercase();
    let parsed = lower
        .split_once('x')
        .and_then(|(w, h)| Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?)));
    parsed.ok_or_else(|| {
        ApiError::new(
            Code::Usage,
            format!("尺寸格式應為 寬x高，例如 800x600（收到：{s}）"),
        )
    })
}

/// `--setup`：JSON 字串，或 `@檔案` 讀入。
fn read_setup(v: Option<&String>) -> Result<Option<serde_json::Value>, ApiError> {
    let Some(v) = v else { return Ok(None) };
    let text = match v.strip_prefix('@') {
        Some(path) => std::fs::read_to_string(path)
            .map_err(|e| ApiError::new(Code::Io, format!("讀取 setup 檔案 {path} 失敗：{e}")))?,
        None => v.clone(),
    };
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|e| ApiError::new(Code::Schema, format!("setup 不是有效 JSON：{e}")))
}

/// 讀操作清單。`-` 從標準輸入讀；不接受直接寫在命令列上的 JSON，因為 PowerShell 的引號規則會弄壞它。
fn read_ops(source: &str) -> Result<Vec<serde_json::Value>, ApiError> {
    let raw = if source == "-" {
        std::io::read_to_string(std::io::stdin())
            .map_err(|e| ApiError::new(Code::Io, format!("讀取標準輸入失敗：{e}")))?
    } else {
        std::fs::read_to_string(source)
            .map_err(|e| ApiError::new(Code::Io, format!("讀取 {source} 失敗：{e}")))?
    };
    let value: serde_json::Value = serde_json::from_str(raw.trim_start_matches('\u{feff}'))
        .map_err(|_| ApiError::new(Code::Schema, "操作清單必須是 JSON 陣列"))?;
    match value {
        serde_json::Value::Array(items) => Ok(items),
        _ => Err(ApiError::new(Code::Schema, "操作清單必須是 JSON 陣列")),
    }
}

/// MCP server（stdio）：stdout 只出 protocol 訊息，診斷走 stderr。
/// root 省略用目前工作目錄；所有檔案路徑限制在 root 內（Paths::rooted）。
fn run_mcp(root: Option<String>) -> ExitCode {
    let root = match root {
        Some(r) => std::path::PathBuf::from(r),
        None => match std::env::current_dir() {
            Ok(d) => d,
            Err(e) => {
                eprintln!("drawing123d mcp：取不到目前工作目錄：{e}");
                return ExitCode::from(Code::Io.exit_code());
            }
        },
    };
    let paths = match Paths::rooted(&root) {
        Ok(p) => p,
        Err(e) => {
            eprintln!(
                "drawing123d mcp：root 不可用（{}）：{}",
                root.display(),
                e.message
            );
            return ExitCode::from(e.code.exit_code());
        }
    };
    eprintln!("drawing123d mcp：root={}", root.display());
    let mut api = Api::new(paths);
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout().lock();
    match automation::mcp::serve_stdio(&mut api, stdin.lock(), &mut stdout) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("drawing123d mcp：stdio 錯誤：{e}");
            ExitCode::from(Code::Io.exit_code())
        }
    }
}


/// `update --check`：查 GitHub 最新 Release，與目前版號比較（只報告）。
fn update_check() -> Result<serde_json::Value, ApiError> {
    let current = env!("CARGO_PKG_VERSION");
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(20)))
        .http_status_as_error(false)
        .build()
        .into();
    let mut resp = agent
        .get("https://api.github.com/repos/droger613-wq/drawing123d/releases/latest")
        .header("accept", "application/vnd.github+json")
        .header("user-agent", &format!("Drawing123D-CLI/{current}"))
        .call()
        .map_err(|e| ApiError::new(Code::Unsupported, format!("檢查更新失敗：{e}")))?;
    let status = resp.status().as_u16();
    let text = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| ApiError::new(Code::Unsupported, format!("檢查更新失敗：{e}")))?;
    if !(200..300).contains(&status) {
        return Err(ApiError::new(
            Code::Unsupported,
            format!("檢查更新失敗：HTTP {status}"),
        ));
    }
    let value: serde_json::Value = serde_json::from_str(&text)
        .map_err(|e| ApiError::new(Code::Unsupported, format!("檢查更新失敗：{e}")))?;
    let tag = value
        .get("tag_name")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let latest = tag.trim_start_matches(['v', 'V']);
    let parse = |t: &str| -> Option<(u64, u64, u64)> {
        let mut it = t.split('.');
        Some((
            it.next()?.parse().ok()?,
            it.next()?.parse().ok()?,
            it.next()?.split(['-', '+']).next()?.parse().ok()?,
        ))
    };
    let update_available = match (parse(latest), parse(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    };
    Ok(serde_json::json!({
        "current_version": current,
        "latest_version": latest,
        "update_available": update_available,
        "release_url": value.get("html_url").and_then(|v| v.as_str()).unwrap_or(""),
    }))
}
