//! MCP server（stdio、逐行 JSON-RPC 2.0，手寫零新依賴）。
//!
//! `dispatch` 是純函式：收一個 JSON-RPC 訊息 `Value`，回回應 `Value`
//! （通知回 `None`），內部呼叫 [`Api`]。tool 清單鏡射 CLI 子命令共 14 個：
//! new/info/run/query/ops/export/snapshot/frames/lint/collision/physics/section/schedule/model，參數即 `args.rs` 各 struct。
//!
//! 錯誤映射：ApiError 是給模型看的領域錯誤，回 tool result 且
//! `isError: true`，content 為 envelope JSON 文字、`structuredContent`
//! 放 envelope 本體；只有 protocol 層錯誤（未知 method/tool、參數型別錯、
//! JSON 解析失敗）才用 JSON-RPC error。
//!
//! stdout 紀律：stdio 迴圈只寫 protocol 訊息，診斷一律走 stderr。

use crate::Api;
use crate::args::*;
use crate::error::{ApiResult, envelope};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::io::{BufRead, Write};

/// 支援的 MCP protocol 版本（新到舊）。initialize 時 client 版本在清單內
/// 就原樣回，否則回最新版（依規格由 client 決定是否接受）。
const PROTOCOL_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

/// 處理一個 JSON-RPC 訊息。通知（無 id）回 `None`；批次陣列逐筆處理、
/// 只回有回應的（全是通知回 `None`）。
pub fn dispatch(api: &mut Api, msg: &Value) -> Option<Value> {
    if let Some(batch) = msg.as_array() {
        if batch.is_empty() {
            return Some(rpc_error(
                Value::Null,
                -32600,
                "Invalid Request: empty batch",
            ));
        }
        let out: Vec<Value> = batch.iter().filter_map(|m| dispatch(api, m)).collect();
        return if out.is_empty() {
            None
        } else {
            Some(Value::Array(out))
        };
    }
    let id = msg.get("id").cloned();
    let Some(method) = msg.get("method").and_then(Value::as_str) else {
        // 沒有 method：是回應或壞訊息。有 id 才回 Invalid Request。
        return id.map(|id| rpc_error(id, -32600, "Invalid Request: missing method"));
    };
    let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));
    let result = match method {
        "initialize" => Ok(initialize(&params)),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools_list() })),
        "tools/call" => call_tool(api, &params),
        m if m.starts_with("notifications/") => return None,
        _ => Err((-32601, format!("Method not found: {method}"))),
    };
    let id = id?; // 通知不回應（未知 method 的通知也一樣）
    Some(match result {
        Ok(v) => json!({ "jsonrpc": "2.0", "id": id, "result": v }),
        Err((code, message)) => rpc_error(id, code, &message),
    })
}

fn rpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn initialize(params: &Value) -> Value {
    let want = params
        .get("protocolVersion")
        .and_then(Value::as_str)
        .unwrap_or("");
    let version = if PROTOCOL_VERSIONS.contains(&want) {
        want
    } else {
        PROTOCOL_VERSIONS[0]
    };
    json!({
        "protocolVersion": version,
        "capabilities": { "tools": { "listChanged": false } },
        "serverInfo": { "name": "drawing123d", "version": env!("CARGO_PKG_VERSION") },
        "instructions": "Drawing123D CAD tools. Units are mm, Z is up. Call the ops tool first for the operation catalog and rules; build with run (dry_run to preview), verify with info/query/lint/snapshot. All file paths are confined to the server root directory.",
    })
}

