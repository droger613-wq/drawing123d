use bevy::prelude::*;
use drawing123d::Drawing123dPlugin;

mod game;

fn main() -> AppExit {
    let window = Window { title: {{title}}.into(), ..default() };
    App::new()
        .add_plugins(DefaultPlugins.set(WindowPlugin { primary_window: Some(window), ..default() }))
        .add_plugins(Drawing123dPlugin::default())
        .add_plugins(game::plugin)
        .run()
}
