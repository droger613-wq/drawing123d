//! 解說：一步一步介紹模型。每一步換好場景之後發一次 [`Begin`]，鏡頭、標示、人物各自照著準備。

mod acts;
mod boxes;
mod mark;
mod panel;
mod run;
mod script;
mod shot;
mod voice;

use crate::clips::{self, Clips};
use crate::scenes::{Enter, Scenes, Shown};
use bevy::prelude::*;
use run::Run;
use script::{Leave, Script, Step};

/// 畫面停頓過久時一幀最多走這麼多秒。
const MAX_DT: f32 = 0.1;

/// 解說播到哪裡；檔案有解說時才有。
///
/// ```ignore
/// fn help(keys: Res<ButtonInput<KeyCode>>, mut guide: ResMut<Guide>) {
///     if keys.just_pressed(KeyCode::F1) {
///         guide.open();
///     }
/// }
/// ```
#[derive(Resource)]
pub struct Guide {
    script: Script,
    run: Run,
    english: bool,
    muted: bool,
    on: bool,
    /// 換了一步，還沒照它準備。
    due: bool,
    /// 這一步的場景準備好了。
    here: bool,
    /// 鏡頭到位後再過幾秒才播動畫（人物的手碰到了）。
    cue: f32,
    rolling: bool,
    /// 換過幾次步驟，旁白才知道要停。
    turns: u32,
    /// 按鈕與說明要重畫。
    stale: bool,
}

/// 開始演現在這一步；`lead` 是鏡頭移過來要幾秒。
#[derive(Event)]
struct Begin {
    lead: f32,
}

impl Guide {
    pub(crate) fn read() -> Self {
        let script: Script = serde_json::from_str(include_str!("guide.json")).expect("guide.json 的格式不正確，請重新匯出");
        let english = script.english;
        Self {
            script,
            run: Run::default(),
            english,
            muted: false,
            on: true,
            due: false,
            here: false,
            cue: 0.0,
            rolling: false,
            turns: 0,
            stale: true,
        }
    }

    /// 第一步在第幾個場景。
    pub(crate) fn opening(&self) -> usize {
        self.script.steps[0].scene
    }

    /// 正在解說。
    pub fn active(&self) -> bool {
        self.on
    }

    /// 現在是第幾步，從 0 開始。
    pub fn step(&self) -> usize {
        self.run.at
    }

    /// 一共有幾步。
    pub fn count(&self) -> usize {
        self.script.steps.len()
    }

    /// 從第一步開始；進行中的遊戲會重新開始。
    pub fn open(&mut self) {
        self.on = true;
        self.run = Run { auto: self.run.auto, ..default() };
        self.turned();
    }

    /// 結束解說，回到遊戲。
    pub fn close(&mut self) {
        self.on = false;
        self.run.auto = false;
        self.stale = true;
    }

    /// 清單的下一步；要選或已經看完時回傳 `false`。
    pub fn next(&mut self) -> bool {
        let done = self.on && self.run.forward(&self.script.steps);
        self.turned_if(done)
    }

    /// 回到剛才那一步；沒有時回傳 `false`。
    pub fn back(&mut self) -> bool {
        let done = self.on && self.run.back();
        self.turned_if(done)
    }

    /// 選這一步的第 `choice` 個選項；沒有時回傳 `false`。
    pub fn choose(&mut self, choice: usize) -> bool {
        let Some(to) = self.now().choices.get(choice).filter(|_| self.on).map(|c| c.to) else { return false };
        match to {
            Some(to) => {
                self.run.jump(to);
                self.turned();
            }
            None => self.close(),
        }
        true
    }

    /// 自動換下一步。
    pub fn auto(&mut self, on: bool) {
        // 看完了再按自動播放，就從頭開始
        let again = on && self.now().leave == Leave::End && self.run.over(self.now());
        self.run.auto = on;
        self.stale = true;
        if again {
            self.open();
        }
    }

    fn turned_if(&mut self, done: bool) -> bool {
        if done {
            self.turned();
        }
        done
    }

    fn turned(&mut self) {
        (self.due, self.stale) = (true, true);
        self.turns = self.turns.wrapping_add(1);
    }

    fn now(&self) -> &Step {
        &self.script.steps[self.run.at]
    }

    /// 這一步的鏡頭已經到位。
    fn arrived(&self) -> bool {
        self.here && self.run.secs >= self.run.lead
    }

    /// 場景準備好了，開始演這一步。
    fn begin(&mut self, lead: f32, commands: &mut Commands) {
        self.run.enter(lead);
        (self.here, self.due, self.rolling, self.cue) = (true, false, false, 0.0);
        commands.trigger(Begin { lead });
    }
}

pub(crate) fn add(app: &mut App, guide: Guide) {
    if guide.script.audible() {
        crate::speaker::add(app);
        app.add_systems(Update, voice::speak.after(tick));
    }
    app.insert_resource(guide)
        .add_observer(arrive)
        .add_observer(cue_clip)
        .add_systems(Update, away.run_if(resource_exists_and_changed::<Enter>).before(turn))
        .add_systems(Update, (panel::press, turn, tick).chain().before(clips::apply).before(crate::camera::control))
        .add_systems(Update, panel::draw.after(tick));
    panel::add(app);
    shot::add(app);
    mark::add(app);
    acts::add(app);
}

/// 換場景的途中先停住。
fn away(mut guide: ResMut<Guide>) {
    guide.here = false;
}

/// 新的場景看得到了。
fn arrive(_: On<Shown>, mut guide: ResMut<Guide>, scenes: Res<Scenes>, mut commands: Commands) {
    if guide.on && !scenes.leaving() && scenes.current() == guide.now().scene {
        guide.begin(0.0, &mut commands);
    }
}

/// 開始、結束，以及換到另一步。
fn turn(mut guide: ResMut<Guide>, mut scenes: ResMut<Scenes>, mut commands: Commands) {
    if guide.on != scenes.touring() {
        let scene = if guide.on { guide.now().scene } else { scenes.current() };
        scenes.tour(guide.on, scene);
        (guide.here, guide.due) = (false, false);
    } else if guide.on && guide.due {
        guide.due = false;
        if guide.here && scenes.current() == guide.now().scene {
            let lead = if guide.now().view.is_some() { guide.script.lead } else { 0.0 };
            guide.begin(lead, &mut commands);
        } else {
            guide.here = false;
            scenes.visit(guide.now().scene);
        }
    }
}

fn cue_clip(_: On<Begin>, guide: Res<Guide>, mut clips: ResMut<Clips>) {
    let (clip, plays) = guide.run.clip(&guide.script.steps);
    clips.cue(clip, !plays);
}

/// 計時：該播動畫時播，停夠了就換下一步。
fn tick(time: Res<Time>, mut guide: ResMut<Guide>, mut clips: ResMut<Clips>) {
    if !guide.on || !guide.here || guide.due {
        return;
    }
    let guide = &mut *guide;
    let auto = guide.run.auto;
    let next = guide.run.tick(time.delta_secs().min(MAX_DT), &guide.script.steps);
    guide.stale |= auto != guide.run.auto;
    if !guide.rolling && guide.run.secs >= guide.run.lead + guide.cue {
        guide.rolling = true;
        if guide.now().clip.is_some() {
            clips.pause(false);
        }
    }
    if next {
        guide.next();
    }
}
