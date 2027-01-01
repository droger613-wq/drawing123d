//! 命令列的參數定義（clap builder 寫法；離線快取沒有 derive 巨集，不用 `#[derive(Parser)]`）。

use clap::{Arg, ArgAction, Command};

/// 子命令定義各拆一個 `*_command` builder；註冊順序就是 help 顯示順序，
/// 新增子命令照此加 builder 並在此註冊，不要任意調換順序（help 與文件對照）。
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
        .subcommand(new_command())
        .subcommand(info_command())
        .subcommand(run_command())
        .subcommand(query_command())
        .subcommand(export_command())
        .subcommand(lint_command())
        .subcommand(section_command())
        .subcommand(schedule_command())
        .subcommand(model_command())
        .subcommand(ops_command())
        .subcommand(mcp_command())
        .subcommand(snapshot_command())
        .subcommand(frames_command())
        .subcommand(collision_command())
        .subcommand(update_command())
        .subcommand(physics_command())
        .subcommand(material_command())
}

fn new_command() -> Command {
    Command::new("new").about("建立空白專案檔").arg(file_arg()).arg(force_arg())
}

fn info_command() -> Command {
    Command::new("info").about("列出物件").arg(file_arg())
}

fn run_command() -> Command {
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
        .arg(force_arg())
}

fn query_command() -> Command {
    Command::new("query")
        .about("量測實體的尺寸、體積，可選列出面與邊；--anim 列動畫段落，--clip --t 查某一秒的姿態")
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
        )
        .arg(
            Arg::new("anim")
                .long("anim")
                .action(ArgAction::SetTrue)
                .help("列出動畫段落、每筆動作的時間區間與診斷（不量測實體）"),
        )
        .arg(Arg::new("clip").long("clip").value_name("段落ID").help("查這個動畫段落的姿態（與 --t 一起給）"))
        .arg(
            Arg::new("t")
                .long("t")
                .value_parser(clap::value_parser!(f64))
                .value_name("秒")
                .allow_negative_numbers(true)
                .help("姿態的時間（秒）：回傳每個受控物件的局部與世界位置、角度、縮放"),
        )
        .arg(Arg::new("deviation").long("deviation").value_name("網格ID").help("比對 --id 的實體與這個原網格差多少（偏差比例、平均、最大與漏做距離）"))
        .arg(num_arg("tolerance", "tolerance", "偏差比例用的容差 mm，預設 0.1"))
}

fn export_command() -> Command {
    Command::new("export")
        .about("把實體輸出成 STEP／STL／3MF／GLB、含動畫的 GLB、離線 HTML 或 Bevy 專案，或把視角投影成 SVG／DXF")
        .arg(file_arg())
        .arg(Arg::new("out").long("out").required(true).value_name("檔案").help("輸出檔，副檔名決定格式（step、stp、stl、3mf、glb、html、zip、svg、dxf）；zip 是 Bevy 遊戲專案"))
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
                .help("STL/3MF/GLB/HTML 的弦差，預設 0.1"),
        )
        .arg(
            Arg::new("clip")
                .long("clip")
                .action(ArgAction::Append)
                .value_name("段落")
                .help("動畫段落 id 或名稱（可重複，all 代表全部）：GLB 加上後輸出含階層與動畫的 GLB；HTML 省略時輸出全部段落"),
        )
        .arg(Arg::new("sequence").long("sequence").action(ArgAction::SetTrue).help("全部段落接續匯出：選取段落依清單順序合併成一段（跳過 0 秒空段落），HTML／GLB 只含一條接續動畫"))
        .arg(Arg::new("lang").long("lang").value_name("語言").help("HTML 介面與 Bevy 專案（說明、範例程式、執行訊息）的語言 zh-TW 或 en，預設 zh-TW"))
        .arg(Arg::new("style").long("style").value_name("樣式").help("HTML 匯出樣式 normal 一般模式（格線＋邊線）或 render 渲染樣式（預設）"))
        .arg(Arg::new("scenes").long("scenes").value_name("場景").value_parser(["all", "current"]).help("HTML 與 Bevy 專案要放哪些場景：all 全部（檔案有多個場景時的預設，從開場場景開始）、current 只放目前的（指定 --id 或 --clip 時的預設）"))
        .arg(Arg::new("model_only").long("model-only").action(ArgAction::SetTrue).help("Bevy 專案（.zip）只要 drawing123d 資料夾，換進已經有的專案，不動自己寫的程式"))
        .arg(Arg::new("include").long("include").value_name("內容").value_parser(["all", "animation", "interact", "logic", "physics", "camera", "guide", "figures"]).help("HTML 與 Bevy 專案要放的內容：all 全部（預設）、animation 只放動畫、interact 只放可拖動的節點、logic 只放積木與它用到的節點、動畫和物理、physics 只放即時物理（物件在瀏覽器掉落、碰撞）、camera 只放開場鏡頭與轉動、縮放的限制、guide 只放解說步驟與它用到的場景和動畫、figures 只放人物與動作（Bevy 專案才有）"))
        .arg(force_arg())
}

