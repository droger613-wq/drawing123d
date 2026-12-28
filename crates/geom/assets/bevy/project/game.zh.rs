//! 自己的遊戲程式寫在這裡；重新匯出模型不會動到這個檔案。

use bevy::prelude::*;
use drawing123d::{Clips, ModelReady, Part};

pub fn plugin(app: &mut App) {
    app.add_observer(ready).add_systems(Update, space_to_pause);
}

/// 模型放好了：列出每個物件，程式裡用 id 找它。
fn ready(_: On<ModelReady>, parts: Query<&Part>, clips: Res<Clips>) {
    for part in &parts {
        info!("物件 {}：{}", part.id, part.name);
    }
    for clip in clips.list() {
        info!("動畫：{}", clip.name);
    }
}

/// 範例：空白鍵暫停或繼續動畫。
fn space_to_pause(keys: Res<ButtonInput<KeyCode>>, mut clips: ResMut<Clips>) {
    if keys.just_pressed(KeyCode::Space) {
        let on = !clips.paused();
        clips.pause(on);
    }
}

// 範例：讓一個物件一直轉。把 "s_1" 換成物件的 id，再到上面的 plugin 加上
// .add_systems(Update, spin)
//
// fn spin(time: Res<Time>, mut parts: Query<(&Part, &mut Transform)>) {
//     for (part, mut at) in &mut parts {
//         if part.id == "s_1" {
//             at.rotate_y(time.delta_secs());
//         }
//     }
// }
