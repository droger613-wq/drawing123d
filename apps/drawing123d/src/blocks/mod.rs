//! 互動積木的編輯器：用積木排出「發生什麼事時做什麼」。
//!
//! 積木存在文件的 `interact.logic`；這裡只有編輯中的狀態。每次改動送出整份積木，
//! 佔一筆復原，和主程式共用。拖曳中與打字中都不改文件。

mod canvas;
mod edit;
mod exchange;
mod functions;
mod layout;
mod menu;
pub(crate) mod pad;
mod paint;
mod palette;
mod panel;
pub(crate) mod physics;
pub(crate) mod play;
mod side;
mod snap;
pub(crate) mod text;
mod travel;

use eframe::egui::{self, Vec2, vec2};
use i18n::I18n;
use logic_ast::{Category, Issue, Stack, Workspace};
use std::collections::HashSet;
use std::rc::Rc;
pub(crate) use exchange::{Incoming, Merged};
pub(crate) use travel::Travel;
use text::Lookup;

/// 文件目前的積木與檢查結果；文件改變才重建。
pub(crate) struct Model {
    pub(crate) ws: Workspace,
    pub(crate) look: Lookup,
    pub(crate) issues: Vec<Issue>,
    /// 檔案裡的積木讀不出來；這時不能編輯，免得蓋掉。
    pub(crate) broken: bool,
}

/// 拖曳中的一串積木。
pub(crate) struct Drag {
    pub(crate) stack: Stack,
    /// 拿走這一串之後剩下的。
    pub(crate) base: Workspace,
    /// 按下的位置離這一串左上角多遠（畫布座標）。
    pub(crate) grab: Vec2,
    /// 從清單拖出來的新積木。
    pub(crate) is_new: bool,
}

/// 一塊積木上的一個欄位。
#[derive(Clone, PartialEq)]
pub(crate) struct FieldAt {
    pub(crate) block: String,
    pub(crate) field: String,
}

pub(crate) struct Typing {
    pub(crate) at: FieldAt,
    pub(crate) text: String,
    /// 剛打開，還沒取得焦點。
    pub(crate) fresh: bool,
}

pub(crate) struct BlocksState {
    pub(crate) open: bool,
    /// 最近一次點在編輯器裡：刪除、複製、貼上作用在積木上。
    pub(crate) active: bool,
    pub(crate) selected: Option<String>,
    pub(crate) drag: Option<Drag>,
    /// 等使用者在 3D 畫面點物件，填進這個欄位。
    pub(crate) picking: Option<FieldAt>,
    pub(crate) model: Option<(u64, Rc<Model>)>,
    /// 按了試玩，正在準備物理。
    pub(crate) prep: Option<Prep>,
    /// 試玩中正在換場景。
    pub(crate) travel: Option<Travel>,
    /// 試玩走進別的場景之前的視角。
    pub(crate) home_view: Option<viewport::Camera>,
    /// 選取的積木用到的物件（最上層編號），在 3D 畫面亮起。
    pub(crate) marks: HashSet<String>,
    marks_of: Option<(u64, String)>,
    typing: Option<Typing>,
    /// 打開中的選單與它的位置；最後一項是「這一幀才打開」。
    menu: Option<(FieldAt, egui::Rect, bool)>,
    clipboard: Option<Workspace>,
    /// 匯入的檔案，等使用者決定放旁邊還是取代。
    pub(crate) incoming: Option<Incoming>,
    /// 下一幀縮放到看得見全部。
    pub(crate) refit: bool,
    /// 按著搖桿與按鈕的手指。
    pub(crate) fingers: pad::Fingers,
    category: Category,
    show_palette: bool,
    show_side: bool,
    pan: Vec2,
    zoom: f32,
    /// 下一幀把這塊捲進畫面。
    reveal: Option<String>,
    canvas: egui::Rect,
    palette: egui::Rect,
}

impl Default for BlocksState {
    fn default() -> Self {
        Self {
            open: false,
            active: false,
            selected: None,
            drag: None,
            picking: None,
            model: None,
            prep: None,
            travel: None,
            home_view: None,
            marks: HashSet::new(),
            marks_of: None,
            typing: None,
            menu: None,
            clipboard: None,
            incoming: None,
            refit: false,
            fingers: Default::default(),
            category: Category::Event,
            show_palette: true,
            show_side: true,
            pan: vec2(16.0, 16.0),
            zoom: 1.0,
            reveal: None,
            canvas: egui::Rect::NOTHING,
            palette: egui::Rect::NOTHING,
        }
    }
}

/// 背景準備物理的結果；丟掉就等於取消。
pub(crate) struct Prep {
    pub(crate) rev: u64,
    pub(crate) setup: serde_json::Value,
    pub(crate) done: std::sync::mpsc::Receiver<Result<physics::PlayPhysics, String>>,
}

impl BlocksState {
    /// 放掉進行中的拖曳、打字、點選與試玩的準備；文件不變。
    pub(crate) fn stop(&mut self) {
        self.drag = None;
        self.typing = None;
        self.menu = None;
        self.picking = None;
        self.prep = None;
        self.incoming = None;
    }

    /// 按了試玩，還沒開始或正在換場景。
    pub(crate) fn preparing(&self) -> bool {
        self.prep.is_some() || self.travel.as_ref().is_some_and(Travel::away)
    }

    /// 選取這塊積木並捲進畫面。
    pub(crate) fn show(&mut self, id: String) {
        self.selected = Some(id.clone());
        self.reveal = Some(id);
    }

    pub(crate) fn menu_open(&self) -> bool {
        self.menu.is_some()
    }

    /// 選取的積木換了，或文件改了，才需要重算亮起的物件。
    pub(crate) fn marks_stale(&mut self, rev: u64) -> bool {
        let now = self.selected.clone().filter(|_| self.open).map(|id| (rev, id));
        let stale = self.marks_of != now;
        self.marks_of = now;
        stale
    }
}

pub(crate) struct BlocksCore<'a> {
    pub(crate) i18n: &'a I18n,
    pub(crate) model: &'a Model,
    /// 3D 畫面選取的物件，積木裡的寫法。
    pub(crate) target: Option<String>,
    /// 不能編輯的原因（翻譯 key）。
    pub(crate) blocked: Option<&'static str>,
    /// 試玩中正在執行的積木；沒在試玩時是 `None`。
    pub(crate) lit: Option<HashSet<String>>,
}

pub(crate) enum BlocksExit {
    /// 送出改好的積木。
    Set(Workspace),
    Play,
    Stop,
    /// 匯出可在瀏覽器操作的 HTML。
    ExportHtml,
    /// 選一個 Blockly 檔匯入。
    ImportFile,
    /// 匯入的檔案排好了，放進文件。
    Accept(Box<Merged>),
    /// 存成 Blockly 檔。
    ExportFile,
    /// 存成別的 Blockly 用的積木定義。
    ExportDefinitions,
    Close,
}

pub(crate) struct BlocksCtx<'a> {
    pub(crate) state: &'a mut BlocksState,
    pub(crate) core: BlocksCore<'a>,
    pub(crate) exits: &'a mut Vec<BlocksExit>,
}

impl BlocksCtx<'_> {
    fn tr(&self, key: &str) -> String {
        self.core.i18n.t(key).to_owned()
    }

    fn set(&mut self, ws: Workspace) {
        if ws != self.core.model.ws {
            self.exits.push(BlocksExit::Set(ws));
        }
    }
}
