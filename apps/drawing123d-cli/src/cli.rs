//! 命令列的參數定義（clap builder 寫法；離線快取沒有 derive 巨集，不用 `#[derive(Parser)]`）。

use clap::{Arg, ArgAction, Command};

pub fn command() -> Command {
    Command::new("drawing123d-cli")
        .version(env!("CARGO_PKG_VERSION"))
        .about("Drawing123D 指令列工具")
        .subcommand_required(true)
        .arg(
            Arg::new("json")
                .long("json")
                .global(true)
                .action(ArgAction::SetTrue)
                .help("以 JSON 輸出結果"),
        )
        .subcommand(Command::new("new").about("建立空白專案檔").arg(file_arg()).arg(force_arg()))
        .subcommand(Command::new("info").about("列出物件").arg(file_arg()))
        .subcommand(
            Command::new("run")
                .about("依序執行一串操作（JSON 陣列），全部成功才存檔")
                .after_help("操作清單：drawing123d-cli ops")
                .arg(file_arg())
                .arg(
                    Arg::new("ops")
                        .long("ops")
                        .required(true)
                        .value_name("路徑或 -")
                        .help("操作清單 JSON 檔；- 表示從標準輸入讀"),
                )
                .arg(Arg::new("out").long("out").value_name("檔案").help("另存到此檔"))
                .arg(
                    Arg::new("in_place")
                        .long("in-place")
                        .action(ArgAction::SetTrue)
                        .help("直接覆蓋原檔（會先留 .bak）"),
                )
                .arg(Arg::new("dry_run").long("dry-run").action(ArgAction::SetTrue).help("只試跑，不存檔；回傳附執行後的 info 摘要"))
                .arg(force_arg()),
        )
        .subcommand(
            Command::new("query")
                .about("量測實體的尺寸、體積，可選列出面與邊")
                .arg(file_arg())
                .arg(Arg::new("id").long("id").action(ArgAction::Append).value_name("ID").help("只查指定物件（可重複）"))
                .arg(Arg::new("faces").long("faces").action(ArgAction::SetTrue).help("列出每個面"))
                .arg(Arg::new("edges").long("edges").action(ArgAction::SetTrue).help("列出每條邊"))
                .arg(
                    Arg::new("limit")
                        .long("limit")
                        .value_parser(clap::value_parser!(usize))
                        .value_name("N")
                        .help("每份清單最多幾筆，預設 100"),
                )
                .arg(
                    Arg::new("select")
                        .long("select")
                        .value_name("選擇器")
                        .help("語意選擇器，只解析不修改：top_face、vertical_edges 等名稱，或帶參數 JSON 如 {\"select\":\"faces_by_normal\",\"normal\":[0,0,1]}；每個實體回 selection（編號與面／邊資訊）"),
                )
                .arg(
                    Arg::new("offset")
                        .long("offset")
                        .value_parser(clap::value_parser!(usize))
                        .value_name("N")
                        .help("從第幾筆開始，預設 0"),
                ),
        )
        .subcommand(
            Command::new("export")
                .about("把實體輸出成 STEP／STL／3MF／GLB，或把視角投影成 SVG／DXF")
                .arg(file_arg())
                .arg(Arg::new("out").long("out").required(true).value_name("檔案").help("輸出檔，副檔名決定格式（step、stp、stl、3mf、glb、svg、dxf）"))
                .arg(Arg::new("id").long("id").action(ArgAction::Append).value_name("ID").help("只輸出指定物件（可重複）"))
                .arg(
                    Arg::new("view")
                        .long("view")
                        .value_name("視圖")
                        .help("SVG／DXF 的視角：front、back、left、right、top、bottom、iso，預設 front"),
                )
                .arg(
                    Arg::new("unit")
                        .long("unit")
                        .value_name("單位")
                        .help("匯出單位 mm/cm/m/km/in/ft/mi：STL/SVG/DXF 縮放座標（省略時 STL/3MF 用 mm、SVG/DXF 跟隨文件顯示單位）；STEP/3MF 維持 mm 宣告、GLB 固定公尺，指定非 mm 報錯"),
                )
                .arg(
                    Arg::new("linear")
                        .long("linear")
                        .value_parser(clap::value_parser!(f64))
                        .value_name("MM")
                        .help("STL/3MF 的弦差，預設 0.1"),
                )
                .arg(force_arg()),
        )
        .subcommand(
            Command::new("lint")
                .about("幾何檢查（只報告不阻擋）：薄壁、干涉、小特徵、水密等；有 error 級問題結束碼非 0")
                .arg(file_arg())
                .arg(num_arg("min_wall", "min-wall", "最小壁厚 mm，預設 1.2（0 停用）"))
                .arg(num_arg("min_hole_d", "min-hole-d", "最小孔徑（攻牙底孔徑）mm，預設 1.0（0 停用）"))
                .arg(num_arg("min_fillet_r", "min-fillet-r", "最小圓角半徑 mm，預設 0.2（0 停用）"))
                .arg(num_arg("min_chamfer_d", "min-chamfer-d", "最小倒角距離 mm，預設 0.2（0 停用）"))
                .arg(num_arg("tiny_face_area", "tiny-face-area", "碎面面積門檻 mm²，預設 0.01（0 停用）"))
                .arg(num_arg("short_edge", "short-edge", "短邊長度門檻 mm，預設 0.05（0 停用）"))
                .arg(
                    Arg::new("interference")
                        .long("interference")
                        .action(ArgAction::SetTrue)
                        .conflicts_with("no_interference")
                        .help("一律跑干涉布林確認（預設實體數 ≤16 才自動跑）"),
                )
                .arg(
                    Arg::new("no_interference")
                        .long("no-interference")
                        .action(ArgAction::SetTrue)
                        .help("不跑干涉布林，只做 bbox 重疊提示"),
                )
                .arg(
                    Arg::new("strict")
                        .long("strict")
                        .action(ArgAction::SetTrue)
                        .help("warning 級問題也讓結束碼非 0（給 CI／AI 迴圈用）"),
                ),
        )
        .subcommand(
            Command::new("ops")
                .about("列出所有操作，或查某個操作的參數與範例")
                .arg(Arg::new("name").value_name("操作名稱").required(false).help("要查的操作，省略則列出全部"))
                .arg(
                    Arg::new("detail")
                        .long("detail")
                        .action(ArgAction::SetTrue)
                        .help("一次輸出全部操作的完整說明（參數、預設值、enum、範例）與通用規則，給 AI 代理讀"),
                ),
        )
        .subcommand(
            Command::new("mcp")
                .about("MCP server（stdio）：給 AI 客戶端呼叫 new/info/run/query/ops/export/snapshot/lint")
                .arg(
                    Arg::new("root")
                        .long("root")
                        .value_name("資料夾")
                        .help("檔案沙箱根目錄，所有路徑限制在此內；省略用目前工作目錄"),
                ),
        )
        .subcommand(
            Command::new("snapshot")
                .about("不需要顯示卡，把目前視角畫成 PNG")
                .arg(file_arg())
                .arg(Arg::new("out").long("out").required(true).value_name("檔案").help("輸出的 PNG 檔"))
                .arg(Arg::new("id").long("id").action(ArgAction::Append).value_name("ID").help("只畫指定物件（可重複）"))
                .arg(
                    Arg::new("view")
                        .long("view")
                        .value_name("視圖")
                        .help("視角：front、back、left、right、top、bottom、iso，預設 iso"),
                )
                .arg(Arg::new("size").long("size").value_name("寬x高").help("圖片尺寸，預設 800x600；每邊 64 到 4096"))
                .arg(
                    Arg::new("render")
                        .long("render")
                        .action(ArgAction::SetTrue)
                        .help("渲染預覽風格：PBR 材質＋環境背景、無邊線（對齊 GUI 渲染預覽）"),
                )
                .arg(force_arg()),
        )
}

fn file_arg() -> Arg {
    Arg::new("file").required(true).value_name("檔案")
}

fn num_arg(name: &'static str, long: &'static str, help: &'static str) -> Arg {
    Arg::new(name).long(long).value_parser(clap::value_parser!(f64)).value_name("MM").help(help)
}

fn force_arg() -> Arg {
    Arg::new("force").long("force").action(ArgAction::SetTrue).help("覆蓋既有檔案")
}
