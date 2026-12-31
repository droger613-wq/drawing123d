//! 檢查匯出的解說：打開就從第一步開始，人物開門、點亮起來的零件、換場景推桌子、選選項結束，再由遊戲打開一次，最後讓人物做自己的動作。
//! 模型與步驟由 `guide.py` 產生。

use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input::{ButtonState, InputSystems};
use bevy::mesh::skinning::SkinnedMesh;
use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};
use bevy::ui::UiGlobalTransform;
use drawing123d::{Figures, Guide, ModelReady, Part, Scenes};
use std::collections::BTreeMap;

/// 等這麼多秒還沒變成要的樣子就是不對；軟體算圖比較慢。
const LIMIT: f32 = 40.0;

pub fn plugin(app: &mut App) {
    app.init_resource::<Script>();
    app.add_observer(|_: On<ModelReady>, mut script: ResMut<Script>| script.ready = true);
    app.add_systems(PreUpdate, act.after(InputSystems));
}

#[derive(Resource, Default)]
struct Script {
    step: usize,
    /// 這一步從第幾秒開始。
    since: f32,
    ready: bool,
    /// 正在按的位置與按了幾幀。
    hand: Option<(Vec2, u32)>,
    failed: u32,
    /// 比較用的骨頭樣子：先是解說第一步的，解說結束後是站好的。
    bent: BTreeMap<String, Quat>,
}

type Words<'w, 's> =
    Query<'w, 's, (&'static Text, &'static ComputedNode, &'static UiGlobalTransform, &'static InheritedVisibility)>;