fn lint_command() -> Command {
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
        .arg(num_arg("near_gap", "near-gap", "接觸圖 NEAR_GAP 門檻 mm，預設 1.0"))
        .arg(num_arg("contact_tol", "contact-tol", "接觸圖 CONTACT 距離容差 mm，預設 0.01"))
        .arg(
            Arg::new("strict")
                .long("strict")
                .action(ArgAction::SetTrue)
                .help("warning 級問題也讓結束碼非 0（給 CI／AI 迴圈用）"),
        )
}

fn section_command() -> Command {
    Command::new("section")
        .about("剖面查詢（0.37.0）：指定軸向平面切面的 loop、面積與周長（網格近似）")
        .arg(file_arg())
        .arg(Arg::new("axis").long("axis").value_parser(["x", "y", "z"]).help("剖面軸，預設 z（指定高度）"))
        .arg(num_arg("offset", "offset", "平面在該軸座標 mm，預設 0"))
        .arg(Arg::new("out").long("out").value_name("檔案").help("匯出剖面 2D 圖檔 .svg／.dxf（mm，含孔洞）"))
        .arg(force_arg())
}

fn schedule_command() -> Command {
    Command::new("schedule")
        .about("數量表：彙整牆／樓板／門窗／樓梯／屋頂、零件與一般物件，可依樓層分組、標記篩選與匯出 CSV")
        .arg(file_arg())
        .arg(Arg::new("by_storey").long("by-storey").action(ArgAction::SetTrue).help("依樓層分組"))
        .arg(Arg::new("tag").long("tag").value_name("標記").allow_hyphen_values(true).help("只列這個標記（名稱或 id）；空字串表示未標記"))
        .arg(Arg::new("unit").long("unit").value_name("單位").help("顯示與匯出單位（預設跟隨文件顯示單位）"))
        .arg(Arg::new("out").long("out").value_name("檔案").help("匯出 UTF-8 BOM CSV"))
        .arg(force_arg())
}

fn model_command() -> Command {
    Command::new("model")
        .about("網格造型（0.38.0）：QEM 簡化／抽殼／倒角／細分曲面，結果寫回同一物件")
        .arg(file_arg())
        .arg(Arg::new("id").long("id").required(true).value_name("ID").help("實體 id"))
        .arg(Arg::new("op").long("op").required(true).value_parser(["decimate", "shell", "bevel", "subsurf"]).help("decimate 簡化、shell 抽殼、bevel 倒角、subsurf 細分"))
        .arg(Arg::new("target_faces").long("target-faces").value_parser(clap::value_parser!(usize)).help("decimate 目標面數"))
        .arg(num_arg("ratio", "ratio", "decimate 保留比例 (0,1]"))
        .arg(num_arg("thickness", "thickness", "shell 壁厚 mm"))
        .arg(Arg::new("open_top").long("open-top").action(ArgAction::SetTrue).help("shell 移除頂面開口"))
        .arg(num_arg("width", "width", "bevel 倒角寬度 mm"))
        .arg(Arg::new("levels").long("levels").value_parser(clap::value_parser!(u32)).help("subsurf 細分次數 1 到 3，預設 1"))
        .arg(Arg::new("out").long("out").value_name("檔案").help("另存到此檔"))
        .arg(Arg::new("in_place").long("in-place").action(ArgAction::SetTrue).help("直接覆蓋原檔（會先留 .bak）"))
        .arg(Arg::new("dry_run").long("dry-run").action(ArgAction::SetTrue).help("只試跑，不存檔"))
        .arg(force_arg())
}

fn ops_command() -> Command {
    Command::new("ops")
        .about("列出所有操作，或查某個操作的參數與範例")
        .arg(Arg::new("name").value_name("操作名稱").required(false).help("要查的操作，省略則列出全部"))
        .arg(
            Arg::new("detail")
                .long("detail")
                .action(ArgAction::SetTrue)
                .help("一次輸出全部操作的完整說明（參數、預設值、enum、範例）與通用規則，給 AI 代理讀"),
        )
}

