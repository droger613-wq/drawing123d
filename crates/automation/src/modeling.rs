//! `model`：網格造型（0.38.0）的檔案導向入口，組一筆 op 走 `run`。

use crate::args::{ModelArgs, RunArgs};
use crate::{Api, ApiError, ApiResult, Code};
use serde_json::json;

impl Api {
    pub fn model(&mut self, a: &ModelArgs) -> ApiResult {
        let op = match a.op.as_str() {
            "decimate" => json!({"op":"mesh_decimate","id":a.id,
                "target_faces":a.target_faces,"ratio":a.ratio}),
            "shell" => json!({"op":"mesh_shell","id":a.id,
                "thickness":a.thickness.unwrap_or(0.0),"open_top":a.open_top}),
            "bevel" => json!({"op":"mesh_bevel","id":a.id,
                "width":a.width.unwrap_or(0.0)}),
            "subsurf" => json!({"op":"mesh_subsurf","id":a.id,
                "levels":a.levels.unwrap_or(1)}),
            other => {
                return Err(ApiError::new(
                    Code::Usage,
                    format!("op must be decimate, shell, bevel or subsurf, got '{other}'"),
                )
                .with_field("op"))
            }
        };
        self.run(&RunArgs {
            file: a.file.clone(),
            ops: vec![op],
            out: a.out.clone(),
            in_place: a.in_place,
            dry_run: a.dry_run,
            force: a.force,
        })
    }
}