fn act(
    time: Res<Time>,
    mut script: ResMut<Script>,
    mut window: Single<&mut Window>,
    (mut buttons, mut keys): (ResMut<ButtonInput<MouseButton>>, MessageWriter<KeyboardInput>),
    screen: Single<Entity, With<Window>>,
    (scenes, mut guide, mut figures): (Res<Scenes>, ResMut<Guide>, ResMut<Figures>),
    view: Single<(&Camera, &GlobalTransform)>,
    parts: Query<(&Part, &GlobalTransform)>,
    skins: Query<&SkinnedMesh>,
    joints: Query<(&Name, &GlobalTransform)>,
    texts: Words,
    mut commands: Commands,
    mut exit: MessageWriter<AppExit>,
) {
    let now = time.elapsed_secs();
    if let Some((at, frame)) = script.hand {
        window.set_cursor_position(Some(at));
        match frame {
            1 => buttons.press(MouseButton::Left),
            3 => buttons.release(MouseButton::Left),
            _ => {}
        }
        script.hand = (frame < 3).then_some((at, frame + 1));
        script.since = now;
        return;
    }
    if !script.ready {
        script.since = now;
        return;
    }
    let (camera, eye) = *view;
    let place = |id: &str| parts.iter().find(|(p, _)| p.id == id).map(|(_, at)| at.translation());
    let near = |id: &str, want: Vec3| place(id).is_some_and(|at| at.distance(want) < 2e-3);
    let word = |want: &str| texts.iter().find(|(t, _, _, shown)| t.0 == want && shown.get());
    let on = |want: &str| word(want).map(|(_, _, at, _)| at.translation / window.scale_factor());
    let turn = |joint: &Entity| joints.get(*joint).ok().map(|(name, at)| (name.to_string(), at.rotation()));
    let bent: BTreeMap<String, Quat> = skins.iter().flat_map(|s| &s.joints).filter_map(turn).collect();
    let seen_from = |pos: Vec3| eye.translation().distance(pos) < 0.02;
    let same = |(name, at): (&String, &Quat)| script.bent.get(name).is_some_and(|was| was.angle_between(*at) < 0.02);
    let still = bent.len() == script.bent.len() && bent.iter().all(same);
    let start = Vec3::new(-0.2, 0.9, 0.45);
    let done = match script.step {
        0 => {
            guide.active() && guide.step() == 0 && guide.count() == 3 && on("請看門").is_some() && on("一樓").is_none()
                && near(DOOR, start) && seen_from(Vec3::new(2.5, 1.6, 2.5)) && !bent.is_empty()
        }
        // 手碰到門，門往上滑，手跟著；彎的人物也換了姿勢
        1 => {
            // 帶骨架的物件本身留在原地，要看骨頭；站好時最近的也有 0.5 公尺
            let bones = skins.iter().flat_map(|s| &s.joints).filter_map(|j| joints.get(*j).ok());
            let follows = place(DOOR).is_some_and(|door| bones.map(|b| b.1.translation()).any(|at| at.distance(door) < 0.4));
            guide.step() == 1 && near(DOOR, start + Vec3::Y * 0.1) && follows && bent != script.bent
                && seen_from(Vec3::new(-1.8, 1.6, 2.8)) && on("點亮起來的零件").is_some()
        }
        2 => scenes.now().name == "二樓" && guide.step() == 2 && near(TABLE, Vec3::new(0.3, 0.0, 0.0)) && on("看完了").is_some(),
        3 => !guide.active() && !scenes.busy() && near(TABLE, Vec3::ZERO) && on("看解說").is_some() && on("推桌子").is_none(),
        4 => guide.active() && !scenes.busy() && scenes.now().name != "二樓" && near(DOOR, start) && on("請看門").is_some(),
        5 => on("See the door").is_some() && on("Close guide").is_some(),
        6 => !guide.active() && !scenes.busy() && on("一樓").is_some() && on("Guide").is_some(),
        // 動作一直重複；停下來就站好；做一次會自己停
        7 => figures.playing(ARM).is_some() && !still,
        8 | 9 => figures.playing(ARM).is_none() && still,
        _ => {
            info!("檢查通過");
            exit.write(AppExit::Success);
            return;
        }
    };
    if !done {
        if now - script.since > if script.failed == 0 { LIMIT } else { 3.0 } {
            let places: Vec<_> = parts.iter().map(|(p, at)| (&p.id, at.translation())).collect();
            let shown: Vec<_> = texts.iter().filter(|t| t.3.get()).map(|(t, ..)| &t.0).collect();
            let (step, scene, eye) = (guide.step(), &scenes.now().name, eye.translation());
            error!("第 {} 項：解說第 {step} 步，場景 {scene}，鏡頭 {eye}，物件 {places:?}，文字 {shown:?}", script.step);
            shoot(&mut commands, "failed");
            (script.since, script.failed) = (now, script.failed + 1);
            // 截圖存好才結束
            if script.failed > 1 {
                exit.write(AppExit::error());
            }
        }
        return;
    }
    // 多停一下，截圖才是這一步的樣子
    if now - script.since < 2.0 {
        return;
    }
    shoot(&mut commands, &script.step.to_string());
    match script.step {
        0 => {
            script.bent = bent;
            keys.write(KeyboardInput {
                key_code: KeyCode::ArrowRight,
                logical_key: Key::ArrowRight,
                state: ButtonState::Pressed,
                text: None,
                repeat: false,
                window: *screen,
            });
        }
        1 => {
            let door = place(DOOR).and_then(|at| camera.world_to_viewport(eye, at + Vec3::Y * 0.1).ok());
            script.hand = Some((door.expect("在畫面外"), 0));
        }
        2 => script.hand = on("看完了").map(|at| (at, 0)),
        3 => guide.open(),
        4 => script.hand = on("English").map(|at| (at, 0)),
        5 => script.hand = on("Close guide").map(|at| (at, 0)),
        6 => {
            // 解說裡沒事做的人物會做「站著等」，和模型原來的樣子不同，所以重新記
            script.bent = bent;
            assert!(figures.play(ARM, "mo_1") && !figures.play(ARM, "沒有這一段"));
        }
        7 => figures.stop(ARM),
        8 => assert!(figures.once(ARM, "mo_1")),
        _ => {}
    }
    script.step += 1;
    script.since = now;
}

fn shoot(commands: &mut Commands, name: &str) {
    let folder = std::env::var("SHOTS").unwrap_or_else(|_| ".".into());
    commands.spawn(Screenshot::primary_window()).observe(save_to_disk(format!("{folder}-{name}.png")));
}
