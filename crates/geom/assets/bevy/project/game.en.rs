//! Write your game here. Exporting the model again never touches this file.

use bevy::prelude::*;
use drawing123d::{Clips, ModelReady, Part};

pub fn plugin(app: &mut App) {
    app.add_observer(ready).add_systems(Update, space_to_pause);
}

/// The model is in place: list every object. Find them by id in your code.
fn ready(_: On<ModelReady>, parts: Query<&Part>, clips: Res<Clips>) {
    for part in &parts {
        info!("Object {}: {}", part.id, part.name);
    }
    for clip in clips.list() {
        info!("Animation: {}", clip.name);
    }
}

/// Example: Space pauses or resumes the animation.
fn space_to_pause(keys: Res<ButtonInput<KeyCode>>, mut clips: ResMut<Clips>) {
    if keys.just_pressed(KeyCode::Space) {
        let on = !clips.paused();
        clips.pause(on);
    }
}

// Example: keep one object turning. Replace "s_1" with an object id, then add
// .add_systems(Update, spin) to the plugin above.
//
// fn spin(time: Res<Time>, mut parts: Query<(&Part, &mut Transform)>) {
//     for (part, mut at) in &mut parts {
//         if part.id == "s_1" {
//             at.rotate_y(time.delta_secs());
//         }
//     }
// }
