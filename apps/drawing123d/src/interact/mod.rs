//! 「互動」：放置節點、選路徑或面、設定自由度，預覽時直接拖動物件。
//!
//! 節點草稿與拖好的姿態都只在這裡，不改文件；「完成」「設為目前位置」
//! 才各送一筆 Command，所以取消不留痕、每步只佔一筆復原。
//! 視口事件與出口由 `app/interact_ui.rs` 接上，計算在 `geom::interact`。

pub(crate) mod camera_pad;
pub(crate) mod camera_panel;
pub(crate) mod camera_rig;
pub(crate) mod dot;
pub(crate) mod figure_panel;
pub(crate) mod figure_rig;
mod figure_rig_panel;
pub(crate) mod figure_motion;
pub(crate) mod figure_motion_panel;
pub(crate) mod figure_play;
pub(crate) mod guide_act;
pub(crate) mod guide_caption;
pub(crate) mod guide_film;
pub(crate) mod guide_next;
pub(crate) mod guide_panel;
pub(crate) mod guide_voice;
pub(crate) mod guide_watch;
mod panel;
pub(crate) mod places_mark;
pub(crate) mod places_panel;
pub(crate) mod scene_map;
mod track_panel;

use crate::blocks::play::Play;
use doc::Doc;
use geom::LengthUnit;
use geom::anim::math::M4;
use geom::anim::{AnimScene, AnimTarget};
use geom::interact::{AXES, Grab, InteractNode, InteractSetup, Locals, TrackShape, Values, node_frame, set_track};
use glam::DMat4;
use i18n::I18n;
use std::rc::Rc;

/// 互動各面板的寬度。
const WIDTH: f32 = 330.0;

/// 正在放置或編輯的節點，按「完成」才寫進文件。
pub(crate) struct Draft {
    pub(crate) node: InteractNode,
    pub(crate) is_new: bool,
    /// 下一次點選用來決定「接在」哪個物件。
    pub(crate) pick_attach: bool,
    pub(crate) hover: Option<dot::Handle>,
    pub(crate) drag: Option<dot::DotDrag>,
    /// 沿路徑或面移動時有值：畫面上的點選用來選路徑，不放圓點。
    pub(crate) along: Option<Along>,
}

/// 正在選的路徑或面。
pub(crate) struct Along {
    /// 接觸點取離這裡最近的位置（世界座標）。
    pub(crate) contact: [f64; 3],
    pub(crate) follow: bool,
    /// 這次點到的；編輯舊的而還沒改選時為 `None`。
    pub(crate) picked: Option<(AnimTarget, TrackShape)>,
}

impl Draft {
    /// 依點到的路徑或面重設節點；失敗時草稿不變。
    pub(crate) fn set_along(&mut self, scene: &AnimScene, source: AnimTarget, shape: TrackShape) -> Result<(), String> {
        let Some(along) = &mut self.along else { return Ok(()) };
        set_track(scene, &mut self.node, Some(source.clone()), &shape, along.contact, along.follow)?;
        along.picked = Some((source, shape));
        Ok(())
    }

    /// 改「跟著轉向」；範圍維持原來的設定。
    pub(crate) fn set_follow(&mut self, scene: &AnimScene, follow: bool) -> Result<(), String> {
        let Some(along) = &mut self.along else { return Ok(()) };
        along.follow = follow;
        if let Some((source, shape)) = along.picked.clone() {
            let (dofs, on_track) = (self.node.dofs, self.node.track.is_some());
            self.set_along(scene, source, shape)?;
            if on_track && self.node.track.is_some() {
                self.node.dofs = dofs;
            }
        } else if let Some(t) = &mut self.node.track {
            t.follow = follow;
        }
        Ok(())
    }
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
    /// 從空白處或不能動的物件拖曳：轉視角，記住上次的游標位置。
    pub(crate) turn: Option<[f32; 2]>,
    /// 改照動畫段落走的物件，只在試玩積木時有。
    pub(crate) fixed: Locals,
    /// 試玩積木時有值：節點由積木帶動，沿用同一套拖動與姿態。
    pub(crate) play: Option<Play>,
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

/// 節點所在物件和其他物件的接觸處，照（文件版次, 物件, 網格數）快取。
pub(crate) struct Contacts {
    pub(crate) key: (u64, AnimTarget, usize),
    pub(crate) list: Rc<Vec<viewport::contact::Contact>>,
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
    pub(crate) contacts: Option<Contacts>,
}

impl InteractState {
    /// 放置或預覽中：視口的點選與拖拉由互動接手。
    pub(crate) fn busy(&self) -> bool {
        self.draft.is_some() || self.preview.is_some()
    }

    /// 試玩中的積木。
    pub(crate) fn play(&self) -> Option<&Play> {
        self.preview.as_ref()?.play.as_ref()
    }

    pub(crate) fn play_mut(&mut self) -> Option<&mut Play> {
        self.preview.as_mut()?.play.as_mut()
    }

    /// 面板可以改值與套用的預覽；試玩時由積木控制，面板不插手。
    pub(crate) fn editable_preview(&self) -> Option<&Preview> {
        self.preview.as_ref().filter(|p| p.play.is_none())
    }

    /// 狀態列提示的翻譯 key。
    pub(crate) fn hint_key(&self) -> Option<&'static str> {
        match (&self.draft, &self.preview) {
            (Some(d), _) if d.pick_attach => Some("panel.interact.attach_pick_hint"),
            (Some(d), _) if d.along.is_some() => Some("panel.interact.track_hint"),
            (Some(_), _) => Some("panel.interact.place_hint"),
            (None, Some(p)) if p.play.is_some() => Some("panel.blocks.play_hint"),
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
    /// 選一條路徑或一片面讓物件沿著走。
    BeginTrack(AnimTarget),
    /// 改「跟著轉向」。
    Follow(bool),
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