/// tool 執行：未知 tool／參數型別錯是 protocol 錯誤（-32602）；
/// ApiError 包成 isError tool result。
fn call_tool(api: &mut Api, params: &Value) -> Result<Value, (i64, String)> {
    let name = params.get("name").and_then(Value::as_str).unwrap_or("");
    let args = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    fn parse<T: DeserializeOwned>(args: Value) -> Result<T, (i64, String)> {
        serde_json::from_value(args).map_err(|e| (-32602, format!("Invalid params: {e}")))
    }
    match name {
        "new" => Ok(tool_result(api.create(&parse::<NewArgs>(args)?))),
        "info" => Ok(tool_result(api.info(&parse::<InfoArgs>(args)?))),
        "run" => Ok(tool_result(api.run(&parse::<RunArgs>(args)?))),
        "query" => Ok(tool_result(api.query(&parse::<QueryArgs>(args)?))),
        "ops" => Ok(tool_result(api.ops(&parse::<OpsArgs>(args)?))),
        "export" => Ok(tool_result(api.export(&parse::<ExportArgs>(args)?))),
        "lint" => Ok(tool_result(api.lint(&parse::<LintArgs>(args)?))),
        "collision" => Ok(tool_result(api.collision(&parse::<CollisionArgs>(args)?))),
        "physics" => Ok(tool_result(api.physics(&parse::<PhysicsArgs>(args)?))),
        "section" => Ok(tool_result(api.section(&parse::<SectionArgs>(args)?))),
        "schedule" => Ok(tool_result(api.schedule(&parse::<ScheduleArgs>(args)?))),
        "model" => Ok(tool_result(api.model(&parse::<ModelArgs>(args)?))),
        "frames" => Ok(tool_result(api.frames(&parse::<FramesArgs>(args)?))),
        "snapshot" => Ok(match api.snapshot(&parse::<SnapshotArgs>(args)?) {
            Ok((data, png)) => {
                let env = envelope(&Ok(data));
                json!({
                    "content": [
                        { "type": "text", "text": env.to_string() },
                        { "type": "image", "data": base64(&png), "mimeType": "image/png" },
                    ],
                    "structuredContent": env,
                    "isError": false,
                })
            }
            Err(e) => tool_result(Err(e)),
        }),
        _ => Err((-32602, format!("Unknown tool: {name}"))),
    }
}

fn tool_result(result: ApiResult) -> Value {
    let env = envelope(&result);
    json!({
        "content": [{ "type": "text", "text": env.to_string() }],
        "structuredContent": env,
        "isError": result.is_err(),
    })
}

