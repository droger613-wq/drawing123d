//! 工具目錄的「建築」分類：牆、樓板、門、窗。

use super::catalog::{Category, tool};
use super::{Act, ChromeCtx};
use crate::app::build_ui::DrawKind;
use crate::input::Armed;
use geom::build::OpeningKind;

impl ChromeCtx<'_> {
    pub(super) fn cat_build(&self) -> Category {
        let armed = |k| self.core.armed == Some(Armed::Opening(k));
        Category {
            id: "build",
            icon: "wall",
            label: "tool.cat.build.label",
            tip: "tool.cat.build.tip",
            shows_active: true,
            tools: vec![
                tool("wall", "tool.wall.label", "tool.wall.tip", Act::Build(DrawKind::Wall)),
                tool("slab", "tool.slab.label", "tool.slab.tip", Act::Build(DrawKind::Slab)),
                tool("door", "tool.door.label", "tool.door.tip", Act::Opening(OpeningKind::Door)).active(armed(OpeningKind::Door)),
                tool("window", "tool.window.label", "tool.window.tip", Act::Opening(OpeningKind::Window))
                    .active(armed(OpeningKind::Window)),
            ],
        }
    }
}
