//! 「互動」→「節點」：放置節點、設定自由度、預覽時直接拖動物件。
//!
//! 節點草稿與拖好的姿態都只在這裡，不改文件；「完成」「設為目前位置」
//! 才各送一筆 Command，所以取消不留痕、每步只佔一筆復原。
//! 視口事件與出口由 `app/interact_ui.rs` 接上，計算在 `geom::interact`。

pub(crate) mod axis;
pub(crate) mod dot;
mod panel;

use doc::Doc;
use geom::LengthUnit;
use geom::anim::math::M4;
use geom::anim::{AnimScene, AnimTarget};
use geom::interact::{AXES, Grab, InteractNode, InteractSetup, Values, node_frame};
use glam::DMat4;
use i18n::I18n;
use std::rc::Rc;

/// 正在放置或編輯的節點，按「完成」才寫進文件。
pub(crate) struct Draft {
    pub(crate) node: InteractNode,
    pub(crate) is_new: bool,
    /// 下一次點選用來決定「接在」哪個物件。
    pub(crate) pick_attach: bool,
    pub(crate) hover: Option<dot::Handle>,
    pub(crate) drag: Option<dot::DotDrag>,
}

impl Draft {
    /// 節點目前的世界座標系。
    pub(crate) fn frame(&self, scene: &AnimScene) -> Option<DMat4> {
        node_frame(scene, &InteractSetup::default(), &Values::new(), &self.node)
            .map(|m| DMat4::from_cols_array(&m))
    }
}

pub(crate) struct PreviewDrag {
    pub(crate) grab: Grab,
    pub(crate) base: M4,
}

/// 預覽中的姿態；結束預覽就丟掉，模型不變。
#[derive(Default)]
pub(crate) struct Preview {
    pub(crate) values: Values,
    pub(crate) drag: Option<PreviewDrag>,
}

impl Preview {
    pub(crate) fn value(&self, node: &InteractNode) -> [f64; AXES] {
        self.values.get(&node.id).copied().unwrap_or(node.value)
    }

    /// 有沒有拖離模型目前的位置。
    pub(crate) fn moved(&self, setup: &InteractSetup) -> bool {
        setup.nodes.iter().any(|n| self.value(n) != n.value)
    }
}

#[derive(Default)]
pub(crate) struct InteractState {
    pub(crate) open: bool,
    pub(crate) draft: Option<Draft>,
    pub(crate) preview: Option<Preview>,
    /// 開始放置或預覽時的文件版次；文件被別的操作改掉就結束。
    pub(crate) rev: u64,
    /// 場景階層快取：(文件版次, 場景)。
    pub(crate) scene: Option<(u64, Rc<AnimScene>)>,
}

impl InteractState {
    /// 放置或預覽中：視口的點選與拖拉由互動接手。
    pub(crate) fn busy(&self) -> bool {
        self.draft.is_some() || self.preview.is_some()
    }

    /// 狀態列提示的翻譯 key。
    pub(crate) fn hint_key(&self) -> Option<&'static str> {
        match (&self.draft, &self.preview) {
            (Some(d), _) if d.pick_attach => Some("panel.interact.attach_pick_hint"),
            (Some(_), _) => Some("panel.interact.place_hint"),
            (None, Some(_)) => Some("panel.interact.preview_hint"),
            (None, None) => None,
        }
    }
}

pub(crate) struct InteractCore<'a> {
    pub(crate) doc: &'a Doc,
    pub(crate) i18n: &'a I18n,
    pub(crate) unit: LengthUnit,
    pub(crate) scene: Rc<AnimScene>,
    /// 目前選取的物件；沒選或選了多個時為 `None`。
    pub(crate) target: Option<AnimTarget>,
    /// 不能開始放置或預覽的原因（翻譯 key）。
    pub(crate) blocked: Option<&'static str>,
}

pub(crate) enum InteractExit {
    Begin(AnimTarget),
    Commit,
    Cancel,
    Delete(String),
    StartPreview,
    /// 面板改了預覽的值，重算姿態。
    Refresh,
    Home,
    Apply,
    EndPreview,
    /// 匯出可在瀏覽器拖動的 HTML。
    ExportHtml,
}

pub(crate) struct InteractCtx<'a> {
    pub(crate) state: &'a mut InteractState,
    pub(crate) core: InteractCore<'a>,
    pub(crate) exits: &'a mut Vec<InteractExit>,
}

/// 物件的顯示名稱；沒有名稱的組裝零件用 id。
pub(crate) fn target_name(scene: &AnimScene, target: &AnimTarget) -> String {
    match scene.nodes.get(target) {
        Some(n) if !n.name.is_empty() => n.name.clone(),
        _ => target.leaf_id().to_owned(),
    }
}
