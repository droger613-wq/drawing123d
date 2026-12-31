//! 檢查匯出的 Bevy 專案：放進 `src/game.rs` 執行，姿態不對就以失敗結束，順便截圖。
//! 模型是 `skills/drawing123d/examples/cabinet-animation.json`。

use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};
use drawing123d::{Clips, ModelCamera, ModelReady, Part};

/// 開場鏡頭還在等模型量大小，多給一點時間。
const REST_SHOT: f32 = 4.0;
const PLAY: f32 = 6.0;
/// 段落長 2.5 秒，軟體算圖比較慢。
const OPENED: f32 = 14.0;
const CLOSED: f32 = 16.0;
const DONE: f32 = 18.0;

pub fn plugin(app: &mut App) {
    app.add_observer(ready).add_systems(Update, steps.run_if(resource_exists::<Since>));
    app.add_systems(Update, give_up);
}

#[derive(Resource)]
struct Since(f32);

fn ready(_: On<ModelReady>, time: Res<Time>, mut clips: ResMut<Clips>, mut commands: Commands) {
    clips.stop();
    commands.insert_resource(Since(time.elapsed_secs()));
}

fn give_up(time: Res<Time>, mut exit: MessageWriter<AppExit>) {
    if time.elapsed_secs() > 120.0 {
        error!("等了 120 秒還沒完成");
        exit.write(AppExit::error());
    }
}

fn steps(
    time: Res<Time>,
    since: Res<Since>,
    mut step: Local<usize>,
    mut clips: ResMut<Clips>,
    mut parts: Query<(&Part, &mut Transform, &GlobalTransform), Without<ModelCamera>>,
    cameras: Query<(&Transform, &ModelCamera, &Projection)>,
    mut commands: Commands,
    mut exit: MessageWriter<AppExit>,
) {
    let now = time.elapsed_secs() - since.0;
    let due = [REST_SHOT, PLAY, OPENED, CLOSED, DONE];
    if due.get(*step).is_none_or(|at| now < *at) {
        return;
    }
    *step += 1;
    let mut bad = Vec::new();
    // 第 7 個方塊是門、第 6 個是上層抽屜、第 4 個沒有動畫
    let mut at = |id: &str, want: Vec3| match parts.iter().find(|p| p.0.id == id) {
        Some((_, _, now)) if now.translation().distance(want) < 1e-3 => {}
        Some((_, _, now)) => bad.push(format!("{id} 在 {}，應該在 {want}", now.translation())),
        None => bad.push(format!("找不到 {id}")),
    };
    let (door, drawer, free) = (DOOR, DRAWER, FREE);
    match *step {
        1 => {
            at(door, Vec3::new(0.0, 0.3, 0.191));
            at(drawer, Vec3::new(0.0, 0.2, 0.01));
            shoot(&mut commands, "rest");
            let saved = Vec3::new(0.9, 1.1, 1.5);
            for (transform, camera, projection) in &cameras {
                info!("鏡頭 {:?} 看 {:?} {projection:?}", transform.translation, camera.target);
                let got = (transform.translation.distance(saved) < 1e-3, camera.flat, camera.turn);
                // CAMERA 由 run.sh 給：存下來的鏡頭、2D、能不能轉
                let want = match std::env::var("CAMERA").as_deref() {
                    Ok("view") => (true, false, false),
                    Ok("flat") => (true, true, true),
                    // 開場播完錄下的移動，停在同一個位置
                    Ok("film") => (true, false, true),
                    _ => (false, false, true),
                };
                if (camera.roll == 10.0) != (std::env::var("CAMERA").as_deref() == Ok("film")) {
                    bad.push(format!("傾斜是 {}", camera.roll));
                }
                if got != want || camera.flat != matches!(projection, Projection::Orthographic(_)) {
                    bad.push(format!("鏡頭是 {got:?}，應該是 {want:?}"));
                }
            }
        }
        2 => {
            // 沒有動畫的物件由遊戲移動，播放不能把它放回去
            for (part, mut transform, _) in &mut parts {
                if part.id == free {
                    let read = (part.number("重量"), part.get("說明"), part.number("說明"), part.get("沒有"));
                    if read != (Some(12.5), Some("木頭"), None, None) {
                        bad.push(format!("自訂屬性是 {:?}", part.props));
                    }
                    transform.translation.x += 0.7;
                }
            }
            let name = clips.list()[0].name.clone();
            if !clips.play(&name) || clips.play("沒有這一段") {
                bad.push("play 的結果不對".into());
            }
        }
        3 => {
            at(door, Vec3::new(-0.273, 0.3, 0.482));
            at(drawer, Vec3::new(0.0, 0.2, 0.31));
            at(free, Vec3::new(0.7, 0.01, 0.01));
            shoot(&mut commands, "open");
        }
        4 => clips.stop(),
        _ => {
            at(door, Vec3::new(0.0, 0.3, 0.191));
            at(free, Vec3::new(0.7, 0.01, 0.01));
            if bad.is_empty() {
                info!("檢查通過");
                exit.write(AppExit::Success);
            }
        }
    }
    if !bad.is_empty() {
        error!("第 {} 步：{}", *step, bad.join("；"));
        exit.write(AppExit::error());
    }
}

fn shoot(commands: &mut Commands, name: &str) {
    let folder = std::env::var("SHOTS").unwrap_or_else(|_| ".".into());
    commands.spawn(Screenshot::primary_window()).observe(save_to_disk(format!("{folder}-{name}.png")));
}