/// 手寫 base64（標準字母表、含 padding），給 snapshot PNG 用。
pub fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            T[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            T[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// stdio 迴圈：逐行讀、逐行回。空行跳過；解析失敗回 -32700。
/// 只寫 protocol 訊息到 writer，診斷走 stderr。
pub fn serve_stdio<R: BufRead, W: Write>(
    api: &mut Api,
    reader: R,
    writer: &mut W,
) -> std::io::Result<()> {
    for line in reader.lines() {
        let line = line?;
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let response = match serde_json::from_str::<Value>(line) {
            Ok(msg) => dispatch(api, &msg),
            Err(e) => Some(rpc_error(Value::Null, -32700, &format!("Parse error: {e}"))),
        };
        if let Some(resp) = response {
            writeln!(writer, "{resp}")?;
            writer.flush()?;
        }
    }
    Ok(())
}

fn schema(props: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": props, "required": required, "additionalProperties": false })
}

fn s(desc: &str) -> Value {
    json!({ "type": "string", "description": desc })
}
fn b(desc: &str) -> Value {
    json!({ "type": "boolean", "description": desc })
}
fn num(desc: &str) -> Value {
    json!({ "type": "number", "description": desc })
}
fn ids(desc: &str) -> Value {
    json!({ "type": "array", "items": { "type": "string" }, "description": desc })
}

const FILE: &str = "Project .d123 file path, relative to the server root directory";
const FORCE: &str = "Overwrite existing output file";

/// 8 個 tool 的定義。inputSchema 手寫，防脫節測試比對 args.rs 欄位。
pub fn tools_list() -> Value {
    json!([
        {
            "name": "new",
            "description": "Create a blank Drawing123D project file (.d123).",
            "inputSchema": schema(json!({ "file": s(FILE), "force": b(FORCE) }), &["file"]),
        },
        {
            "name": "info",
            "description": "List objects in a project: ids, names, kinds, bounding boxes, display unit.",
            "inputSchema": schema(json!({ "file": s(FILE) }), &["file"]),
        },
        {
            "name": "run",
            "description": "Run a batch of modeling operations (ops array, see the ops tool for the catalog). All-or-nothing: on failure the file is unchanged and the error carries op_index/op_name/field plus completed results. Exactly one of out / in_place / dry_run. dry_run previews in memory and returns the post-run info summary.",
            "inputSchema": schema(json!({
                "file": s(FILE),
                "ops": { "type": "array", "items": { "type": "object" }, "description": "Operation objects, e.g. {\"op\":\"add_prim\",\"kind\":\"box\",\"params\":{\"w\":10,\"d\":10,\"h\":10}}. Call ops with detail=true for the full catalog and rules." },
                "out": s("Save result to this file"),
                "in_place": b("Overwrite the input file (keeps a .bak)"),
                "dry_run": b("Preview only, do not save"),
                "force": b(FORCE),
            }), &["file", "ops"]),
        },
        {
            "name": "query",
            "description": "Measure solids (size, volume, area); optionally list faces/edges, or resolve a semantic selector (top_face, vertical_edges, ...) to face/edge indices without modifying. anim=true lists animation clips; clip+t returns animated poses at that time.",
            "inputSchema": schema(json!({
                "file": s(FILE),
                "ids": ids("Only query these object ids/aliases"),
                "faces": b("List faces"),
                "edges": b("List edges"),
                "limit": { "type": "integer", "minimum": 0, "description": "Max entries per list, default 100" },
                "offset": { "type": "integer", "minimum": 0, "description": "List offset, default 0" },
                "select": { "description": "Semantic selector: name string like \"top_face\" or object like {\"select\":\"faces_by_normal\",\"normal\":[0,0,1]}" },
                "anim": b("List animation clips, each action's time span and diagnostics instead of measuring solids"),
                "clip": s("Animation clip id; with t, return every animated object's local and world pose at that time"),
                "t": { "type": "number", "description": "Time in seconds for the clip pose" },
                "deviation": s("Id of the original mesh: report how far the solids in ids are from it"),
                "tolerance": { "type": "number", "description": "Tolerance in mm for the deviation percentage, default 0.1" },
            }), &["file"]),
        },
        {
            "name": "ops",
            "description": "Operation catalog. No name: all op names + rules (detail=true for full params/defaults/examples). With name: that op's full documentation. Call this before building ops.",
            "inputSchema": schema(json!({
                "name": s("Single operation name to document"),
                "detail": b("Return full documentation for every operation"),
            }), &[]),
        },
        {
            "name": "export",
            "description": "Export solids to STEP/STL/3MF/GLB, an animated GLB, an offline single-file HTML viewer, or a Bevy (Rust game engine) project zip, or a view projection to SVG/DXF (format from the out extension).",
            "inputSchema": schema(json!({
                "file": s(FILE),
                "out": s("Output file path (step/stp/stl/3mf/glb/html/zip/svg/dxf; zip is a Bevy project)"),
                "ids": ids("Only export these object ids/aliases"),
                "view": s("SVG/DXF view: front/back/left/right/top/bottom/iso, default front"),
                "linear": num("STL/3MF chord tolerance mm, default 0.1"),
                "unit": s("Export unit mm/cm/m/km/in/ft/mi for STL/SVG/DXF; STEP/3MF stay mm"),
                "clips": ids("Animation clip ids or names (\"all\" for every clip). With .glb: write node hierarchy plus glTF animations. With .html: default is every clip"),
                "lang": s("Language of the HTML viewer or the Bevy project (readme, sample code and run messages): zh-TW (default) or en"),
                "style": s("HTML export style: normal (grid + edges) or render (environment lighting, default)"),
                "include": s("HTML and Bevy content: all (default: animation clips, interaction nodes the viewer can drag, interaction blocks, the camera, and the guide), animation, interact, logic (blocks plus the nodes, clips and physics they use), physics (objects fall and collide live in the browser), camera (opening camera and view locks only), or guide (the guide_set steps with the scenes, clips and camera moves they use)"),
                "scenes": s("HTML and Bevy content from a file with several scenes: all (default; starts at the opening scene; the go-to-scene block changes scenes, and HTML also has a menu) or current (only the active scene; default when ids or clips are given)"),
                "model_only": b("Bevy project (.zip) only: just the drawing123d folder, to replace the one in an existing project without touching its own code"),
                "sequence": b("Merge the selected clips in list order into one sequential animation (skipping empty 0-second clips); HTML/GLB then contain a single animation"),
                "force": b(FORCE),
            }), &["file", "out"]),
        },
        {
            "name": "snapshot",
            "description": "Render the model to a PNG (returned as image content; optionally also written to out). Use it to visually verify geometry.",
            "inputSchema": schema(json!({
                "file": s(FILE),
                "out": s("Also write the PNG to this file"),
                "ids": ids("Only draw these object ids/aliases"),
                "view": s("front/back/left/right/top/bottom/iso, default iso"),
                "width": { "type": "integer", "minimum": 64, "maximum": 4096, "description": "Image width, default 800" },
                "height": { "type": "integer", "minimum": 64, "maximum": 4096, "description": "Image height, default 600" },
                "render": b("Render-preview style: PBR materials, environment background, no edges"),
                "engine": s("raster (default), or path-traced realistic rendering of a single PNG: auto (GPU when available, else CPU), gpu, or cpu"),
                "spp": { "type": "integer", "minimum": 1, "maximum": 256, "description": "Path tracing samples per pixel, default 16" },
                "denoise": { "type": "boolean", "description": "Remove noise after path tracing while keeping edges sharp, default true" },
                "force": b(FORCE),
            }), &["file"]),
        },
        {
            "name": "frames",
            "description": "Render one animation clip to a PNG frame sequence (frame_0001.png…) plus frames.json in the out folder, at a fixed camera. Frames cover [0, length) at the given fps; ping-pong and loop clips use their export repeat count. Re-running with the same settings verifies existing frames and only renders missing or damaged ones; different settings go to a new folder (name-2, …).",
            "inputSchema": schema(json!({
                "file": s(FILE),
                "clip": s("Animation clip id or name"),
                "out": s("Output folder (created if missing)"),
                "fps": { "description": "Frame rate: number or text like \"29.97\" or \"30000/1001\", default 30, max 240" },
                "view": s("front/back/left/right/top/bottom/iso, default iso"),
                "width": { "type": "integer", "minimum": 64, "maximum": 4096, "description": "Image width, default 1280" },
                "height": { "type": "integer", "minimum": 64, "maximum": 4096, "description": "Image height, default 720" },
                "render": b("Render-preview style: PBR materials, environment background, no edges"),
                "force": b("Delete old frames and frames.json in out and start again"),
                "format": s("png (default) or mp4 video export"),
                "engine": s("raster (png default), or path-traced realistic rendering: auto (GPU when available, else CPU; mp4 default), gpu, or cpu"),
                "spp": { "type": "integer", "minimum": 1, "maximum": 256, "description": "Path tracing samples per pixel, default 16" },
                "denoise": { "type": "boolean", "description": "Remove noise after path tracing while keeping edges sharp, default true" },
                "sequence": b("Merge all clips in list order into one sequential clip (skipping empty 0-second clips) and render that; clip may be \"all\""),
            }), &["file", "clip", "out"]),
        },
        {
            "name": "lint",
            "description": "Geometry checks (report only, never blocks): thin walls (raycast-measured), interference (boolean), small features, watertightness, etc. Run after run; error-severity issues must be fixed, warnings reported to the user. Thresholds in mm, 0 disables.",
            "inputSchema": schema(json!({
                "file": s(FILE),
                "min_wall": num("Min wall thickness, default 1.2"),
                "min_hole_d": num("Min hole diameter, default 1.0"),
                "min_fillet_r": num("Min fillet radius, default 0.2"),
                "min_chamfer_d": num("Min chamfer distance, default 0.2"),
                "tiny_face_area": num("Tiny face area mm^2, default 0.01"),
                "short_edge": num("Short edge length, default 0.05"),
                "interference": b("Force interference boolean on/off; omit for auto (<=16 solids)"),
                "near_gap": num("Contact graph NEAR_GAP threshold mm, default 1.0"),
                "contact_tol": num("Contact graph CONTACT distance tolerance mm, default 0.01"),
                "strict": b("CLI exit-code flag; ignored over MCP"),
            }), &["file"]),
        },
        {
            "name": "collision",
            "description": "Collision preview and interference check (report only). With clip: first-contact time/angle per pair over the animation (Parry) plus OCCT boolean interference recheck at time t. Without clip: static interference check. Undetermined pairs are reported explicitly, never as clear.",
            "inputSchema": schema(json!({
                "file": s(FILE),
                "clip": s("Animation clip id or name; omit for static check only"),
                "t": num("Pose time in seconds for the interference recheck, default 0"),
                "tolerance_mm": num("Contact tolerance mm, default 0"),
                "volume_tolerance_mm3": num("Overlap volume tolerance mm^3, default 1e-6"),
                "ignore": ids("Ignored pairs as \"idA:idB\" (names also work)"),
                "stop_at_contact": b("Stop preview after the first contact found"),
                "shape_mode": s("Collision shape: mesh (default), hull (single convex hull, may fill holes), or convex (convex decomposition)"),
                "strict": b("CLI exit-code flag; ignored over MCP"),
            }), &["file"]),
        },
        {
            "name": "physics",
            "description": "Rigid-body physics simulation (Rapier, fixed timestep). Setup comes from the document (GUI physics panel) or the setup JSON (bodies with fixed/kinematic/dynamic/wake_on_hit roles — wake_on_hit stays put until hit by a dynamic/kinematic body, then turns dynamic; hinge/slide joints with limits and motors; hinge units degrees, slide units mm). A ground plane is on by default (setup ground_enabled, ground_height in mm, default 0 = base grid) so bodies do not fall below it; no_ground turns it off and ground_height overrides its height. A body's bounce_dir takes effect when it wakes or hits the ground, at bounce_speed mm/s (default 600, 0 keeps the impact speed). handoff_clip starts the simulation at that clip's end pose and lets fixed bodies that were moving at the end of the clip keep pushing kinematically, so a hit in the previous clip wakes wake_on_hit bodies. Report only by default, including suggested joints inferred from recorded rotate/move actions (candidates only, never auto-applied). With bake plus out or in_place, writes the setup and a baked sampled-pose animation clip that replays and exports without the physics engine.",
            "inputSchema": schema(json!({
                "file": s(FILE),
                "setup": { "type": "object", "description": "Full physics setup JSON overriding the document setup" },
                "duration": num("Override simulation duration in seconds"),
                "density": num("Default density kg/m^3 for dynamic/wake_on_hit bodies missing density"),
                "bake": b("Write setup and baked clip (needs out or in_place)"),
                "clip_name": s("Baked clip name, default 物理模擬; same-name clip is replaced"),
                "handoff_clip": s("Clip id or name to hand off from: start at its end pose, fixed bodies moving at its end keep pushing"),
                "no_ground": b("Turn the ground plane off (on by default at height 0)"),
                "ground_height": num("Override ground height in mm (also turns the ground on)"),
                "out": s("Output .d123 path when baking"),
                "in_place": b("Bake into the input file (keeps a .bak)"),
                "force": b(FORCE),
            }), &["file"]),
        },
        {
            "name": "section",
            "description": "Section query (0.37.0): intersect an axis plane (default z = height) with visible solids, returning closed loops (2D points), net area (holes subtracted) and perimeter per object plus totals. Mesh-based, approximate. With out (.svg or .dxf), also exports the section outline in mm including holes (0.38.2).",
            "inputSchema": schema(json!({
                "file": s(FILE),
                "axis": s("Section axis x, y or z (default z)"),
                "offset": num("Plane coordinate on that axis in mm (default 0)"),
                "out": s("Export section outline to .svg or .dxf (mm, holes included)"),
                "force": b(FORCE),
            }), &["file"]),
        },
        {
            "name": "schedule",
            "description": "Quantity schedule: parametric walls/slabs/doors/windows/stairs/roofs plus parts and general objects grouped by name and dimensions. Optional storey grouping, tag filter (empty string = untagged), unit override, and UTF-8 BOM CSV export.",
            "inputSchema": schema(json!({
                "file": s(FILE),
                "by_storey": b("Group rows by storey"),
                "tag": s("Filter by tag id or name; empty string means untagged"),
                "unit": s("Display and CSV unit (mm, cm, m, km, in, ft, mi)"),
                "out": s("Export UTF-8 BOM CSV to this path"),
                "force": b(FORCE),
            }), &["file"]),
        },
        {
            "name": "model",
            "description": "Mesh modeling (0.38.0): QEM decimate (target_faces or ratio), shell (thickness, open_top), bevel (width), Loop subsurf (levels 1-3). Writes back to the same object as a mesh; exactly one of out, in_place, dry_run.",
            "inputSchema": schema(json!({
                "file": s(FILE),
                "id": s("Solid id"),
                "op": s("decimate, shell, bevel or subsurf"),
                "target_faces": num("Decimate target face count"),
                "ratio": num("Decimate keep ratio (0,1]"),
                "thickness": num("Shell wall thickness mm"),
                "open_top": b("Shell: remove top faces as opening"),
                "width": num("Bevel width mm"),
                "levels": num("Subsurf levels 1-3, default 1"),
                "out": s("Output .d123 path"),
                "in_place": b("Overwrite input file (keeps a .bak)"),
                "dry_run": b("Trial run, saves nothing"),
                "force": b(FORCE),
            }), &["file", "id", "op"]),
        },
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::Paths;
    use std::path::PathBuf;

    fn rooted_api(dir: &PathBuf) -> Api {
        Api::new(Paths::rooted(dir).unwrap())
    }

    fn call(api: &mut Api, id: u64, method: &str, params: Value) -> Value {
        dispatch(
            api,
            &json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }),
        )
        .expect("有 id 應有回應")
    }

    fn tool(api: &mut Api, name: &str, args: Value) -> Value {
        call(
            api,
            1,
            "tools/call",
            json!({ "name": name, "arguments": args }),
        )["result"]
            .clone()
    }

    #[test]
    fn initialize_協商版本與_server_info() {
        let dir = crate::test_dir("mcp-init");
        let mut api = rooted_api(&dir);
        let r = call(
            &mut api,
            1,
            "initialize",
            json!({ "protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": { "name": "t", "version": "1" } }),
        );
        assert_eq!(r["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(r["result"]["serverInfo"]["name"], "drawing123d");
        assert!(r["result"]["capabilities"]["tools"].is_object());
        // 不支援的版本回最新版
        let r = call(
            &mut api,
            2,
            "initialize",
            json!({ "protocolVersion": "1999-01-01" }),
        );
        assert_eq!(r["result"]["protocolVersion"], PROTOCOL_VERSIONS[0]);
        // ping
        assert_eq!(call(&mut api, 3, "ping", json!({}))["result"], json!({}));
    }

    #[test]
    fn 通知無回應_未知_method_回_32601() {
        let dir = crate::test_dir("mcp-notif");
        let mut api = rooted_api(&dir);
        assert!(
            dispatch(
                &mut api,
                &json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })
            )
            .is_none()
        );
        assert!(
            dispatch(
                &mut api,
                &json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": {} })
            )
            .is_none()
        );
        let r = call(&mut api, 9, "resources/list", json!({}));
        assert_eq!(r["error"]["code"], -32601);
        assert_eq!(r["id"], 9);
    }

    #[test]
    fn tools_list_十四個且_schema_與_args_欄位防脫節() {
        let tools = tools_list();
        let names: Vec<&str> = tools
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            [
                "new",
                "info",
                "run",
                "query",
                "ops",
                "export",
                "snapshot",
                "frames",
                "lint",
                "collision",
                "physics",
                "section",
                "schedule",
                "model"
            ]
        );
        // 解析 args.rs struct 欄位，與 schema properties 比對（比照 catalog 防脫節）
        let src = include_str!("args.rs").replace("\r\n", "\n");
        let structs = [
            ("new", "NewArgs"),
            ("info", "InfoArgs"),
            ("run", "RunArgs"),
            ("query", "QueryArgs"),
            ("ops", "OpsArgs"),
            ("export", "ExportArgs"),
            ("snapshot", "SnapshotArgs"),
            ("frames", "FramesArgs"),
            ("lint", "LintArgs"),
            ("collision", "CollisionArgs"),
            ("physics", "PhysicsArgs"),
            ("section", "SectionArgs"),
            ("schedule", "ScheduleArgs"),
            ("model", "ModelArgs"),
        ];
        for (tool_name, struct_name) in structs {
            let start = src
                .find(&format!("pub struct {struct_name} {{"))
                .unwrap_or_else(|| panic!("args.rs 找不到 {struct_name}"));
            let body = &src[start..];
            let end = body.find("\n}\n").unwrap();
            let mut fields: Vec<&str> = body[..end]
                .lines()
                .skip(1) // 跳過 pub struct 開頭行
                .filter_map(|l| l.trim().strip_prefix("pub "))
                .filter_map(|l| l.split(':').next())
                .collect();
            fields.sort_unstable();
            let tool = tools
                .as_array()
                .unwrap()
                .iter()
                .find(|t| t["name"] == tool_name)
                .unwrap();
            let mut props: Vec<&str> = tool["inputSchema"]["properties"]
                .as_object()
                .unwrap()
                .keys()
                .map(String::as_str)
                .collect();
            props.sort_unstable();
            assert_eq!(
                props, fields,
                "{tool_name} schema 與 {struct_name} 欄位不一致"
            );
            for req in tool["inputSchema"]["required"].as_array().unwrap() {
                assert!(
                    props.contains(&req.as_str().unwrap()),
                    "{tool_name} required 不在 properties"
                );
            }
        }
    }

    #[test]
    fn tools_call_全流程_new_run_info_query_lint_export_snapshot_ops() {
        let dir = crate::test_dir("mcp-flow");
        let mut api = rooted_api(&dir);
        let r = tool(&mut api, "new", json!({ "file": "a.d123" }));
        assert_eq!(r["isError"], false, "{r}");
        let r = tool(
            &mut api,
            "run",
            json!({
                "file": "a.d123", "in_place": true,
                "ops": [{ "op": "add_prim", "kind": "box", "params": { "w": 20, "d": 20, "h": 10 }, "as": "b" }],
            }),
        );
        assert_eq!(r["isError"], false, "{r}");
        assert_eq!(r["structuredContent"]["ok"], true);
        let r = tool(&mut api, "info", json!({ "file": "a.d123" }));
        assert_eq!(r["isError"], false, "{r}");
        let r = tool(
            &mut api,
            "query",
            json!({ "file": "a.d123", "select": "top_face" }),
        );
        assert_eq!(r["isError"], false, "{r}");
        let r = tool(&mut api, "lint", json!({ "file": "a.d123" }));
        assert_eq!(r["isError"], false, "{r}");
        assert!(r["structuredContent"]["data"]["summary"].is_object());
        let r = tool(
            &mut api,
            "export",
            json!({ "file": "a.d123", "out": "a.stl" }),
        );
        assert_eq!(r["isError"], false, "{r}");
        assert!(dir.join("a.stl").exists());
        let r = tool(
            &mut api,
            "snapshot",
            json!({ "file": "a.d123", "width": 128, "height": 128 }),
        );
        assert_eq!(r["isError"], false, "{r}");
        assert_eq!(r["content"][1]["type"], "image");
        assert_eq!(r["content"][1]["mimeType"], "image/png");
        // base64 解回 PNG magic（手寫解碼驗證前幾字元即可）
        let data = r["content"][1]["data"].as_str().unwrap();
        assert!(
            data.starts_with("iVBORw0KGgo"),
            "PNG base64 開頭不符：{}",
            &data[..16.min(data.len())]
        );
        let r = tool(&mut api, "ops", json!({}));
        assert_eq!(r["isError"], false);
        assert!(r["structuredContent"]["data"]["count"].as_u64().unwrap() > 0);
    }

    #[test]
    fn tools_call_錯誤_iserror_與_protocol_錯誤分流() {
        let dir = crate::test_dir("mcp-err");
        let mut api = rooted_api(&dir);
        // 領域錯誤：檔案不存在 → isError + envelope code
        let r = tool(&mut api, "info", json!({ "file": "nope.d123" }));
        assert_eq!(r["isError"], true);
        assert!(
            r["structuredContent"]["error"]["code"]
                .as_str()
                .unwrap()
                .starts_with("E_")
        );
        // 未知 tool → JSON-RPC -32602
        let r = call(
            &mut api,
            5,
            "tools/call",
            json!({ "name": "bogus", "arguments": {} }),
        );
        assert_eq!(r["error"]["code"], -32602);
        // 參數型別錯 → -32602
        let r = call(
            &mut api,
            6,
            "tools/call",
            json!({ "name": "info", "arguments": { "file": 123 } }),
        );
        assert_eq!(r["error"]["code"], -32602);
        // 多出欄位（deny_unknown_fields）→ -32602
        let r = call(
            &mut api,
            7,
            "tools/call",
            json!({ "name": "info", "arguments": { "file": "a.d123", "bogus": 1 } }),
        );
        assert_eq!(r["error"]["code"], -32602);
    }

    #[test]
    fn 路徑逃逸_root_被拒() {
        let dir = crate::test_dir("mcp-root");
        let mut api = rooted_api(&dir);
        let r = tool(&mut api, "new", json!({ "file": "../escape.d123" }));
        assert_eq!(r["isError"], true, "{r}");
        let r = tool(&mut api, "info", json!({ "file": "/etc/passwd" }));
        assert_eq!(r["isError"], true, "{r}");
    }

    #[test]
    fn stdio_逐行_每行合法_jsonrpc_通知不回() {
        let dir = crate::test_dir("mcp-stdio");
        let mut api = rooted_api(&dir);
        let input = concat!(
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-06-18\"}}\n",
            "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n",
            "not json\n",
            "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\"}\n",
        );
        let mut out: Vec<u8> = Vec::new();
        serve_stdio(&mut api, std::io::Cursor::new(input.as_bytes()), &mut out).unwrap();
        let text = String::from_utf8(out).unwrap();
        let lines: Vec<Value> = text
            .lines()
            .map(|l| serde_json::from_str(l).expect("每行須為合法 JSON"))
            .collect();
        assert_eq!(lines.len(), 3, "通知不回應，其餘三行各一回應：{text}");
        assert_eq!(lines[0]["id"], 1);
        assert_eq!(lines[1]["error"]["code"], -32700);
        assert_eq!(lines[2]["result"]["tools"].as_array().unwrap().len(), 14);
    }

    #[test]
    fn 批次陣列逐筆回應() {
        let dir = crate::test_dir("mcp-batch");
        let mut api = rooted_api(&dir);
        let r = dispatch(
            &mut api,
            &json!([
                { "jsonrpc": "2.0", "id": 1, "method": "ping" },
                { "jsonrpc": "2.0", "method": "notifications/initialized" },
                { "jsonrpc": "2.0", "id": 2, "method": "bogus" },
            ]),
        )
        .unwrap();
        let arr = r.as_array().unwrap();
        assert_eq!(arr.len(), 2);
        assert_eq!(arr[1]["error"]["code"], -32601);
        assert!(dispatch(&mut api, &json!([])).unwrap()["error"]["code"] == -32600);
    }

    #[test]
    fn base64_已知向量() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64(&[0x89, b'P', b'N', b'G']), "iVBORw==");
    }
}