fn mcp_command() -> Command {
    Command::new("mcp")
        .about("MCP server（stdio）：給 AI 客戶端呼叫 new/info/run/query/ops/export/snapshot/frames/lint/collision/physics/section/schedule/model")
        .arg(
            Arg::new("root")
                .long("root")
                .value_name("資料夾")
                .help("檔案沙箱根目錄，所有路徑限制在此內；省略用目前工作目錄"),
        )
}

fn snapshot_command() -> Command {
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
        .arg(Arg::new("engine").long("engine").value_parser(["raster", "auto", "gpu", "cpu"]).help("算繪引擎：raster 光柵（預設）；擬真算繪單張 PNG 用 auto（有 GPU 用 GPU，否則 CPU）、gpu 或 cpu"))
        .arg(Arg::new("spp").long("spp").value_parser(clap::value_parser!(u32)).help("路徑追蹤每像素取樣數，預設 16，上限 256"))
        .arg(Arg::new("no_denoise").long("no-denoise").action(ArgAction::SetTrue).help("擬真算繪後不要降噪（預設會降噪）"))
        .arg(force_arg())
}

fn frames_command() -> Command {
    Command::new("frames")
        .about("把一段動畫逐格算繪成 PNG 連續圖或 MP4 影片；CPU 路徑追蹤擬真算繪不需要顯示卡（0.36.0）")
        .after_help(
            "影格涵蓋 [0, 片長)：第 i 格在 i/幀率 秒，共 ceil(片長×幀率) 格；往返與循環依段落的匯出次數。\n\
             鏡頭固定，不跟著物件移動。同樣設定重跑時檢查既有影格，只補遺失或損壞的格；\n\
             設定不同時另開「資料夾-2」等新資料夾，舊檔保持原狀。合成影片例：\n\
             ffmpeg -framerate 30 -i out/frame_%04d.png -pix_fmt yuv420p out.mp4",
        )
        .arg(file_arg())
        .arg(Arg::new("clip").long("clip").required(true).value_name("段落").help("動畫段落 id 或名稱"))
        .arg(Arg::new("out").long("out").required(true).value_name("資料夾").help("輸出資料夾（不存在會建立）"))
        .arg(
            Arg::new("fps")
                .long("fps")
                .value_name("幀率")
                .help("每秒格數：30、29.97 或 30000/1001，預設 30，上限 240"),
        )
        .arg(
            Arg::new("view")
                .long("view")
                .value_name("視圖")
                .help("視角：front、back、left、right、top、bottom、iso，預設 iso"),
        )
        .arg(Arg::new("size").long("size").value_name("寬x高").help("圖片尺寸，預設 1280x720；每邊 64 到 4096"))
        .arg(
            Arg::new("render")
                .long("render")
                .action(ArgAction::SetTrue)
                .help("渲染預覽風格：PBR 材質＋環境背景、無邊線"),
        )
        .arg(
            Arg::new("force")
                .long("force")
                .action(ArgAction::SetTrue)
                .help("刪掉資料夾裡舊的影格與 frames.json 重新輸出"),
        )
        .arg(Arg::new("format").long("format").value_parser(["png", "mp4"]).help("輸出格式：png 連續圖（預設）或 mp4 影片"))
        .arg(Arg::new("engine").long("engine").value_parser(["raster", "auto", "gpu", "cpu"]).help("算繪引擎：raster 光柵（png 預設）；擬真算繪用 auto（有 GPU 用 GPU，否則 CPU，mp4 預設）、gpu 或 cpu"))
        .arg(Arg::new("spp").long("spp").value_parser(clap::value_parser!(u32)).help("路徑追蹤每像素取樣數，預設 16，上限 256"))
        .arg(Arg::new("no_denoise").long("no-denoise").action(ArgAction::SetTrue).help("擬真算繪後不要降噪（預設會降噪）"))
        .arg(Arg::new("sequence").long("sequence").action(ArgAction::SetTrue).help("全部段落接續匯出：全部段落依清單順序合併成一段（跳過 0 秒空段落），--clip 給 all"))
}

