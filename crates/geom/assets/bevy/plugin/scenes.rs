//! 場景：現在在哪一個，以及換到別的場景。

use crate::setup::{Landing, SceneSetup, Setup};
use bevy::prelude::*;
use serde_json::{Map, Value};

/// 自己換場景時淡出加淡入幾秒。
const FADE: f32 = 0.4;
/// 新場景太久還沒準備好就先淡入。
const WAIT: f32 = 10.0;

/// 一個場景。
#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    pub id: String,
    pub name: String,
}

/// 模型裡的場景。換場景時舊的 [`Model`](crate::Model) 會拿掉，新的放好後再發一次
/// [`ModelReady`](crate::ModelReady)。
///
/// ```ignore
/// fn upstairs(mut scenes: ResMut<Scenes>) {
///     scenes.go("二樓");
/// }
/// ```
#[derive(Resource)]
pub struct Scenes {
    list: Vec<Scene>,
    setups: Vec<SceneSetup>,
    now: usize,
    trip: Option<Trip>,
    /// 解說中：積木與物理停住。
    touring: bool,
    /// 全部場景一共有幾段動畫。
    animations: usize,
}

/// 正在換場景。
struct Trip {
    to: Enter,
    stage: Stage,
    /// 這一段過了幾秒。
    past: f32,
    /// 淡出或淡入幾秒。
    half: f32,
    /// 新場景畫得出來了。
    shown: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Out,
    Load,
    In,
}

/// 進到一個場景；一換成新的，各部分就照它重新準備。
#[derive(Resource, Clone)]
pub(crate) struct Enter {
    pub(crate) scene: usize,
    /// 從入口出現的物件。
    pub(crate) land: Option<Landing>,
    /// 帶過來的變數。
    pub(crate) vars: Map<String, Value>,
}

/// 量好模型的大小，可以給人看了。
#[derive(Event)]
pub(crate) struct Shown;

#[derive(Component)]
pub(crate) struct Curtain;

impl Scenes {
    pub fn list(&self) -> &[Scene] {
        &self.list
    }

    /// 現在在哪個場景；淡出時還是原來的。
    pub fn now(&self) -> &Scene {
        &self.list[self.now]
    }

    /// 正在換場景。
    pub fn busy(&self) -> bool {
        self.trip.is_some()
    }

    /// 換到另一個場景，或讓現在的場景重新開始；`place` 是場景的名稱或 id，也可以是「場景 id/入口 id」。
    /// 沒有這個地方時回傳 `false`。
    pub fn go(&mut self, place: &str) -> bool {
        self.travel(place, FADE, Map::new())
    }

    /// `secs` 是淡出加淡入的秒數，`vars` 是帶過去的變數。
    pub(crate) fn travel(&mut self, place: &str, secs: f32, vars: Map<String, Value>) -> bool {
        let Some((scene, land)) = self.find(place) else { return false };
        let half = (secs / 2.0).max(0.0);
        // 還沒亮回來就又要換：從現在的暗度接著變暗
        let past = self.trip.as_ref().map_or(0.0, |t| t.dark() * half);
        self.trip = Some(Trip { to: Enter { scene, land, vars }, stage: Stage::Out, past, half, shown: false });
        true
    }

    fn find(&self, place: &str) -> Option<(usize, Option<Landing>)> {
        for (i, s) in self.setups.iter().enumerate() {
            if s.id == place {
                return Some((i, None));
            }
            let entry = place.strip_prefix(s.id.as_str()).and_then(|rest| rest.strip_prefix('/'));
            if let Some(entry) = entry.and_then(|id| s.entries.iter().find(|e| e.id == id)) {
                return Some((i, entry.land.clone()));
            }
        }
        self.setups.iter().position(|s| s.name == place).map(|i| (i, None))
    }

    pub(crate) fn setup(&self, scene: usize) -> &SceneSetup {
        &self.setups[scene]
    }

    pub(crate) fn current(&self) -> usize {
        self.now
    }

    /// 全部場景一共有幾段動畫。
    pub(crate) fn animations(&self) -> usize {
        self.animations
    }

    pub(crate) fn touring(&self) -> bool {
        self.touring
    }

    /// 開始或結束解說，重新進到第 `scene` 個場景；解說和積木動過的東西才會還原。
    pub(crate) fn tour(&mut self, on: bool, scene: usize) {
        self.touring = on;
        self.visit(scene);
    }

    /// 換到第 `scene` 個場景。
    pub(crate) fn visit(&mut self, scene: usize) {
        let id = self.setups[scene].id.clone();
        self.travel(&id, FADE, Map::new());
    }

    /// 還沒離開原來的場景。
    pub(crate) fn leaving(&self) -> bool {
        self.trip.as_ref().is_some_and(|t| t.stage == Stage::Out)
    }
}

impl Trip {
    /// 多暗，0 到 1。
    fn dark(&self) -> f32 {
        let part = if self.half > 0.0 { (self.past / self.half).min(1.0) } else { 1.0 };
        match self.stage {
            Stage::Out => part,
            Stage::Load => 1.0,
            Stage::In => 1.0 - part,
        }
    }
}

/// 淡出、換場景和解說的時候停住，其他時候才推進互動。
pub(crate) fn playing(scenes: &Scenes) -> bool {
    !scenes.touring && scenes.trip.as_ref().is_none_or(|t| t.stage == Stage::In)
}

/// `touring` 是一開始就在解說。
pub(crate) fn add(app: &mut App, setup: Setup, touring: bool) {
    let Setup { start, scenes: setups, animations } = setup;
    let list = setups.iter().map(|s| Scene { id: s.id.clone(), name: s.name.clone() }).collect();
    app.insert_resource(Scenes { list, setups, now: start, trip: None, touring, animations })
        .add_observer(|_: On<Shown>, mut scenes: ResMut<Scenes>| {
            if let Some(trip) = &mut scenes.trip {
                trip.shown = true;
            }
        })
        .add_systems(Startup, spawn_curtain)
        // 在 Update 之前換，各部分在同一幀裡一起準備
        .add_systems(PreUpdate, tick);
}

fn spawn_curtain(mut commands: Commands) {
    let whole = Node { position_type: PositionType::Absolute, width: percent(100), height: percent(100), ..default() };
    commands.spawn((Curtain, whole, BackgroundColor(Color::NONE), Visibility::Hidden, GlobalZIndex(i32::MAX), Pickable::IGNORE));
}

fn tick(
    time: Res<Time>,
    mut scenes: ResMut<Scenes>,
    curtain: Single<(&mut BackgroundColor, &mut Visibility), With<Curtain>>,
    mut commands: Commands,
) {
    if scenes.trip.is_none() {
        return;
    }
    let Scenes { trip: slot, now, .. } = &mut *scenes;
    let Some(trip) = slot else { return };
    trip.past += time.delta_secs().min(0.1);
    match trip.stage {
        Stage::Out if trip.past >= trip.half => {
            *now = trip.to.scene;
            commands.insert_resource(trip.to.clone());
            (trip.stage, trip.past, trip.shown) = (Stage::Load, 0.0, false);
        }
        Stage::Load if trip.shown || trip.past > WAIT => (trip.stage, trip.past) = (Stage::In, 0.0),
        _ => {}
    }
    let done = trip.stage == Stage::In && trip.past >= trip.half;
    let (mut color, mut visible) = curtain.into_inner();
    color.0 = Color::BLACK.with_alpha(trip.dark());
    *visible = if done { Visibility::Hidden } else { Visibility::Inherited };
    if done {
        *slot = None;
    }
}
