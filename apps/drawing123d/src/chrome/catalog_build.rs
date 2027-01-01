//! 工具目錄的「建築」分類：牆、樓板、門、窗、樓梯、屋頂。

use super::catalog::{Category, tool};
use super::{Act, ChromeCtx};
use crate::app::build_stand_ui::StandKind;
use crate::app::build_ui::DrawKind;
use crate::input::Armed;
use geom::build::OpeningKind;

impl ChromeCtx<'_> {
    pub(super) fn cat_build(&self) -> Category {
        let armed = |k| self.core.armed == Some(Armed::Opening(k));
        let stand = |k| self.core.armed == Some(Armed::Stand(k));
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
                tool("stairs", "tool.stairs.label", "tool.stairs.tip", Act::Stand(StandKind::Stairs))
                    .active(stand(StandKind::Stairs)),
                tool("roof", "tool.roof.label", "tool.roof.tip", Act::Stand(StandKind::Roof)).active(stand(StandKind::Roof)),
                tool("components", "tool.components.label", "tool.components.tip", Act::Components)
                    .active(self.core.components_open || matches!(self.core.armed, Some(Armed::Component(_))))
                    .when(!self.core.part_editing && !self.core.shared_hole_editing),
            ],
        }
    }
}
