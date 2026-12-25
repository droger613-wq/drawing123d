//! `physics`：P2 剛體物理模擬與烘焙（0.35.0）。
//!
//! 設定來自文件內的 `physics`（GUI 面板寫入）或呼叫端給的 setup JSON。
//! 未列入設定的實體視為固定物件。模擬在 `sim` crate（Rapier，固定步長、
//! SI 換算在邊界）；結果烘焙成一段取樣姿態動畫（`ActionKind::Sampled`），
//! 重播與 HTML／PNG／GLB 匯出不需要物理引擎。預設只報告不寫檔；
//! `bake` 才把設定與烘焙段落一起寫回（out 或 in_place）。
//! 建議關節由已錄製的旋轉／平移動作推測，只是候選：必須由使用者確認
//! （把建議寫進 setup）才會建立，模擬不會自動採用。0.38.0 起 GUI 面板
//! 只提供重力掉落＋碰撞反彈（含每物件的自訂反彈方向 `bounce_dir`，
//! 經 setup 傳給 sim）；運動學／關節保留給舊檔與 CLI／MCP。
//! 物件角色含「碰撞後動態」（`wake_on_hit`）：先停在原地，被碰到才
//! 轉動態。地面預設開啟（`ground_enabled`，高度 `ground_height`
//! 預設 0＝底板格線面），物件不會掉到地面以下；反彈方向在被喚醒／
//! 撞地時以 `bounce_speed`（預設 600 mm/s，0＝保留撞擊速度大小）
//! 生效。給 `handoff_clip` 時模擬接該段落的末姿態起跑，前段正在
//! 移動的固定物件延續其接近速度作運動學推擠（衰減跟隨，見
//! `apply_handoff`），這樣「前段撞到、後段物理反應」接得起來。

use crate::args::PhysicsArgs;
use crate::project::{self, PROJECT_EXTS};
use crate::{Api, ApiError, ApiResult, Code};
use doc::Doc;
use geom::anim::eval::Evaluator;
use geom::anim::{
    ActionKind, AnimAction, AnimClip, AnimScene, AnimTarget, PlaySettings, RefFrame, SampledKey,
    SampledTrack, StartPose,
};
use geom::physics::{BodyKind, JointKind, JointSetup, PhysicsSetup};
use glam::{DMat4, DVec3};
use kernel_api::GeometryKernel;
use serde_json::{Value, json};
use session::Command;
use sim::MeshShape;
use sim::physics::{
    ENGINE_VERSION, PhysBody, PhysBodyKind, PhysJoint, PhysJointKind, PhysMotor, PhysSettings,
    simulate,
};
use std::collections::HashMap;
use std::sync::Arc;

mod handoff;
mod live;
mod takeover;
use handoff::{HandoffInfo, apply_handoff, posed_map};
pub use live::{LiveDoc, live_doc};
pub use takeover::Takeover;

#[derive(Clone, Default)]
pub struct PhysicsOptions {
    /// 覆寫文件內設定；`None` 用文件存的設定。
    pub setup: Option<PhysicsSetup>,
    pub duration: Option<f64>,
    /// 動態／碰撞後動態物件缺密度時的預設密度 kg/m³（GUI 預設 1000）。
    pub density: Option<f64>,
    pub clip_name: Option<String>,
    /// 段落銜接：模擬接此段落（id 或名稱）的末姿態起跑，前段移動中
    /// 的固定物件延續推擠。GUI「加入段落／預覽」傳目前段落；
    /// `None` 從模型靜止姿態起跑（舊行為）。
    pub handoff_clip: Option<String>,
    /// 關閉地面（覆寫文件設定；CLI `--no-ground`／MCP `no_ground`）。
    pub no_ground: bool,
    /// 覆寫地面高度 mm（同時開啟地面，除非 `no_ground`）。
    pub ground_height: Option<f64>,
    pub control: Option<Arc<sim::Control>>,
}

pub struct PhysicsOutcome {
    pub report: Value,
    /// 烘焙好的取樣段落（預覽用 in-memory；bake 才寫入文件）。
    pub clip: AnimClip,
    /// 實際使用的設定（engine 已填引擎版本）。
    pub setup: PhysicsSetup,
    /// 有值＝模擬從接觸時刻接手；加入段落時要接在那一刻。
    pub takeover: Option<Takeover>,
}