fn collision_command() -> Command {
    Command::new("collision")
        .about("碰撞預覽與干涉檢查（只報告）：--clip 查動畫首次接觸時間，干涉以布林複核")
        .arg(file_arg())
        .arg(Arg::new("clip").long("clip").value_name("段落").help("動畫段落 id 或名稱；省略只做靜態干涉檢查"))
        .arg(Arg::new("t").long("t").value_parser(clap::value_parser!(f64)).value_name("秒").allow_negative_numbers(true).help("干涉複核的姿態時間，預設 0"))
        .arg(num_arg("tolerance_mm", "tolerance-mm", "接觸容差 mm，預設 0"))
        .arg(num_arg("volume_tolerance_mm3", "volume-tolerance-mm3", "重疊體積容差 mm³，預設 0.000001"))
        .arg(Arg::new("ignore").long("ignore").action(ArgAction::Append).value_name("idA:idB").help("忽略配對（可重複，名稱也可以）"))
        .arg(Arg::new("stop_at_contact").long("stop-at-contact").action(ArgAction::SetTrue).help("找到首次接觸就停"))
        .arg(Arg::new("shape_mode").long("shape-mode").value_parser(["mesh", "hull", "convex"]).value_name("形狀").help("碰撞形狀：mesh 三角網格（預設）、hull 凸包、convex 凸形組合"))
        .arg(Arg::new("strict").long("strict").action(ArgAction::SetTrue).help("有接觸／干涉／無法判定時結束碼非 0"))
}

fn update_command() -> Command {
    Command::new("update")
        .about("檢查是否有新版本（查 GitHub 最新 Release，只報告不下載）")
        .arg(
            Arg::new("check")
                .long("check")
                .action(ArgAction::SetTrue)
                .help("檢查新版（預設行為）"),
        )
}

fn physics_command() -> Command {
    Command::new("physics")
        .about("剛體物理模擬（Rapier）：預設只回報告，--bake 把設定與烘焙段落寫檔")
        .after_help("設定預設用文件內存的物理設定（GUI 動畫分頁「物理模擬」），或以 --setup 給完整 JSON。\n\
             物件角色 fixed 固定／kinematic 由動畫驅動／dynamic 動態／wake_on_hit 碰撞後動態\n\
             （先停在原地，被碰到才轉動態）；關節 hinge 鉸鏈（限位與馬達用度）或 slide 滑軌（用 mm）。\n\
             --handoff-clip 接指定段落末姿態起跑，前段移動中的固定物件延續推擠。\n\
             地面預設開啟（高度 0＝底板格線面，物件不掉到地面以下）；--no-ground 關閉、\n\
             --ground-height 改高度。反彈方向在被喚醒／撞地時以 bounce_speed\n\
             （預設 600 mm/s，0＝保留撞擊速度大小）生效，寫在 setup 的 bodies 裡。\n\
             報告含由錄製動作推測的建議關節，只是候選、不會自動建立。\n\
             烘焙段落是取樣姿態動畫，重播與匯出 HTML／PNG／GLB 不需要物理引擎。")
        .arg(file_arg())
        .arg(Arg::new("setup").long("setup").value_name("JSON或@檔案").help("完整物理設定 JSON，或 @檔案讀入；省略用文件內設定"))
        .arg(num_arg("duration", "duration", "覆寫模擬時長（秒）"))
        .arg(num_arg("density", "density", "動態／碰撞後動態物件缺密度時的預設密度 kg/m³"))
        .arg(Arg::new("bake").long("bake").action(ArgAction::SetTrue).help("把設定與烘焙段落寫檔（需 --out 或 --in-place）"))
        .arg(Arg::new("clip_name").long("clip-name").value_name("名稱").help("烘焙段落名稱，預設「物理模擬」（同名取代）"))
        .arg(Arg::new("handoff_clip").long("handoff-clip").value_name("段落id或名稱").help("段落銜接：接該段落末姿態起跑，前段移動中的固定物件延續推擠"))
        .arg(Arg::new("no_ground").long("no-ground").action(ArgAction::SetTrue).help("關閉地面（預設開啟、高度 0）"))
        .arg(num_arg("ground_height", "ground-height", "覆寫地面高度 mm（同時開啟地面）"))
        .arg(Arg::new("out").long("out").value_name("檔案").help("烘焙輸出 .d123"))
        .arg(Arg::new("in_place").long("in-place").action(ArgAction::SetTrue).help("烘焙寫回原檔（先備份 .bak）"))
        .arg(force_arg())
}

