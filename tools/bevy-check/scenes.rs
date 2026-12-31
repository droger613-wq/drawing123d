//! 檢查匯出的場景：點方塊換到二樓、從入口出現、播那個場景的動畫，再由遊戲換回來。
//! 模型與積木由 `scenes.py` 產生。

use bevy::input::InputSystems;
use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};
use drawing123d::{Clips, Model, ModelReady, Part, Scenes};

const WAIT: f32 = 3.0;

pub fn plugin(app: &mut App) {
    app.init_resource::<Script>().add_observer(|_: On<ModelReady>, time: Res<Time>, mut script: ResMut<Script>| {
        script.ready += 1;
        if script.ready == 1 {
            script.next = time.elapsed_secs() + 5.0;
        }
    });
    app.add_systems(PreUpdate, act.after(InputSystems));
    app.add_systems(Update, give_up);
}

#[derive(Resource)]
struct Script {
    step: usize,
    next: f32,
    /// 模型放好幾次。
    ready: u32,
    /// 正在按的位置與按了幾幀。
    hand: Option<(Vec2, u32)>,
}

impl Default for Script {
    fn default() -> Self {
        Self { step: 0, next: f32::INFINITY, ready: 0, hand: None }
    }
}

fn give_up(time: Res<Time>, mut exit: MessageWriter<AppExit>) {
    if time.elapsed_secs() > 180.0 {
        error!("等了 180 秒還沒完成");
        exit.write(AppExit::error());
    }
}

fn act(
    time: Res<Time>,
    mut script: ResMut<Script>,
    mut window: Single<&mut Window>,
    mut buttons: ResMut<ButtonInput<MouseButton>>,
    mut scenes: ResMut<Scenes>,
    mut clips: ResMut<Clips>,
    view: Single<(&Camera, &GlobalTransform)>,
    models: Query<&Transform, With<Model>>,
    parts: Query<(&Part, &GlobalTransform)>,
    texts: Query<(&Text, &InheritedVisibility)>,
    mut commands: Commands,
    mut exit: MessageWriter<AppExit>,
) {
    if let Some((at, frame)) = script.hand {
        window.set_cursor_position(Some(at));
        match frame {
            1 => buttons.press(MouseButton::Left),
            3 => buttons.release(MouseButton::Left),
            _ => {}
        }
        script.hand = (frame < 3).then_some((at, frame + 1));
        script.next = time.elapsed_secs() + WAIT * 2.0;
        return;
    }
    if time.elapsed_secs() < script.next {
        return;
    }
    script.next = time.elapsed_secs() + WAIT;
    script.step += 1;
    let mut ids: Vec<&str> = parts.iter().map(|p| p.0.id.as_str()).collect();
    ids.sort_unstable();
    let near = |id: &str, want: Vec3| parts.iter().any(|(p, at)| p.id == id && at.translation().distance(want) < 1e-3);
    let says = |want: &str| texts.iter().any(|(t, shown)| t.0 == want && shown.get());
    let (step, ready) = (script.step, script.ready);
    let mut want = |ok: bool, what: &str| {
        if !ok {
            let places: Vec<_> = parts.iter().map(|(p, at)| (&p.id, at.translation())).collect();
            let shown: Vec<_> = texts.iter().map(|(t, _)| &t.0).collect();
            error!("第 {step} 步：{what}；放好 {ready} 次，物件 {places:?}，文字 {shown:?}");
            exit.write(AppExit::error());
        }
    };
    match step {
        1 => {
            want(scenes.list().len() == 2 && ids == [HERO], "一開始只有一樓");
            want(says("一樓") && clips.playing().is_none(), "一樓的文字；有積木時動畫不自己播");
            shoot(&mut commands, "first");
            let (camera, eye) = *view;
            let at = camera.world_to_viewport(eye, Vec3::new(0.0, 0.05, 0.05)).expect("在畫面外");
            script.hand = Some((at, 0));
        }
        2 => {
            let mut other = [VISITOR, TABLE];
            other.sort_unstable();
            want(scenes.now().name == "二樓" && !scenes.busy() && ready == 2, "換到二樓");
            want(ids == other && models.iter().count() == 1, "一樓的物件拿掉了");
            want(near(VISITOR, Vec3::new(0.0, 0.03, -0.2)), "從入口出現");
            want(near(TABLE, Vec3::new(-0.2, 0.0, 0.0)), "其他物件在原位");
            want(says("42"), "變數帶過來");
            shoot(&mut commands, "second");
            want(clips.list().len() == 1 && !clips.play("一樓動畫") && clips.play("二樓動畫"), "只有這個場景的動畫");
        }
        3 => {
            want(near(TABLE, Vec3::new(-0.2, 0.07, 0.0)), "播的是二樓的動畫");
            want(!scenes.go("三樓") && scenes.go("場景 1"), "用名稱換場景");
        }
        4 => {
            want(ids == [HERO] && says("一樓") && ready == 3, "回到一樓重新開始");
        }
        _ => {
            info!("檢查通過");
            exit.write(AppExit::Success);
        }
    }
}

fn shoot(commands: &mut Commands, name: &str) {
    let folder = std::env::var("SHOTS").unwrap_or_else(|_| ".".into());
    commands.spawn(Screenshot::primary_window()).observe(save_to_disk(format!("{folder}-{name}.png")));
}