impl Api {
    pub fn physics(&mut self, a: &PhysicsArgs) -> ApiResult {
        if a.bake && a.out.is_some() == a.in_place {
            return Err(ApiError::new(
                Code::Usage,
                "bake 需要 out 或 in_place 其中一個",
            ));
        }
        if !a.bake && (a.out.is_some() || a.in_place) {
            return Err(ApiError::new(
                Code::Usage,
                "out／in_place 只在 bake 時使用；不 bake 只回報告",
            ));
        }
        let setup = match &a.setup {
            Some(v) => Some(
                serde_json::from_value::<PhysicsSetup>(v.clone()).map_err(|e| {
                    ApiError::new(Code::Schema, format!("setup 格式不正確：{e}"))
                        .with_field("setup")
                })?,
            ),
            None => None,
        };
        let loaded = project::load(&self.paths, &a.file)?;
        let out_path = match &a.out {
            Some(out) => Some(self.paths.output(out, &PROJECT_EXTS, a.force)?),
            None => None,
        };
        let opts = PhysicsOptions {
            setup,
            duration: a.duration,
            density: a.density,
            clip_name: a.clip_name.clone(),
            handoff_clip: a.handoff_clip.clone(),
            no_ground: a.no_ground,
            ground_height: a.ground_height,
            control: None,
        };
        let outcome = simulate_doc(&loaded.session.doc, &mut self.kernel, &opts)?;
        let mut session = loaded.session;
        let mut report = outcome.report;
        report["file"] = json!(loaded.path.display().to_string());
        report["baked"] = json!(a.bake);
        if a.bake {
            session
                .execute(Command::SetPhysics {
                    setup: outcome.setup.clone(),
                })
                .map_err(|e| ApiError::new(Code::Usage, e))?;
            session
                .execute(Command::UpsertAnimClip {
                    clip: outcome.clip.clone(),
                })
                .map_err(|e| ApiError::new(Code::Usage, e))?;
            if let Some(out) = &out_path {
                project::save(&session, out)?;
                report["out"] = json!(out.display().to_string());
            } else {
                let current = std::fs::read(&loaded.path).map_err(|e| {
                    ApiError::new(
                        Code::Io,
                        format!("讀取 {} 失敗：{e}", loaded.path.display()),
                    )
                })?;
                if geom::hash_bytes(&current) != loaded.hash {
                    return Err(
                        ApiError::new(Code::Conflict, "原檔在讀入後已被改動，未寫入")
                            .with_hint("請用 out 另存新檔，或重新執行"),
                    );
                }
                let mut bak = loaded.path.as_os_str().to_owned();
                bak.push(".bak");
                std::fs::copy(&loaded.path, &bak)
                    .map_err(|e| ApiError::new(Code::Io, format!("建立備份失敗：{e}")))?;
                project::save(&session, &loaded.path)?;
                report["out"] = json!(loaded.path.display().to_string());
            }
        }
        Ok(report)
    }
}

struct BodyMeta {
    key: String,
    id: String,
    name: String,
    target: AnimTarget,
    occurrence: usize,
    kind: BodyKind,
    volume_mm3: f64,
    density: Option<f64>,
    mass: Option<f64>,
    bounce_dir: Option<[f64; 3]>,
    bounce_speed: f64,
    /// 段落銜接的推擠者（前段移動中的固定物件）：模擬時是運動學，
    /// 烘焙時也要寫入取樣軌，播放才看得到它延續推擠。
    pusher: bool,
}

pub(crate) fn flat_target(scene: &AnimScene, flat: &doc::FlatSolid<'_>) -> AnimTarget {
    match flat.instance_id {
        Some(inst) => scene
            .nodes
            .keys()
            .find(|t| matches!(t, AnimTarget::Instance { .. }) && t.leaf_id() == inst)
            .cloned()
            .unwrap_or_else(|| AnimTarget::node(flat.id)),
        None => AnimTarget::node(flat.id),
    }
}

fn mesh_volume_mm3(shape: &MeshShape) -> f64 {
    let mut v = 0.0;
    for t in &shape.indices {
        let a = DVec3::from_array(shape.positions[t[0] as usize]);
        let b = DVec3::from_array(shape.positions[t[1] as usize]);
        let c = DVec3::from_array(shape.positions[t[2] as usize]);
        v += a.dot(b.cross(c)) / 6.0;
    }
    v.abs()
}

fn scene_world(scene: &AnimScene, target: &AnimTarget) -> DMat4 {
    let mut m = DMat4::IDENTITY;
    for t in scene
        .ancestors(target)
        .iter()
        .chain(std::iter::once(target))
    {
        if let Some(info) = scene.nodes.get(t) {
            m *= DMat4::from_cols_array(&info.rest_local);
        }
    }
    m
}

/// 由已錄製動作推測的建議關節（候選，未確認不建立）。
pub fn suggest_joints(doc: &Doc, scene: &AnimScene, setup: &PhysicsSetup) -> Vec<JointSetup> {
    fn collect<'a>(actions: &'a [AnimAction], out: &mut Vec<&'a AnimAction>) {
        for a in actions {
            if a.disabled {
                continue;
            }
            if let ActionKind::Group { children } = &a.kind {
                collect(children, out);
            } else {
                out.push(a);
            }
        }
    }
    let mut out: Vec<JointSetup> = Vec::new();
    for clip in &doc.anim_clips {
        let mut actions = Vec::new();
        collect(&clip.actions, &mut actions);
        for action in actions {
            for target in &action.targets {
                if !scene.nodes.contains_key(target) {
                    continue;
                }
                let basis = match action.frame {
                    RefFrame::World => DMat4::IDENTITY,
                    RefFrame::Local => scene_world(scene, target),
                    RefFrame::Parent => scene
                        .ancestors(target)
                        .last()
                        .map(|p| scene_world(scene, p))
                        .unwrap_or(DMat4::IDENTITY),
                };
                let (kind, anchor, axis, limits) = match &action.kind {
                    ActionKind::Rotate {
                        axis,
                        angle_deg,
                        pivot,
                    } => {
                        let ax = basis.transform_vector3(DVec3::from_array(*axis));
                        if ax.length() < 1e-12 || angle_deg.abs() < 1e-9 {
                            continue;
                        }
                        (
                            JointKind::Hinge,
                            basis.transform_point3(DVec3::from_array(*pivot)),
                            ax.normalize(),
                            [0.0f64.min(*angle_deg), 0.0f64.max(*angle_deg)],
                        )
                    }
                    ActionKind::Move { delta } => {
                        let d = basis.transform_vector3(DVec3::from_array(*delta));
                        if d.length() < 1e-9 {
                            continue;
                        }
                        (
                            JointKind::Slide,
                            scene_world(scene, target).transform_point3(DVec3::ZERO),
                            d.normalize(),
                            [0.0, d.length()],
                        )
                    }
                    _ => continue,
                };
                let dup = setup
                    .joints
                    .iter()
                    .chain(out.iter())
                    .any(|j| j.kind == kind && &j.a == target);
                if dup {
                    continue;
                }
                let n = out.len() + 1;
                out.push(JointSetup {
                    id: format!("suggestion-{n}"),
                    name: format!(
                        "{}：{}",
                        clip.name,
                        if action.name.is_empty() {
                            kind.name()
                        } else {
                            action.name.as_str()
                        }
                    ),
                    kind,
                    a: target.clone(),
                    b: None,
                    anchor: anchor.to_array(),
                    axis: axis.to_array(),
                    limits: Some(limits),
                    motor: None,
                    contacts_enabled: false,
                });
            }
        }
    }
    out
}

