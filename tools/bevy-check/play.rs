//! 檢查匯出的互動：假裝有人點選、拖動、按鍵與回答，結果不對就以失敗結束。
//! 模型與積木由 `play.py` 產生。

use bevy::input::InputSystems;
use bevy::input::mouse::AccumulatedMouseMotion;
use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};
use bevy::text::{EditableText, TextEdit};
use drawing123d::{ModelCamera, ModelReady, Part};

/// 每一步之間等幾秒；軟體算圖比較慢。
const WAIT: f32 = 2.5;

pub fn plugin(app: &mut App) {
    app.add_observer(|_: On<ModelReady>, time: Res<Time>, mut commands: Commands| {
        commands.insert_resource(Script { next: time.elapsed_secs() + 5.0, ..default() });
    });
    app.add_systems(PreUpdate, act.after(InputSystems).run_if(resource_exists::<Script>));
    app.add_systems(Update, give_up);
}

#[derive(Resource, Default)]
struct Script {
    step: usize,
    next: f32,
    /// 拖動中：從哪裡、到哪裡、走了幾幀。
    hand: Option<(Vec2, Vec2, u32)>,
    /// 上一步的鏡頭位置。
    camera: Vec3,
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
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut motion: ResMut<AccumulatedMouseMotion>,
    view: Single<(&Camera, &GlobalTransform, &ModelCamera)>,
    parts: Query<(&Part, &GlobalTransform, &Children)>,
    shapes: Query<(&MeshMaterial3d<StandardMaterial>, &ViewVisibility)>,
    materials: Res<Assets<StandardMaterial>>,
    texts: Query<(&Text, &InheritedVisibility)>,
    mut field: Query<&mut EditableText>,
    mut commands: Commands,
    mut exit: MessageWriter<AppExit>,
) {
    if let Some((from, to, frame)) = script.hand {
        // 一幀按下、慢慢移過去、再放開
        window.set_cursor_position(Some(from.lerp(to, (frame as f32 / 8.0).min(1.0))));
        motion.delta = if (2..=8).contains(&frame) { (to - from) / 8.0 } else { Vec2::ZERO };
        match frame {
            1 => buttons.press(MouseButton::Left),
            10 => buttons.release(MouseButton::Left),
            _ => {}
        }
        script.hand = (frame < 10).then_some((from, to, frame + 1));
        script.next = time.elapsed_secs() + WAIT;
        return;
    }
    if time.elapsed_secs() < script.next {
        return;
    }
    script.next = time.elapsed_secs() + WAIT;
    script.step += 1;
    keys.release_all();
    let (camera, eye, model) = *view;
    let part = |id: &str| parts.iter().find(|p| p.0.id == id).unwrap_or_else(|| panic!("找不到 {id}"));
    let on_screen = |id: &str, up: f32| {
        let at = part(id).1.transform_point(Vec3::new(0.0, up, 0.0));
        camera.world_to_viewport(eye, at).expect("在畫面外")
    };
    let says = |want: &str| texts.iter().any(|(t, shown)| t.0 == want && shown.get());
    let lamp = shapes.get(part(LAMP).2[0]).expect("燈沒有材質");
    let lamp_color = materials.get(lamp.0).map(|m| m.base_color.to_srgba());
    let door = part(DOOR).1.right();
    let drawer = part(DRAWER).1.translation().x;
    let step = script.step;
    let mut want = |ok: bool, what: &str| {
        if !ok {
            error!("第 {} 步：{what}；門 {door:?} 抽屜 {drawer} 燈 {lamp_color:?} 文字 {:?}", step, texts.iter().map(|t| &t.0.0).collect::<Vec<_>>());
            exit.write(AppExit::error());
        }
    };
    match step {
        1 => {
            want(says("準備好了"), "開始時的文字");
            want(door.dot(Vec3::X) > 0.999 && (drawer - 0.05).abs() < 1e-4, "一開始的位置");
            shoot(&mut commands, "start");
            let at = on_screen(DOOR, 0.075);
            script.hand = Some((at, at, 0));
        }
        2 => {
            want(door.dot(Vec3::NEG_Z) > 0.999, "點了門會打開");
            want(says("開了"), "打開後的文字");
            want(lamp_color.is_some_and(|c| c.red > 0.8 && c.green < 0.2), "燈變紅");
            let at = on_screen(DRAWER, 0.03);
            script.camera = eye.translation();
            script.hand = Some((at, at + Vec2::new(60.0, 0.0), 0));
        }
        3 => {
            want(drawer > 0.07 && drawer < 0.151, "抽屜拉得動");
            want(says("拉好了"), "放開後的文字");
            want(eye.translation().distance(script.camera) < 1e-5, "拖物件時鏡頭不動");
            shoot(&mut commands, "moved");
            // 空白處拖動是轉鏡頭
            script.hand = Some((Vec2::new(40.0, 40.0), Vec2::new(90.0, 60.0), 0));
        }
        4 => {
            want(eye.translation().distance(script.camera) > 0.01, "空白處拖動會轉鏡頭");
            want((drawer - part(DRAWER).1.translation().x).abs() < 1e-5, "抽屜留在原地");
            keys.press(KeyCode::KeyK);
        }
        5 => {
            want(says("名字？"), "問題");
            for mut f in &mut field {
                f.queue_edit(TextEdit::Insert("小明".into()));
            }
        }
        6 => {
            shoot(&mut commands, "ask");
            keys.press(KeyCode::Enter);
        }
        7 => {
            want(says("小明") && !says("名字？"), "回答顯示出來");
            script.camera = eye.translation() - model.target;
            keys.press(KeyCode::Space);
            keys.press(KeyCode::KeyH);
        }
        8 => {
            let near = (eye.translation() - model.target).length() / script.camera.length();
            want((near - 0.5).abs() < 0.01, "鏡頭拉近兩倍");
            want(!lamp.1.get(), "燈藏起來");
            shoot(&mut commands, "near");
            keys.press(KeyCode::KeyP);
        }
        9 => {
            let end = Vec3::new(0.3, 0.4, 0.9);
            want(eye.translation().distance(end) < 1e-3 && model.roll == 30.0, "播完錄下的鏡頭");
            let lean = eye.up().dot(eye.forward().cross(Vec3::Y).normalize());
            want((lean - 0.5).abs() < 1e-3, "畫面往右歪");
            want(says("播完"), "播完才做下一塊");
            shoot(&mut commands, "film");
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
