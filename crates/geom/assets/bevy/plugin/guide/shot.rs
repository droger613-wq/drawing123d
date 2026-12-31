//! 解說的鏡頭：移到這一步的視角，再播放錄下的移動。以物件為主錄的跟著物件走，推著走的把物件一起帶走。

use super::boxes::Boxes;
use super::script::View;
use super::{Begin, Guide};
use crate::camera::{self, ModelCamera, looking};
use crate::parts::{Model, Part};
use crate::scenes::Enter;
use crate::space::{from_mm, to_mm};
use bevy::app::AnimationSystems;
use bevy::camera::CameraUpdateSystems;
use bevy::prelude::*;
use geom::interact::{CameraMove, CameraPose};

/// 眼睛在物件中心往上，占高度的比例。
const EYE: f32 = 0.4;

#[derive(Resource, Default)]
pub(super) struct Film {
    /// 用第幾步的鏡頭。
    step: usize,
    glide: Option<CameraMove>,
    /// 錄下的移動播到第幾秒。
    play: Option<f64>,
    /// 錄的時候為主的物件。
    main: Option<Entity>,
    /// 推著走的物件離開原位多遠（模型座標）；播完留在最後的位置。
    push: Option<Vec3>,
    /// 從它的眼睛看出去，先不畫它。
    inside: bool,
    /// 這一幀要放的鏡頭（模型座標，mm、Z 朝上）與物件的移動。
    pose: Option<CameraPose>,
    slide: Option<Vec3>,
    /// 物件被推之前的位置，下一幀先放回去，動畫才能照常設定它。
    before: Option<(Entity, Vec3)>,
    hidden: Option<Entity>,
}

impl Film {
    /// 看的人自己轉畫面：鏡頭不再自己動。
    pub(super) fn let_go(&mut self) {
        (self.glide, self.play, self.inside) = (None, None, false);
    }
}

pub(super) fn add(app: &mut App) {
    app.init_resource::<Film>()
        .add_observer(begin)
        .add_systems(PreUpdate, release)
        .add_systems(Update, (|mut film: ResMut<Film>| *film = Film::default()).run_if(resource_exists_and_changed::<Enter>))
        .add_systems(
            PostUpdate,
            (plan, place, camera::project)
                .chain()
                .after(AnimationSystems)
                .before(TransformSystems::Propagate)
                .before(CameraUpdateSystems)
                .run_if(|guide: Res<Guide>| guide.on),
        );
}

/// 檔案裡的視角是公尺、Y 朝上。
fn pose_of(view: &View) -> CameraPose {
    let shot = &view.shot;
    CameraPose {
        pos: to_mm(shot.pos.into()),
        target: to_mm(shot.target.into()),
        fov: f64::from(shot.fov),
        flat: shot.flat,
        roll: f64::from(shot.roll),
    }
}

fn begin(
    begin: On<Begin>,
    guide: Res<Guide>,
    mut film: ResMut<Film>,
    parts: Query<(Entity, &Part)>,
    model: Single<&GlobalTransform, With<Model>>,
    cameras: Query<(&Transform, &ModelCamera)>,
) {
    let Some(view) = &guide.now().view else { return };
    let to = pose_of(view);
    let into = model.affine().inverse();
    let from = cameras.iter().next().map_or(to, |(at, c)| CameraPose {
        pos: to_mm(into.transform_point3(at.translation)),
        target: to_mm(into.transform_point3(c.target)),
        fov: f64::from(c.fov),
        flat: c.flat,
        roll: f64::from(c.roll),
    });
    let about = view.path.as_ref().and_then(|p| p.about.as_ref());
    film.let_go();
    film.step = guide.run.at;
    film.glide = Some(CameraMove { from, to, orbit: true, secs: f64::from(begin.lead), elapsed: 0.0 });
    film.main = about.and_then(|a| parts.iter().find(|(_, p)| p.id == a.object)).map(|(e, _)| e);
    film.push = None;
}

/// 物件先放回被推之前的位置。
fn release(mut film: ResMut<Film>, mut moved: Query<&mut Transform>) {
    if let Some((entity, at)) = film.before.take()
        && let Ok(mut now) = moved.get_mut(entity)
    {
        now.translation = at;
    }
}

/// 這一幀鏡頭在哪裡；動畫已經擺好物件了。
fn plan(time: Res<Time>, guide: Res<Guide>, mut film: ResMut<Film>, boxes: Boxes) {
    let dt = time.delta_secs_f64().min(f64::from(super::MAX_DT));
    let film = &mut *film;
    film.pose = None;
    let Some(view) = &guide.script.steps[film.step].view else { return };
    if let Some(glide) = &mut film.glide {
        film.pose = Some(glide.now());
        glide.elapsed += dt;
        if glide.elapsed > glide.secs + dt {
            film.glide = None;
            film.play = view.path.as_ref().map(|_| 0.0);
        }
    }
    if let (Some(secs), Some(path)) = (film.play, &view.path) {
        let first = path.about.as_ref().is_some_and(|a| a.first);
        let around = film.main.and_then(|e| boxes.of(e));
        let center = around.map(|(low, high)| (low + high) / 2.0 + if first { Vec3::Y * (high.y - low.y) * EYE } else { Vec3::ZERO });
        let wide = |p: Vec3| p.to_array().map(f64::from);
        let narrow = |p: [f64; 3]| Vec3::from(p.map(|v| v as f32));
        if let Some(at) = path.at(secs, center.map(wide)) {
            let (pos, target) = (to_mm(narrow(at.pos)), to_mm(narrow(at.target)));
            film.pose = Some(CameraPose { pos, target, roll: at.roll, ..pose_of(view) });
        }
        film.push = path.moved(secs).map(narrow).or(film.push);
        film.inside |= first && around.is_some();
        film.play = (secs < path.secs()).then_some(secs + dt);
    }
    film.slide = film.main.zip(film.push).and_then(|(e, by)| boxes.slide(e, by));
}

fn place(
    mut film: ResMut<Film>,
    model: Single<&GlobalTransform, With<Model>>,
    mut cameras: Query<(Entity, &mut ModelCamera)>,
    mut places: Query<&mut Transform>,
    mut shown: Query<&mut Visibility>,
) {
    if let Some(pose) = film.pose {
        let point = |p| model.affine().transform_point3(from_mm(p));
        for (entity, mut camera) in &mut cameras {
            (camera.target, camera.fov, camera.flat, camera.roll) = (point(pose.target), pose.fov as f32, pose.flat, pose.roll as f32);
            if let Ok(mut at) = places.get_mut(entity) {
                *at = looking(point(pose.pos), camera.target, camera.roll);
            }
        }
    }
    if let (Some(main), Some(by)) = (film.main, film.slide.take())
        && let Ok(mut at) = places.get_mut(main)
    {
        film.before = Some((main, at.translation));
        at.translation += by;
    }
    let hide = film.main.filter(|_| film.inside);
    if film.hidden != hide {
        for (entity, now) in [(film.hidden, Visibility::Inherited), (hide, Visibility::Hidden)] {
            if let Some(mut visible) = entity.and_then(|e| shown.get_mut(e).ok()) {
                *visible = now;
            }
        }
        film.hidden = hide;
    }
}