/// 核心模擬（只讀 doc、借 kernel 量測）。面板與 CLI／MCP 共用。
pub fn simulate_doc<K: GeometryKernel>(
    doc: &Doc,
    kernel: &mut K,
    opts: &PhysicsOptions,
) -> Result<PhysicsOutcome, ApiError> {
    let mut setup = validate_setup(doc, opts)?;

    let scene = doc.anim_scene();
    let flats = doc.flatten(false);
    if flats.is_empty() {
        return Err(ApiError::new(Code::Usage, "文件裡沒有可見實體可模擬"));
    }
    let (mut metas, mut bodies, mut warnings) =
        build_bodies(kernel, &scene, &flats, &setup, opts)?;

    // 段落末尾有「碰到就停」的接觸時，從碰到那一刻接手，否則接段落末姿態。
    let takeover = takeover::plan(doc, kernel, opts)?;
    let handoff = match &takeover {
        Some(t) => Some(takeover::apply(doc, &scene, t, &mut metas, &mut bodies)),
        None => apply_handoff(doc, &scene, &setup, &mut metas, &mut bodies, opts)?,
    };

    kinematic_tracks(doc, &scene, &setup, &metas, &mut bodies)?;

    let joints = build_joints(&setup, &metas)?;

    let result = simulate(&bodies, &joints, &sim_settings(&setup), opts.control.as_deref())
        .map_err(|e| ApiError::new(Code::Usage, e).with_field("setup"))?;

    // 碰撞後動態沒被碰到時明確提醒，免得使用者以為功能壞了。
    for (i, meta) in metas.iter().enumerate() {
        if meta.kind == BodyKind::WakeOnHit && !result.woke.get(i).copied().unwrap_or(false) {
            warnings.push(format!(
                "物件「{}」未被碰撞喚醒（被撞才動）：檢查前段是否真的碰到它，或改設會掉落",
                meta.name
            ));
        }
    }

    let (clip, bake_duration) = bake_clip(doc, &scene, &metas, &result, &setup, opts)?;

    let report = physics_report(
        doc,
        &scene,
        &mut setup,
        &metas,
        &bodies,
        &result,
        &clip,
        bake_duration,
        warnings,
        handoff.as_ref(),
    );
    Ok(PhysicsOutcome {
        report,
        clip,
        setup,
        takeover,
    })
}

fn sim_settings(setup: &PhysicsSetup) -> PhysSettings {
    PhysSettings {
        gravity_mm_s2: setup.gravity,
        duration: setup.duration,
        dt: setup.dt,
        sample_dt: 1.0 / setup.sample_fps,
        ground_height_mm: setup.ground_enabled.then_some(setup.ground_height),
    }
}

fn validate_setup(
    doc: &Doc,
    opts: &PhysicsOptions,
) -> Result<PhysicsSetup, ApiError> {
    let mut setup = opts.setup.clone().unwrap_or_else(|| doc.physics.clone());
    if let Some(d) = opts.duration {
        setup.duration = d;
    }
    if let Some(h) = opts.ground_height {
        setup.ground_height = h;
        setup.ground_enabled = true;
    }
    if opts.no_ground {
        setup.ground_enabled = false;
    }
    setup
        .validate()
        .map_err(|e| ApiError::new(Code::Usage, e).with_field("setup"))?;
    if setup.is_empty() {
        return Err(ApiError::new(
            Code::Usage,
            "物理設定是空的：還沒有指定固定／運動學／動態／碰撞後動態物件",
        )
        .with_hint("在動畫分頁「物理模擬」設定固定／動態／碰撞後動態，或以 setup JSON 給設定")
        .with_field("setup"));
    }
    if let Some(d) = opts.density
        && !(d.is_finite() && d > 0.0)
    {
        return Err(ApiError::new(Code::Usage, "density 必須大於 0").with_field("density"));
    }
    Ok(setup)
}

fn cached_shape<K: GeometryKernel>(
    kernel: &mut K,
    mesh_cache: &mut HashMap<String, Result<(MeshShape, Option<String>), String>>,
    flat: &doc::FlatSolid<'_>,
) -> Result<(MeshShape, Option<String>), ApiError> {
    let geom_owned = flat.geom.clone().into_owned();
    let cache_key = geom::geom_key(&geom_owned);
    let entry = mesh_cache.entry(cache_key).or_insert_with(|| {
        kernel.mesh(&geom_owned).map(|out| {
            let problem = if out.solids != 1 {
                Some(format!(
                    "meshes as {} solids (open or disjoint)",
                    out.solids
                ))
            } else if out.bad_faces > 0 {
                Some(format!("{} bad faces", out.bad_faces))
            } else {
                None
            };
            (
                MeshShape::from_flat(&out.mesh.positions, &out.mesh.indices),
                problem,
            )
        })
    });
    let (shape, problem) = match entry {
        Ok((shape, problem)) => (shape.clone(), problem.clone()),
        Err(e) => {
            return Err(ApiError::new(
                Code::Internal,
                format!("物件「{}」網格建立失敗：{e}", flat.name),
            ));
        }
    };
    if shape.is_empty() {
        return Err(ApiError::new(
            Code::Usage,
            format!("物件「{}」沒有可用碰撞形狀（網格為空）", flat.name),
        ));
    }
    Ok((shape, problem))
}