/// 個人材質庫：與桌面版「材質」視窗的「我的材質」是同一個檔案。
fn material_command() -> Command {
    let lib_arg = || {
        Arg::new("lib")
            .long("lib")
            .global(true)
            .value_name("檔案")
            .help("材質庫檔；省略時用桌面版的個人材質庫")
    };
    let files_arg = || {
        Arg::new("files")
            .required(true)
            .num_args(1..)
            .value_name("檔案")
            .help("貼圖（png、jpg）、PBR 材質包（zip）或 GLB")
    };
    let slot_arg = || {
        Arg::new("slot")
            .long("slot")
            .action(ArgAction::Append)
            .value_name("檔名=槽位")
            .help(
                "手動指定貼圖用途，例：rough.png=roughness（可重複）；槽位見 material check 的輸出",
            )
    };
    Command::new("material")
        .about("個人材質庫：列出、匯入（貼圖／PBR zip／GLB）、刪除、匯出、合併、套用到專案")
        .after_help(
            "材質庫與桌面版「材質」視窗的「我的材質」共用同一個檔案。\n\
             匯入前可先用 material check 看自動配好的槽位與解析度建議。",
        )
        .subcommand_required(true)
        .arg(lib_arg())
        .subcommand(Command::new("list").about("列出材質庫裡的材質"))
        .subcommand(
            Command::new("check")
                .about("只檢查要匯入的檔案：自動配槽位、建議名稱、解析度建議，不寫入材質庫")
                .arg(files_arg())
                .arg(slot_arg())
                .arg(
                    Arg::new("preview")
                        .long("preview")
                        .value_name("PNG")
                        .help("把組好的材質畫在球或方塊上存成 PNG（和桌面版匯入預覽一樣）"),
                )
                .arg(
                    Arg::new("shape")
                        .long("shape")
                        .value_parser(["sphere", "cube"])
                        .default_value("sphere")
                        .help("預覽形狀：sphere 球、cube 方塊"),
                )
                .arg(
                    Arg::new("force")
                        .long("force")
                        .action(ArgAction::SetTrue)
                        .help("預覽圖已存在時覆寫"),
                ),
        )
        .subcommand(
            Command::new("import")
                .about("匯入到材質庫（同一組貼圖合成一個材質；GLB 裡每個材質各一個）")
                .arg(files_arg())
                .arg(
                    Arg::new("name")
                        .long("name")
                        .value_name("名稱")
                        .help("材質名稱；省略時從檔名推測"),
                )
                .arg(
                    Arg::new("size")
                        .long("size")
                        .value_name("keep|512|1024|2048")
                        .help("貼圖最長邊；省略時照解析度建議，keep 保留原圖"),
                )
                .arg(
                    Arg::new("scale")
                        .long("scale")
                        .value_parser(clap::value_parser!(f32))
                        .value_name("MM")
                        .help("貼圖一格對應的實際尺寸，預設 100"),
                )
                .arg(slot_arg()),
        )
        .subcommand(
            Command::new("remove")
                .about("從材質庫刪除一個材質")
                .arg(Arg::new("material").required(true).value_name("ID或名稱")),
        )
        .subcommand(
            Command::new("export")
                .about("把整個材質庫匯出成 .d123mat，可拿到別台電腦合併")
                .arg(
                    Arg::new("out")
                        .long("out")
                        .required(true)
                        .value_name("檔案")
                        .help("輸出的 .d123mat 檔"),
                )
                .arg(force_arg()),
        )
        .subcommand(
            Command::new("merge")
                .about("把 .d123mat 材質庫檔合併進來（同 id 以檔案裡的為準）")
                .arg(Arg::new("file").required(true).value_name("檔案")),
        )
        .subcommand(
            Command::new("apply")
                .about("把材質庫的材質套用到專案裡的物件；材質會一起存進專案")
                .arg(file_arg())
                .arg(
                    Arg::new("material")
                        .long("material")
                        .required(true)
                        .value_name("ID或名稱"),
                )
                .arg(
                    Arg::new("id")
                        .long("id")
                        .required(true)
                        .action(ArgAction::Append)
                        .value_name("ID")
                        .help("要套用的物件（可重複）"),
                )
                .arg(
                    Arg::new("out")
                        .long("out")
                        .value_name("檔案")
                        .help("另存到此檔"),
                )
                .arg(
                    Arg::new("in_place")
                        .long("in-place")
                        .action(ArgAction::SetTrue)
                        .help("直接覆蓋原檔（會先留 .bak）"),
                )
                .arg(force_arg()),
        )
        .subcommand(
            Command::new("add-from-file")
                .about("把專案裡的自訂材質加入材質庫")
                .arg(file_arg())
                .arg(
                    Arg::new("material")
                        .long("material")
                        .required(true)
                        .value_name("ID或名稱"),
                ),
        )
}

fn file_arg() -> Arg {
    Arg::new("file").required(true).value_name("檔案")
}

fn num_arg(name: &'static str, long: &'static str, help: &'static str) -> Arg {
    Arg::new(name)
        .long(long)
        .value_parser(clap::value_parser!(f64))
        .value_name("MM")
        .help(help)
}

fn force_arg() -> Arg {
    Arg::new("force")
        .long("force")
        .action(ArgAction::SetTrue)
        .help("覆蓋既有檔案")
}
