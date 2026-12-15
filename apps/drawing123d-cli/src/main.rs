mod cli;
mod output;

use automation::{
    Api, ApiError, Code, ExportArgs, InfoArgs, LintArgs, NewArgs, OpsArgs, Paths, QueryArgs, RunArgs, SnapshotArgs,
};
use std::process::ExitCode;

fn main() -> ExitCode {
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
    let mut api = Api::new(Paths::unrestricted());
    let Some((name, m)) = matches.subcommand() else {
        return ExitCode::from(Code::Usage.exit_code());
    };
    let text = |key: &str| m.get_one::<String>(key).cloned().unwrap_or_default();
    let result = match name {
        "new" => api.create(&NewArgs { file: text("file"), force: m.get_flag("force") }),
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
            ids: m.get_many::<String>("id").map(|v| v.cloned().collect()).unwrap_or_default(),
            faces: m.get_flag("faces"),
            edges: m.get_flag("edges"),
            limit: m.get_one::<usize>("limit").copied(),
            offset: m.get_one::<usize>("offset").copied().unwrap_or(0),
            select: m.get_one::<String>("select").map(|s| parse_select(s)),
        }),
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
            strict: m.get_flag("strict"),
        }),
        "ops" => api.ops(&OpsArgs { name: m.get_one::<String>("name").cloned(), detail: m.get_flag("detail") }),
        "export" => api.export(&ExportArgs {
            file: text("file"),
            out: text("out"),
            ids: m.get_many::<String>("id").map(|v| v.cloned().collect()).unwrap_or_default(),
            view: m.get_one::<String>("view").cloned(),
            linear: m.get_one::<f64>("linear").copied(),
            unit: m.get_one::<String>("unit").cloned(),
            force: m.get_flag("force"),
        }),
        "snapshot" => parse_size(&text("size")).and_then(|(width, height)| {
            api.snapshot(&SnapshotArgs {
                file: text("file"),
                out: m.get_one::<String>("out").cloned(),
                ids: m.get_many::<String>("id").map(|v| v.cloned().collect()).unwrap_or_default(),
                view: m.get_one::<String>("view").cloned(),
                width: Some(width),
                height: Some(height),
                force: m.get_flag("force"),
            })
            .map(|(data, _)| data)
        }),
        other => Err(ApiError::new(Code::Unsupported, format!("尚未支援的指令：{other}"))),
    };
    // lint 的結束碼看報告內容：error 級非 0，--strict 時 warning 也非 0。
    // 報告本身照常輸出（JSON 外殼 ok 仍為 true，問題在 data.summary）。
    let lint_failed = name == "lint"
        && result.as_ref().is_ok_and(|data| {
            let errors = data["summary"]["errors"].as_u64().unwrap_or(0);
            let warnings = data["summary"]["warnings"].as_u64().unwrap_or(0);
            errors > 0 || (m.get_flag("strict") && warnings > 0)
        });
    let code = output::finish(json, name, result);
    if lint_failed { ExitCode::from(1) } else { code }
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
    let parsed = lower.split_once('x').and_then(|(w, h)| Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?)));
    parsed.ok_or_else(|| ApiError::new(Code::Usage, format!("尺寸格式應為 寬x高，例如 800x600（收到：{s}）")))
}

/// 讀操作清單。`-` 從標準輸入讀；不接受直接寫在命令列上的 JSON，因為 PowerShell 的引號規則會弄壞它。
fn read_ops(source: &str) -> Result<Vec<serde_json::Value>, ApiError> {
    let raw = if source == "-" {
        std::io::read_to_string(std::io::stdin())
            .map_err(|e| ApiError::new(Code::Io, format!("讀取標準輸入失敗：{e}")))?
    } else {
        std::fs::read_to_string(source).map_err(|e| ApiError::new(Code::Io, format!("讀取 {source} 失敗：{e}")))?
    };
    let value: serde_json::Value = serde_json::from_str(raw.trim_start_matches('\u{feff}'))
        .map_err(|_| ApiError::new(Code::Schema, "操作清單必須是 JSON 陣列"))?;
    match value {
        serde_json::Value::Array(items) => Ok(items),
        _ => Err(ApiError::new(Code::Schema, "操作清單必須是 JSON 陣列")),
    }
}