/// bodies 與 metas 以同索引對齊：後續運動學軌跡、關節、烘焙與報告
/// 都靠索引對應兩邊，勿單獨排序或過濾其中一邊。
fn build_bodies<K: GeometryKernel>(
    kernel: &mut K,
    scene: &AnimScene,
    flats: &[doc::FlatSolid<'_>],
    setup: &PhysicsSetup,
    opts: &PhysicsOptions,
) -> Result<(Vec<BodyMeta>, Vec<PhysBody>, Vec<String>), ApiError> {
    let mut mesh_cache: HashMap<String, Result<(MeshShape, Option<String>), String>> =
        HashMap::new();
    let mut occurrence: HashMap<AnimTarget, usize> = HashMap::new();
    let mut metas: Vec<BodyMeta> = Vec::new();
    let mut bodies: Vec<PhysBody> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    for flat in flats {
        let target = flat_target(&scene, flat);
        let occ = {
            let e = occurrence.entry(target.clone()).or_insert(0);
            let v = *e;
            *e += 1;
            v
        };
        let (shape, problem) = cached_shape(kernel, &mut mesh_cache, flat)?;
        let bs = setup.body(&target);
        let kind = bs.map(|b| b.kind).unwrap_or_default();
        if let Some(p) = &problem
            && kind != BodyKind::Fixed
        {
            warnings.push(format!(
                "物件「{}」網格不完整（{p}），動態形狀以凸形分解近似",
                flat.name
            ));
        }
        let volume = mesh_volume_mm3(&shape) * flat.world.determinant().abs();
        let density = bs.and_then(|b| b.density).or(
            if matches!(kind, BodyKind::Dynamic | BodyKind::WakeOnHit) {
                opts.density
            } else {
                None
            },
        );
        let mass = bs.and_then(|b| b.mass);
        let mut body = PhysBody::new(
            shape,
            flat.world.to_cols_array(),
            match kind {
                BodyKind::Fixed => PhysBodyKind::Fixed,
                BodyKind::Kinematic => PhysBodyKind::Kinematic,
                BodyKind::Dynamic => PhysBodyKind::Dynamic,
                BodyKind::WakeOnHit => PhysBodyKind::WakeOnHit,
            },
        );
        body.density = density;
        body.mass = mass;
        body.volume_mm3 = Some(volume);
        if let Some(bs) = bs {
            body.friction = bs.friction;
            body.restitution = bs.restitution;
            body.bounce_dir = bs.bounce_dir;
            body.bounce_speed = bs.bounce_speed;
            body.linvel = bs.linvel;
            body.angvel = bs.angvel;
        }
        bodies.push(body);
        metas.push(BodyMeta {
            key: format!("{}#{}", target.leaf_id(), occ),
            id: flat.id.to_owned(),
            name: flat.name.clone().into_owned(),
            target,
            occurrence: occ,
            kind,
            volume_mm3: volume,
            density,
            mass,
            bounce_dir: bs.and_then(|b| b.bounce_dir),
            bounce_speed: bs
                .map(|b| b.bounce_speed)
                .unwrap_or(geom::physics::DEFAULT_BOUNCE_SPEED),
            pusher: false,
        });
    }
    Ok((metas, bodies, warnings))
}

fn kinematic_tracks(
    doc: &Doc,
    scene: &AnimScene,
    setup: &PhysicsSetup,
    metas: &[BodyMeta],
    bodies: &mut [PhysBody],
) -> Result<(), ApiError> {
    // 運動學軌跡：由指定段落（省略用第一段）取樣世界姿態。
    let mut tracks_by_clip: HashMap<String, Vec<(f64, HashMap<(AnimTarget, usize), [f64; 16]>)>> =
        HashMap::new();
    for (i, meta) in metas.iter().enumerate() {
        if meta.kind != BodyKind::Kinematic {
            continue;
        }
        let clip_ref = setup
            .body(&meta.target)
            .and_then(|b| b.clip.clone())
            .or_else(|| doc.anim_clips.first().map(|c| c.id.clone()))
            .ok_or_else(|| {
                ApiError::new(
                    Code::Usage,
                    format!("運動學物件「{}」沒有可跟隨的動畫段落", meta.name),
                )
                .with_field("setup")
            })?;
        if !tracks_by_clip.contains_key(&clip_ref) {
            let clip = doc
                .anim_clips
                .iter()
                .find(|c| c.id == clip_ref || c.name == clip_ref)
                .ok_or_else(|| {
                    ApiError::new(Code::NotFound, format!("找不到動畫段落：{clip_ref}"))
                        .with_field("setup")
                })?;
            let ev = Evaluator::new(&scene, clip);
            let track_dt = setup.dt.max(setup.duration / 2000.0);
            let n = (setup.duration / track_dt).ceil() as usize;
            let mut samples = Vec::with_capacity(n + 1);
            for k in 0..=n {
                let t = (k as f64 * track_dt).min(setup.duration);
                let poses = ev.eval(t);
                samples.push((t, posed_map(doc, scene, &poses)));
            }
            tracks_by_clip.insert(clip_ref.clone(), samples);
        }
        let samples = &tracks_by_clip[&clip_ref];
        bodies[i].kinematic_track = samples
            .iter()
            .filter_map(|(t, map)| {
                map.get(&(meta.target.clone(), meta.occurrence))
                    .map(|w| (*t, *w))
            })
            .collect();
    }
    Ok(())
}

fn build_joints(
    setup: &PhysicsSetup,
    metas: &[BodyMeta],
) -> Result<Vec<PhysJoint>, ApiError> {
    // 關節：目標換成第一個對應實體索引；限位／馬達換 SI。
    let first_index = |target: &AnimTarget| metas.iter().position(|m| &m.target == target);
    let mut joints: Vec<PhysJoint> = Vec::new();
    for j in &setup.joints {
        let a = first_index(&j.a).ok_or_else(|| {
            ApiError::new(
                Code::NotFound,
                format!(
                    "關節「{}」的物件 {} 已不存在，文件未變更",
                    j.name,
                    j.a.leaf_id()
                ),
            )
            .with_field("setup")
        })?;
        let b = match &j.b {
            Some(bt) => Some(first_index(bt).ok_or_else(|| {
                ApiError::new(
                    Code::NotFound,
                    format!(
                        "關節「{}」的物件 {} 已不存在，文件未變更",
                        j.name,
                        bt.leaf_id()
                    ),
                )
                .with_field("setup")
            })?),
            None => None,
        };
        let (pos_scale, vel_scale) = match j.kind {
            JointKind::Hinge => (std::f64::consts::PI / 180.0, std::f64::consts::PI / 180.0),
            JointKind::Slide => (0.001, 0.001),
        };
        joints.push(PhysJoint {
            kind: match j.kind {
                JointKind::Hinge => PhysJointKind::Hinge,
                JointKind::Slide => PhysJointKind::Slide,
            },
            a,
            b,
            anchor_mm: j.anchor,
            axis: j.axis,
            limits: j.limits.map(|l| [l[0] * pos_scale, l[1] * pos_scale]),
            motor: j.motor.as_ref().map(|m| PhysMotor {
                target_pos: m.target_pos.map(|v| v * pos_scale),
                target_vel: m.target_vel.map(|v| v * vel_scale),
                stiffness: m.stiffness,
                damping: m.damping,
                max_force: m.max_force,
            }),
            contacts_enabled: j.contacts_enabled,
        });
    }
    Ok(joints)
}

fn bake_clip_id(doc: &Doc, clip_name: &str) -> String {
    doc
        .anim_clips
        .iter()
        .find(|c| c.name == clip_name)
        .map(|c| c.id.clone())
        .unwrap_or_else(|| {
            let mut n = doc.anim_clips.len() + 1;
            loop {
                let id = format!("physics-{n}");
                if doc.anim_clips.iter().all(|c| c.id != id) {
                    break id;
                }
                n += 1;
            }
        })
}

fn bake_clip(
    doc: &Doc,
    scene: &AnimScene,
    metas: &[BodyMeta],
    result: &sim::physics::PhysResult,
    setup: &PhysicsSetup,
    opts: &PhysicsOptions,
) -> Result<(AnimClip, f64), ApiError> {
    // 烘焙成取樣段落（同名段落取代，保留 id）。
    let clip_name = opts
        .clip_name
        .clone()
        .unwrap_or_else(|| "物理模擬".to_owned());
    let clip_id = bake_clip_id(doc, &clip_name);
    let mut seen_targets: Vec<AnimTarget> = Vec::new();
    let mut tracks: Vec<SampledTrack> = Vec::new();
    for (i, meta) in metas.iter().enumerate() {
        // 固定物件不烘焙；銜接推擠者例外（播放要看得到它延續推擠）。
        if (meta.kind == BodyKind::Fixed && !meta.pusher)
            || seen_targets.contains(&meta.target)
        {
            continue;
        }
        seen_targets.push(meta.target.clone());
        tracks.push(SampledTrack {
            target: meta.target.clone(),
            keys: result
                .times
                .iter()
                .zip(result.poses.iter())
                .map(|(t, poses)| SampledKey {
                    t: *t,
                    world: poses[i],
                })
                .collect(),
        });
    }
    let bake_duration = result
        .times
        .last()
        .copied()
        .unwrap_or(setup.duration)
        .max(setup.dt);
    let action = AnimAction {
        id: format!("{clip_id}-sampled"),
        name: "物理烘焙".into(),
        targets: seen_targets.clone(),
        frame: RefFrame::World,
        kind: if tracks.is_empty() {
            ActionKind::Dwell
        } else {
            ActionKind::Sampled {
                tracks,
                basis: None,
            }
        },
        duration: bake_duration,
        start: Default::default(),
        delay: 0.0,
        easing: Default::default(),
        disabled: false,
        reversed: false,
        stop: None,
    };
    let clip = AnimClip {
        id: clip_id,
        name: clip_name,
        actions: vec![action],
        start_poses: seen_targets
            .iter()
            .filter_map(|t| {
                scene.nodes.get(t).map(|info| StartPose {
                    target: t.clone(),
                    local: info.rest_local,
                })
            })
            .collect(),
        play: PlaySettings::default(),
    };
    geom::anim::validate::validate_clip(&clip)
        .map_err(|e| ApiError::new(Code::Internal, format!("烘焙段落驗證失敗：{e}")))?;
    Ok((clip, bake_duration))
}

#[allow(clippy::too_many_arguments)]
fn physics_report(
    doc: &Doc,
    scene: &AnimScene,
    setup: &mut PhysicsSetup,
    metas: &[BodyMeta],
    bodies: &[PhysBody],
    result: &sim::physics::PhysResult,
    clip: &AnimClip,
    bake_duration: f64,
    warnings: Vec<String>,
    handoff: Option<&HandoffInfo>,
) -> Value {
    setup.engine = ENGINE_VERSION.to_owned();
    let suggestions = suggest_joints(doc, &scene, &setup);
    let final_poses: Vec<Value> = metas
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let w = result.poses.last().map(|p| p[i]).unwrap_or(bodies[i].world);
            json!({
                "key": m.key, "id": m.id, "name": m.name,
                "translation": [w[12], w[13], w[14]],
            })
        })
        .collect();
    let report = json!({
        "engine": ENGINE_VERSION,
        "duration": setup.duration,
        "dt": setup.dt,
        "sample_fps": setup.sample_fps,
        "ground_enabled": setup.ground_enabled,
        "ground_height": setup.ground_height,
        "steps": result.steps,
        "cancelled": result.cancelled,
        "times": result.times,
        "bodies": metas.iter().enumerate().map(|(i, m)| json!({
            "key": m.key, "id": m.id, "name": m.name,
            "target": serde_json::to_value(&m.target).unwrap_or(Value::Null),
            "kind": m.kind.name(),
            "volume_mm3": m.volume_mm3,
            "density": m.density,
            "mass_kg": m.mass.or_else(|| m.density.map(|d| d * m.volume_mm3 * 1e-9)),
            "bounce_dir": m.bounce_dir,
            "bounce_speed": m.bounce_speed,
            "woke": result.woke.get(i).copied().unwrap_or(false),
            "pusher": m.pusher,
        })).collect::<Vec<_>>(),
        "handoff": handoff.map(|h| json!({
            "clip_id": h.clip_id, "clip_name": h.clip_name, "pushers": h.pushers,
        })),
        "joints": serde_json::to_value(&setup.joints).unwrap_or(Value::Null),
        "suggested_joints": serde_json::to_value(&suggestions).unwrap_or(Value::Null),
        "final_poses": final_poses,
        "clip": { "id": clip.id, "name": clip.name, "duration": bake_duration },
        "warnings": warnings,
    });
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Paths;
    use geom::physics::BodySetup;

    fn doc_with(name: &str, ops: &[Value]) -> (Api, Doc, std::path::PathBuf) {
        let mut api = Api::new(Paths::unrestricted());
        let dir = crate::test_dir(name);
        let file = dir.join("a.d123");
        api.create(&crate::NewArgs {
            file: file.display().to_string(),
            force: true,
        })
        .unwrap();
        api.run(&crate::RunArgs {
            file: file.display().to_string(),
            ops: ops.to_vec(),
            out: None,
            in_place: true,
            dry_run: false,
            force: false,
        })
        .unwrap();
        let loaded = project::load(&api.paths, &file.display().to_string()).unwrap();
        (api, loaded.session.doc, file)
    }

    fn setup_for(doc: &Doc, kinds: &[BodyKind]) -> PhysicsSetup {
        let mut setup = PhysicsSetup::default();
        for (node, kind) in doc.nodes.iter().zip(kinds.iter()) {
            let mut b = BodySetup::new(AnimTarget::node(node.id()), *kind);
            if matches!(kind, BodyKind::Dynamic | BodyKind::WakeOnHit) {
                b.density = Some(1000.0);
            }
            setup.bodies.push(b);
        }
        setup
    }

    #[test]
    fn falling_cube_lands_and_bakes_sampled_clip() {
        let (mut api, doc, _file) = doc_with(
            "physics-fall",
            &[
                json!({"op":"add_prim","kind":"box","params":{"w":400,"d":400,"h":10},"pos":[0,0,0],"as":"floor"}),
                json!({"op":"add_prim","kind":"box","params":{"w":50,"d":50,"h":50},"pos":[0,0,200],"as":"cube"}),
            ],
        );
        let setup = setup_for(&doc, &[BodyKind::Fixed, BodyKind::Dynamic]);
        let out = simulate_doc(
            &doc,
            &mut api.kernel,
            &PhysicsOptions {
                setup: Some(setup),
                ..Default::default()
            },
        )
        .unwrap();
        let z = out.report["final_poses"][1]["translation"][2]
            .as_f64()
            .unwrap();
        assert!(z < 40.0 && z > -10.0, "cube should rest on floor, z={z}");
        assert!(matches!(
            out.clip.actions[0].kind,
            ActionKind::Sampled { .. }
        ));
        assert_eq!(out.setup.engine, ENGINE_VERSION);
    }

    #[test]
    fn bounce_dir_passes_through_to_simulation() {
        let (mut api, doc, _file) = doc_with(
            "physics-bounce-dir",
            &[
                json!({"op":"add_prim","kind":"box","params":{"w":400,"d":400,"h":10},"pos":[0,0,0],"as":"floor"}),
                json!({"op":"add_prim","kind":"box","params":{"w":50,"d":50,"h":50},"pos":[0,0,200],"as":"cube"}),
            ],
        );
        let mut setup = setup_for(&doc, &[BodyKind::Fixed, BodyKind::Dynamic]);
        for b in &mut setup.bodies {
            b.friction = 0.0;
            b.restitution = 1.0;
        }
        setup.bodies[1].bounce_dir = Some([1.0, 0.0, 0.0]);
        let out = simulate_doc(
            &doc,
            &mut api.kernel,
            &PhysicsOptions {
                setup: Some(setup),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(
            out.report["bodies"][1]["bounce_dir"],
            json!([1.0, 0.0, 0.0])
        );
        let x = out.report["final_poses"][1]["translation"][0]
            .as_f64()
            .unwrap();
        assert!(x > 100.0, "反彈改向 +X 後應飛出，x={x}");
        assert_eq!(out.setup.bodies[1].bounce_dir, Some([1.0, 0.0, 0.0]));
    }

    #[test]
    fn missing_density_and_deleted_joint_target_error_without_mutating() {
        let (mut api, doc, _file) = doc_with(
            "physics-errors",
            &[
                json!({"op":"add_prim","kind":"box","params":{"w":50,"d":50,"h":50},"pos":[0,0,200],"as":"cube"}),
            ],
        );
        let mut setup = setup_for(&doc, &[BodyKind::Dynamic]);
        setup.bodies[0].density = None;
        let err = simulate_doc(
            &doc,
            &mut api.kernel,
            &PhysicsOptions {
                setup: Some(setup.clone()),
                ..Default::default()
            },
        )
        .err()
        .unwrap();
        assert!(err.message.contains("密度"), "{}", err.message);

        setup.bodies[0].density = Some(1000.0);
        setup.joints.push(JointSetup {
            id: "j1".into(),
            name: "gone".into(),
            kind: JointKind::Slide,
            a: AnimTarget::node("deleted-id"),
            b: None,
            anchor: [0.0; 3],
            axis: [1.0, 0.0, 0.0],
            limits: Some([0.0, 100.0]),
            motor: None,
            contacts_enabled: false,
        });
        let before = doc.physics.clone();
        let err = simulate_doc(
            &doc,
            &mut api.kernel,
            &PhysicsOptions {
                setup: Some(setup),
                ..Default::default()
            },
        )
        .err()
        .unwrap();
        assert!(err.message.contains("已不存在"), "{}", err.message);
        assert_eq!(doc.physics, before);
    }

    #[test]
    fn slide_joint_stops_at_limit_under_gravity() {
        let (mut api, doc, _file) = doc_with(
            "physics-slide",
            &[
                json!({"op":"add_prim","kind":"box","params":{"w":50,"d":50,"h":50},"pos":[0,0,0],"as":"drawer"}),
            ],
        );
        let mut setup = setup_for(&doc, &[BodyKind::Dynamic]);
        setup.gravity = [9810.0, 0.0, 0.0];
        setup.duration = 2.0;
        // 抽屜中心在 z=0、地面預設開會摩擦拖住滑軌；本測試只驗滑軌。
        setup.ground_enabled = false;
        setup.joints.push(JointSetup {
            id: "j1".into(),
            name: "slide".into(),
            kind: JointKind::Slide,
            a: AnimTarget::node(doc.nodes[0].id()),
            b: None,
            anchor: [0.0; 3],
            axis: [1.0, 0.0, 0.0],
            limits: Some([0.0, 100.0]),
            motor: None,
            contacts_enabled: false,
        });
        let out = simulate_doc(
            &doc,
            &mut api.kernel,
            &PhysicsOptions {
                setup: Some(setup),
                ..Default::default()
            },
        )
        .unwrap();
        let x = out.report["final_poses"][0]["translation"][0]
            .as_f64()
            .unwrap();
        assert!(
            (x - 100.0).abs() < 5.0,
            "drawer should stop at limit, x={x}"
        );
    }

    #[test]
    fn wake_on_hit_with_handoff_pushes_ball_away() {
        // motion5 形狀：方塊前段 ease_in_out 移動 32 mm 撞到球，
        // 球設碰撞後動態、反彈方向 +X。沒銜接時球停在原地不醒；
        // 銜接前段末姿態＋方塊延續推擠後，球被撞醒並沿反彈方向
        // 以反彈速度往 +X 離開，停在地面上不掉下去（0.39.1）。
        let (mut api, doc, _file) = doc_with(
            "physics-wake-handoff",
            &[
                json!({"op":"add_prim","kind":"box","params":{"w":20,"d":20,"h":20},"pos":[69,58,0],"as":"box"}),
                json!({"op":"add_prim","kind":"sphere","params":{"r":10},"pos":[120,60,10],"as":"ball"}),
                json!({"op":"anim_clip_add","name":"動畫 1","as":"c"}),
                json!({"op":"anim_action_add","clip_id":"$c","targets":[{"id":"$box"}],
                    "motion":{"type":"move","delta":[32,0,0]},"duration":1.0,"easing":"ease_in_out"}),
            ],
        );
        let mut setup = setup_for(&doc, &[BodyKind::Fixed, BodyKind::WakeOnHit]);
        setup.duration = 1.0;
        setup.bodies[1].bounce_dir = Some([1.0, 0.0, 0.0]);

        let still = simulate_doc(
            &doc,
            &mut api.kernel,
            &PhysicsOptions {
                setup: Some(setup.clone()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(still.report["bodies"][1]["woke"], json!(false));
        let x = still.report["final_poses"][1]["translation"][0]
            .as_f64()
            .unwrap();
        assert!((x - 120.0).abs() < 2.0, "沒銜接球應停在原地 x={x}");

        let out = simulate_doc(
            &doc,
            &mut api.kernel,
            &PhysicsOptions {
                setup: Some(setup),
                handoff_clip: Some(doc.anim_clips[0].id.clone()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(out.report["bodies"][1]["woke"], json!(true));
        assert_eq!(out.report["bodies"][0]["pusher"], json!(true));
        assert_eq!(out.report["ground_enabled"], json!(true));
        assert_eq!(out.report["bodies"][1]["bounce_speed"], json!(600.0));
        let pos = &out.report["final_poses"][1]["translation"];
        let (x, z) = (pos[0].as_f64().unwrap(), pos[2].as_f64().unwrap());
        assert!(x > 200.0, "喚醒即沿反彈方向 +X 離開 x={x}");
        assert!(z > -5.0 && z < 25.0, "停在地面上不掉下去 z={z}");
        // 烘焙軌含推擠方塊與球，播放看得到延續推擠。
        let ActionKind::Sampled { tracks, .. } = &out.clip.actions[0].kind else {
            panic!("應烘焙成取樣段落");
        };
        assert_eq!(tracks.len(), 2);
    }

    #[test]
    fn ground_on_by_default_and_no_ground_override() {
        // 沒有固定地板物件：地面預設開（高度 0），方塊停在地面上；
        // no_ground 覆寫後一直掉。報告含地面設定。box 原點在底面
        // 中心（XY 置中、底面 z=0），停在地面時原點 z≈0，不是半高。
        let (mut api, doc, _file) = doc_with(
            "physics-ground",
            &[
                json!({"op":"add_prim","kind":"box","params":{"w":50,"d":50,"h":50},"pos":[0,0,200],"as":"cube"}),
            ],
        );
        let setup = setup_for(&doc, &[BodyKind::Dynamic]);
        let out = simulate_doc(
            &doc,
            &mut api.kernel,
            &PhysicsOptions {
                setup: Some(setup.clone()),
                ..Default::default()
            },
        )
        .unwrap();
        let z = out.report["final_poses"][0]["translation"][2]
            .as_f64()
            .unwrap();
        assert!(z.abs() < 5.0, "停在地面上 z={z}");
        assert_eq!(out.report["ground_enabled"], json!(true));
        assert_eq!(out.report["ground_height"], json!(0.0));
        let out = simulate_doc(
            &doc,
            &mut api.kernel,
            &PhysicsOptions {
                setup: Some(setup),
                no_ground: true,
                ..Default::default()
            },
        )
        .unwrap();
        let z = out.report["final_poses"][0]["translation"][2]
            .as_f64()
            .unwrap();
        assert!(z < -500.0, "關地面一直掉 z={z}");
        assert_eq!(out.report["ground_enabled"], json!(false));
    }

    #[test]
    fn bake_writes_setup_and_clip_reopenable() {
        let (mut api, doc, file) = doc_with(
            "physics-bake",
            &[
                json!({"op":"add_prim","kind":"box","params":{"w":400,"d":400,"h":10},"pos":[0,0,0],"as":"floor"}),
                json!({"op":"add_prim","kind":"box","params":{"w":50,"d":50,"h":50},"pos":[0,0,200],"as":"cube"}),
            ],
        );
        let setup = setup_for(&doc, &[BodyKind::Fixed, BodyKind::Dynamic]);
        let out_file = file.with_file_name("baked.d123");
        let report = api
            .physics(&PhysicsArgs {
                file: file.display().to_string(),
                setup: Some(serde_json::to_value(&setup).unwrap()),
                duration: None,
                density: None,
                bake: true,
                clip_name: Some("物理模擬".into()),
                handoff_clip: None,
                no_ground: false,
                ground_height: None,
                out: Some(out_file.display().to_string()),
                in_place: false,
                force: true,
            })
            .unwrap();
        assert_eq!(report["baked"], json!(true));
        let text = std::fs::read_to_string(&out_file).unwrap();
        assert!(
            text.contains("\"version\":11"),
            "format version 11 expected"
        );
        let loaded = project::load(&api.paths, &out_file.display().to_string()).unwrap();
        assert!(!loaded.session.doc.physics.is_empty());
        assert_eq!(loaded.session.doc.anim_clips.len(), 1);
        assert!(matches!(
            loaded.session.doc.anim_clips[0].actions[0].kind,
            ActionKind::Sampled { .. }
        ));
    }

    #[test]
    fn stop_on_touch_hands_over_to_physics_at_contact() {
        // 方塊 1 秒走 60 mm、球在 31 mm 外：約 0.52 秒碰到，方塊停住，
        // 球從那一刻帶著撞擊速度往 +X 走。
        let (mut api, mut doc, _file) = doc_with(
            "physics-takeover",
            &[
                json!({"op":"add_prim","kind":"box","params":{"w":20,"d":20,"h":20},"pos":[69,58,0],"as":"box"}),
                json!({"op":"add_prim","kind":"sphere","params":{"r":10},"pos":[120,60,10],"as":"ball"}),
                json!({"op":"anim_clip_add","name":"動畫 1","as":"c"}),
                json!({"op":"anim_action_add","clip_id":"$c","targets":[{"id":"$box"}],
                    "motion":{"type":"move","delta":[60,0,0]},"duration":1.0}),
            ],
        );
        doc.anim_clips[0].actions[0].stop = Some(Default::default());
        let mut setup = setup_for(&doc, &[BodyKind::Fixed, BodyKind::WakeOnHit]);
        setup.duration = 1.0;
        let out = simulate_doc(
            &doc,
            &mut api.kernel,
            &PhysicsOptions {
                setup: Some(setup),
                handoff_clip: Some(doc.anim_clips[0].id.clone()),
                ..Default::default()
            },
        )
        .unwrap();
        let t = out.takeover.as_ref().expect("應從接觸時刻接手").time;
        assert!(t > 0.4 && t < 0.65, "t={t}");
        let x = |i: usize| {
            out.report["final_poses"][i]["translation"][0]
                .as_f64()
                .unwrap()
        };
        assert!(x(0) < 105.0, "方塊停在接觸處，不再往前推 x={}", x(0));
        assert!(x(1) > 130.0, "球帶著撞擊速度離開 x={}", x(1));

        // 接進段落後停點仍找得到（球跑掉不影響方塊停下）。
        let mut clip = out.takeover.as_ref().unwrap().clip.clone();
        let mut physics = out.clip.actions[0].clone();
        out.takeover.as_ref().unwrap().place(&clip, &mut physics);
        clip.actions.push(physics);
        let again = crate::collision::resolve_stops(
            &doc,
            &mut api.kernel,
            &clip,
            &Default::default(),
        )
        .unwrap();
        let at = again.clip.actions[0].stop.and_then(|s| s.at).unwrap();
        assert!((at - t).abs() < 0.02, "at={at} t={t}");
    }
}
