//! 檢查匯出的物理：假裝用兩根手指走路、轉頭、射擊與複製，結果不對就以失敗結束。
//! 模型與積木由 `fall.py` 產生。

use bevy::input::InputSystems;
use bevy::input::touch::{TouchInput, TouchPhase};
use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};
use bevy::ui::UiGlobalTransform;
use drawing123d::{ModelReady, Part};

const WAIT: f32 = 3.0;

pub fn plugin(app: &mut App) {
    app.add_observer(|_: On<ModelReady>, time: Res<Time>, mut commands: Commands| {
        commands.insert_resource(Script { next: time.elapsed_secs() + 8.0, ..default() });
    });
    app.add_systems(PreUpdate, act.before(InputSystems).run_if(resource_exists::<Script>));
    app.add_systems(Update, give_up);
}

#[derive(Resource, Default)]
struct Script {
    step: usize,
    next: f32,
    /// 之後幾幀手指要做的事。
    fingers: Vec<(u64, TouchPhase, Vec2)>,
    me: Vec3,
    look: Vec3,
    meshes: usize,
}

impl Script {
    fn tap(&mut self, id: u64, at: Vec2) {
        // 倒著放，從最後拿
        self.fingers.extend([(id, TouchPhase::Ended, at), (id, TouchPhase::Moved, at), (id, TouchPhase::Started, at)]);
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
    window: Single<(Entity, &Window)>,
    mut touch: MessageWriter<TouchInput>,
    view: Single<&GlobalTransform, With<Camera3d>>,
    parts: Query<(&Part, &GlobalTransform, &Children)>,
    shapes: Query<&ViewVisibility, With<Mesh3d>>,
    texts: Query<(&Text, &InheritedVisibility, &UiGlobalTransform)>,
    mut commands: Commands,
    mut exit: MessageWriter<AppExit>,
) {
    let (window, size) = *window;
    if let Some((id, phase, position)) = script.fingers.pop() {
        touch.write(TouchInput { phase, position, window, force: None, id });
        script.next = time.elapsed_secs() + WAIT;
        return;
    }
    if time.elapsed_secs() < script.next {
        return;
    }
    script.next = time.elapsed_secs() + WAIT;
    script.step += 1;
    let step = script.step;
    let part = |id: &str| parts.iter().find(|p| p.0.id == id).unwrap_or_else(|| panic!("找不到 {id}"));
    let button = |name: &str| {
        let at = texts.iter().find(|t| t.0.0 == name).unwrap_or_else(|| panic!("沒有按鈕 {name}")).2.translation;
        at / size.scale_factor()
    };
    let says = |want: &str| texts.iter().any(|t| t.0.0 == want && t.1.get());
    let stick = Vec2::new(62.0, size.height() - 62.0);
    let me = part(ME).1.translation();
    let crate_height = part(CRATE).1.translation().y;
    let look = *view.forward();
    let target = shapes.get(part(TARGET).2[0]).expect("靶子沒有形狀").get();
    let meshes = shapes.iter().count();
    let mut want = |ok: bool, what: &str| {
        if !ok {
            error!("第 {step} 步：{what}；我 {me} 方塊 {crate_height} 看 {look} 靶子 {target} 形狀 {meshes}");
            exit.write(AppExit::error());
        }
    };
    match step {
        1 => {
            want(crate_height.abs() < 0.002, "方塊掉到地上");
            want(look.dot(Vec3::NEG_Z) > 0.999, "第一人稱往前看");
            want(target, "靶子在前面");
            shoot(&mut commands, "first");
            let at = button("射");
            script.tap(1, at);
        }
        2 => {
            want(says("打中了") && !target, "打中靶子");
            want(meshes == 4, "打中的子彈也消失");
            let at = button("再放一個");
            script.tap(1, at);
        }
        3 => {
            want(meshes == 5, "多一個方塊");
            (script.me, script.look) = (me, look);
            // 一根手指把搖桿推到右邊不放，另一根在空白處轉頭
            let (from, to) = (Vec2::new(500.0, 300.0), Vec2::new(560.0, 300.0));
            script.fingers = vec![
                (3, TouchPhase::Ended, to),
                (3, TouchPhase::Moved, to),
                (3, TouchPhase::Moved, from + Vec2::X * 30.0),
                (3, TouchPhase::Started, from),
                (2, TouchPhase::Moved, stick + Vec2::X * 60.0),
                (2, TouchPhase::Started, stick),
            ];
        }
        4 => {
            want(me.distance(script.me) > 0.05 && (me.y - script.me.y).abs() < 0.005, "推搖桿會走路");
            want(look.dot(script.look) < 0.99 && look.y.abs() < 0.01, "同時能轉頭");
            shoot(&mut commands, "walk");
            script.fingers = vec![(2, TouchPhase::Ended, stick)];
        }
        5 => script.me = me,
        6 => want(me.distance(script.me) < 0.001, "放開就停下來"),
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
