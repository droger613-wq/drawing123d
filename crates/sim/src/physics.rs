//! P2 剛體物理（0.35.0）：封裝 Rapier（rapier3d-f64）。
//!
//! 公開介面只用 `f64`、頂點陣列與 column-major `[f64; 16]` 世界矩陣（mm），
//! Rapier／glamx 型別不外洩（規劃 MOTION_PHYSICS_PLAN 第 9 節）。
//! 進引擎邊界換 SI：長度 mm→m（×10⁻³）、體積 mm³→m³（×10⁻⁹）、
//! 重力 mm/s²→m/s²、角速度 rad/s。專案 glam（0.34）與 Rapier 內含的
//! glamx（glam 0.33）型別不互通，一律以分量重建（同 P1 的 `parry_quat`）。
//!
//! 固定時間步長、建立順序照輸入順序、不用平行求解：同機同版本同設定重跑
//! 結果一致。跨平台未實測的組合不承諾逐位元一致。

use super::{Control, MeshShape, ShapeMode, decompose, parry_quat};
use glam::{DMat4, DQuat, DVec3};
use rapier3d_f64::dynamics::{
    CCDSolver, CoefficientCombineRule, ImpulseJointSet, IntegrationParameters, IslandManager,
    MultibodyJointSet, PrismaticJointBuilder, RevoluteJointBuilder, RigidBodyBuilder,
    RigidBodyHandle, RigidBodySet,
};
use rapier3d_f64::geometry::{
    ColliderBuilder, ColliderHandle, ColliderSet, DefaultBroadPhase, NarrowPhase,
};
use rapier3d_f64::math::{Pose, Vector};
use rapier3d_f64::na::Unit;
use rapier3d_f64::pipeline::PhysicsPipeline;
use rapier3d_f64::prelude::SoftBodySet;
use std::sync::atomic::Ordering;

mod live;
mod solid;
pub mod viewer;
pub use live::{Live, Touch};

/// 引擎版本字串（記錄進設定與報告，重跑比對用）。
pub const ENGINE_VERSION: &str = "rapier3d-f64 0.36.1";

const MM: f64 = 0.001; // mm → m

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PhysBodyKind {
    #[default]
    Fixed,
    Kinematic,
    Dynamic,
    /// 碰撞後動態：以零重力動態剛體等待（這樣與運動學／動態物件的
    /// 接觸才會被引擎計算；固定對運動學的接觸預設被過濾掉），被
    /// 動態／運動學／已喚醒物件碰到後啟用重力，之後同動態物件。
    /// 靜置在固定地面上不會醒來。
    WakeOnHit,
}

/// 一個剛體：形狀（局部 mm）＋初始世界矩陣（mm）＋物性。
#[derive(Clone, Debug)]
pub struct PhysBody {
    pub shape: MeshShape,
    pub world: [f64; 16],
    pub kind: PhysBodyKind,
    /// 密度 kg/m³（質量 = 體積 × 密度）。動態／碰撞後動態物件必填（或給 `mass`）。
    pub density: Option<f64>,
    /// 直接指定質量 kg（優先；慣量以等密度分布估計）。
    pub mass: Option<f64>,
    /// 有效實體體積 mm³（呼叫端量測；給質量換算與缺項檢查）。
    pub volume_mm3: Option<f64>,
    pub friction: f64,
    pub restitution: f64,
    /// 自訂反彈方向（世界座標，0.38.0）：`None` 沿接觸法線反彈；有值時
    /// 被喚醒／撞到地面的那一步把速度改為此方向 × `bounce_speed`
    /// （0.39.1），撞牆等真正反彈（速度反轉）時也改向此方向、大小
    /// 保留（只作用於動態／碰撞後動態；同一物件同時吃重力與反彈）。
    pub bounce_dir: Option<[f64; 3]>,
    /// 反彈速度 mm/s（0.39.1，預設 600）：被喚醒／撞地時沿
    /// `bounce_dir` 的速度大小；0 表示保留撞擊當下的速度大小。
    pub bounce_speed: f64,
    /// 初始線速度 mm/s、角速度 rad/s（世界座標）。碰撞後動態物件
    /// 在被喚醒的那一步才疊加，未被碰到前停在原地。
    pub linvel: [f64; 3],
    pub angvel: [f64; 3],
    /// 運動學物件的軌跡：(時間秒, 世界矩陣 mm)，依時間遞增；每步取插值姿態。
    pub kinematic_track: Vec<(f64, [f64; 16])>,
}

impl PhysBody {
    pub fn new(shape: MeshShape, world: [f64; 16], kind: PhysBodyKind) -> Self {
        Self {
            shape,
            world,
            kind,
            density: None,
            mass: None,
            volume_mm3: None,
            friction: 0.5,
            restitution: 0.0,
            bounce_dir: None,
            bounce_speed: 600.0,
            linvel: [0.0; 3],
            angvel: [0.0; 3],
            kinematic_track: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhysJointKind {
    Hinge,
    Slide,
}

/// 關節馬達（SI 已換算前的值：鉸鏈 rad／rad/s、滑軌 m／m/s 由呼叫端給，
/// 見 `PhysJoint` 說明；這裡直接收 SI，避免邊界外再換一次）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PhysMotor {
    pub target_pos: Option<f64>,
    pub target_vel: Option<f64>,
    pub stiffness: f64,
    pub damping: f64,
    pub max_force: Option<f64>,
}

/// 一個關節：`a`／`b` 是 `bodies` 索引，`b = None` 接固定世界錨點。
/// `anchor_mm`／`axis` 世界座標。`limits` 與馬達目標用 SI：
/// 鉸鏈 rad／rad/s、滑軌 m／m/s，相對初始姿態量測。
#[derive(Clone, Debug)]
pub struct PhysJoint {
    pub kind: PhysJointKind,
    pub a: usize,
    pub b: Option<usize>,
    pub anchor_mm: [f64; 3],
    pub axis: [f64; 3],
    pub limits: Option<[f64; 2]>,
    pub motor: Option<PhysMotor>,
    pub contacts_enabled: bool,
}

/// 模擬設定：固定步長獨立於視口幀率。
#[derive(Clone, Copy, Debug)]
pub struct PhysSettings {
    /// 重力 mm/s²。
    pub gravity_mm_s2: [f64; 3],
    pub duration: f64,
    pub dt: f64,
    /// 取樣間隔秒（預覽／烘焙）；實際取樣點對齊步長整數倍。
    pub sample_dt: f64,
    /// 地面高度 mm（世界 Z，0.39.1）：`Some(z)` 放一面看不見的固定
    /// 地面（頂面在 z），物件不會掉到地面以下；`None` 不放地面。
    /// 呼叫端決定預設（文件設定預設開、高度 0）。
    pub ground_height_mm: Option<f64>,
}

impl Default for PhysSettings {
    fn default() -> Self {
        Self {
            gravity_mm_s2: [0.0, 0.0, -9810.0],
            duration: 2.0,
            dt: 1.0 / 240.0,
            sample_dt: 1.0 / 30.0,
            ground_height_mm: None,
        }
    }
}

/// 模擬結果：每個取樣時刻、每個物件的世界矩陣（mm）。
#[derive(Clone, Debug)]
pub struct PhysResult {
    pub times: Vec<f64>,
    /// `poses[取樣][物件]` 世界矩陣（mm，column-major）。
    pub poses: Vec<Vec<[f64; 16]>>,
    /// 實際跑的固定步數。
    pub steps: usize,
    /// 每個物件是否曾被碰撞喚醒（只有碰撞後動態物件可能為 true）。
    pub woke: Vec<bool>,
    pub cancelled: bool,
    pub engine: &'static str,
}

fn vec_m(v: [f64; 3]) -> Vector {
    Vector::new(v[0] * MM, v[1] * MM, v[2] * MM)
}

fn pose_m(world: &[f64; 16]) -> (Pose, DVec3) {
    let (t, q, s) = decompose(world);
    (
        Pose::from_parts(Vector::new(t.x * MM, t.y * MM, t.z * MM), parry_quat(q)),
        s,
    )
}

/// 世界矩陣（mm）→ 引擎姿態（m），軌跡插值用（平移線性、旋轉 slerp）。
fn track_pose(track: &[(f64, [f64; 16])], t: f64, fallback: &[f64; 16]) -> Pose {
    if track.is_empty() {
        return pose_m(fallback).0;
    }
    if t <= track[0].0 {
        return pose_m(&track[0].1).0;
    }
    let last = track[track.len() - 1];
    if t >= last.0 {
        return pose_m(&last.1).0;
    }
    let i = track.partition_point(|(kt, _)| *kt <= t);
    let (ta, ma) = track[i - 1];
    let (tb, mb) = track[i];
    let u = if tb > ta { (t - ta) / (tb - ta) } else { 1.0 };
    let (pa, qa, _) = decompose(&ma);
    let (pb, qb, _) = decompose(&mb);
    let p = pa.lerp(pb, u);
    let q: DQuat = qa.slerp(qb, u).normalize();
    Pose::from_parts(Vector::new(p.x * MM, p.y * MM, p.z * MM), parry_quat(q))
}

/// 引擎姿態（m）＋原始縮放 → 世界矩陣（mm）。
fn world_mm(pose: &Pose, scale: DVec3) -> [f64; 16] {
    let t = pose.translation;
    let q = pose.rotation;
    let rot = DMat4::from_quat(DQuat::from_xyzw(q.x, q.y, q.z, q.w));
    let m = DMat4::from_translation(DVec3::new(t.x / MM, t.y / MM, t.z / MM))
        * rot
        * DMat4::from_scale(scale);
    m.to_cols_array()
}

/// 跑一段剛體物理模擬。回 `Err` 表示設定缺項或形狀無法建立（訊息指出物件索引），
/// 不會假裝模擬成功。取消時回已取樣的部分結果並標 `cancelled`。
/// 流程：設定驗證 → 反彈方向正規化 → 建剛體 → 建關節 → 固定步長
/// 步進取樣。引擎狀態全收在 SimWorld，公開介面不外洩 Rapier 型別；
/// 建立順序照輸入順序，確保同設定重跑結果一致。
pub fn simulate(
    bodies: &[PhysBody],
    joints: &[PhysJoint],
    settings: &PhysSettings,
    ctl: Option<&Control>,
) -> Result<PhysResult, String> {
    let (steps, sample_every) = validate_settings(bodies, settings)?;
    let mut scene = Scene::build(bodies, joints, settings.ground_height_mm)?;
    let (times, poses, done_steps, cancelled) = scene.run(bodies, settings, steps, sample_every, ctl);
    Ok(PhysResult {
        times,
        poses,
        steps: done_steps,
        woke: scene.awake,
        cancelled,
        engine: ENGINE_VERSION,
    })
}

/// 設定檢查：缺項明確報錯，不猜測。回傳（固定步數, 取樣間隔步數）。
fn validate_settings(
    bodies: &[PhysBody],
    settings: &PhysSettings,
) -> Result<(usize, usize), String> {
    if bodies.is_empty() {
        return Err("沒有物理物件".into());
    }
    if !(settings.duration.is_finite() && settings.duration > 0.0) {
        return Err("模擬時長必須大於 0".into());
    }
    if !(settings.dt.is_finite() && settings.dt > 0.0 && settings.dt <= settings.duration) {
        return Err("固定步長無效".into());
    }
    if !(settings.sample_dt.is_finite() && settings.sample_dt > 0.0) {
        return Err("取樣間隔無效".into());
    }
    if settings
        .ground_height_mm
        .is_some_and(|z| !z.is_finite())
    {
        return Err("地面高度必須是有限數值".into());
    }
    for (i, b) in bodies.iter().enumerate() {
        if !(b.bounce_speed.is_finite() && b.bounce_speed >= 0.0) {
            return Err(format!("物件 {i} 的反彈速度必須是 0 或正數 mm/s"));
        }
    }
    let steps = (settings.duration / settings.dt).round() as usize;
    if steps == 0 || steps > 2_000_000 {
        return Err("模擬步數超出範圍".into());
    }
    let sample_every = ((settings.sample_dt / settings.dt).round() as usize).max(1);
    Ok((steps, sample_every))
}

fn normalized_bounce_dirs(bodies: &[PhysBody]) -> Result<Vec<Option<Vector>>, String> {
    // 自訂反彈方向先正規化（作用於動態／碰撞後動態；固定／運動學忽略）。
    let mut bounce_dirs: Vec<Option<Vector>> = Vec::with_capacity(bodies.len());
    for (i, b) in bodies.iter().enumerate() {
        let dir = match (b.kind, b.bounce_dir) {
            (PhysBodyKind::Dynamic | PhysBodyKind::WakeOnHit, Some(d)) => {
                let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                if !(len.is_finite() && len > 1e-12) {
                    return Err(format!("物件 {i} 的反彈方向無效（零向量或非有限數值）"));
                }
                Some(Vector::new(d[0] / len, d[1] / len, d[2] / len))
            }
            _ => None,
        };
        bounce_dirs.push(dir);
    }
    Ok(bounce_dirs)
}

/// 密度：指定質量優先（以密度分布估慣量），否則體積 × 密度。
/// 缺密度又缺質量（或缺體積）明確報錯，不猜測。
fn body_density(i: usize, b: &PhysBody, scale: DVec3) -> Result<f64, String> {
    let density = if matches!(b.kind, PhysBodyKind::Dynamic | PhysBodyKind::WakeOnHit) {
        match (b.mass, b.density, b.volume_mm3) {
            (Some(m), _, Some(v)) if m > 0.0 && v > 0.0 => m / (v * 1e-9),
            (Some(m), _, _) if m > 0.0 => {
                // 沒有體積：用形狀包圍盒體積估密度分布（慣量近似）。
                let (lo, hi) = b.shape.bbox();
                let v = ((hi[0] - lo[0]) * scale.x.abs())
                    * ((hi[1] - lo[1]) * scale.y.abs())
                    * ((hi[2] - lo[2]) * scale.z.abs());
                if v <= 0.0 {
                    return Err(format!("物件 {i} 無法估計體積，請填密度"));
                }
                m / (v * 1e-9)
            }
            (None, Some(d), _) if d > 0.0 => d,
            _ => {
                return Err(format!(
                    "物件 {i} 是動態／碰撞後動態剛體但缺密度／質量，請先填物性"
                ));
            }
        }
    } else {
        0.0
    };
    Ok(density)
}

/// 取樣目前姿態：每個物件的世界矩陣（mm，含原始縮放）。
fn sample_poses(
    rb_set: &RigidBodySet,
    handles: &[RigidBodyHandle],
    scales: &[DVec3],
) -> Vec<[f64; 16]> {
    handles
        .iter()
        .enumerate()
        .map(|(i, h)| world_mm(rb_set[*h].position(), scales[i]))
        .collect()
}

/// Rapier 世界狀態：剛體／碰撞體／關節集合與求解管線。
/// 建立順序照輸入順序、固定步長、不用平行求解（見檔頭）。
struct SimWorld {
    shapes: solid::Shapes,
    rb_set: RigidBodySet,
    collider_set: ColliderSet,
    impulse_joints: ImpulseJointSet,
    pipeline: PhysicsPipeline,
    islands: IslandManager,
    broad_phase: DefaultBroadPhase,
    narrow_phase: NarrowPhase,
    multibody_joints: MultibodyJointSet,
    soft_bodies: SoftBodySet,
    ccd: CCDSolver,
}

impl SimWorld {
    fn new() -> Self {
        Self {
            shapes: Default::default(),
            rb_set: RigidBodySet::new(),
            collider_set: ColliderSet::new(),
            impulse_joints: ImpulseJointSet::new(),
            pipeline: PhysicsPipeline::new(),
            islands: IslandManager::new(),
            broad_phase: DefaultBroadPhase::new(),
            narrow_phase: NarrowPhase::new(),
            multibody_joints: MultibodyJointSet::new(),
            soft_bodies: SoftBodySet::new(),
            ccd: CCDSolver::new(),
        }
    }

    /// 建立一個剛體與其碰撞體，回傳剛體／碰撞體 handle 與原始縮放。
    fn add_body(
        &mut self,
        i: usize,
        b: &PhysBody,
    ) -> Result<(RigidBodyHandle, ColliderHandle, DVec3), String> {
        if b.shape.is_empty() {
            return Err(format!("物件 {i} 沒有可用碰撞形狀（網格為空）"));
        }
        let (pose, scale) = pose_m(&b.world);
        // 動態／運動學物件不能用三角網格（無體積、接觸不穩）：
        // mesh 策略自動改凸形分解，hull 維持凸包；固定物件照原策略。
        let mut shape = b.shape.clone();
        if b.kind != PhysBodyKind::Fixed && shape.mode == ShapeMode::Mesh {
            shape.mode = ShapeMode::Convex;
        }
        let shared = self
            .shapes
            .get(&shape, scale * MM)
            .map_err(|e| format!("物件 {i} 碰撞形狀建立失敗：{e}"))?;

        let wake = b.kind == PhysBodyKind::WakeOnHit;
        let builder = match b.kind {
            PhysBodyKind::Fixed => RigidBodyBuilder::fixed(),
            PhysBodyKind::Kinematic => RigidBodyBuilder::kinematic_position_based(),
            // 碰撞後動態先以零重力動態等待：固定剛體與運動學推擠者的
            // 接觸會被引擎預設過濾，偵測不到碰撞；零重力動態則能被
            // 推擠、能偵測接觸，喚醒時再啟用重力（見 wake_contacts）。
            PhysBodyKind::Dynamic | PhysBodyKind::WakeOnHit => RigidBodyBuilder::dynamic(),
        };
        let rb = builder
            .position(pose)
            // 喚醒前的初始速度不生效，喚醒那一步才疊加（wake_contacts）。
            .linvel(if wake { Vector::ZERO } else { vec_m(b.linvel) })
            .angvel(if wake {
                Vector::ZERO
            } else {
                Vector::new(b.angvel[0], b.angvel[1], b.angvel[2])
            })
            .gravity_scale(if wake { 0.0 } else { 1.0 })
            // 等待喚醒期間不睡著，避免接觸偵測漏掉輕碰。
            .can_sleep(!wake)
            .ccd_enabled(matches!(
                b.kind,
                PhysBodyKind::Dynamic | PhysBodyKind::WakeOnHit
            ))
            .build();
        let handle = self.rb_set.insert(rb);
        let density = body_density(i, b, scale)?;
        let collider = ColliderBuilder::new(shared)
            .friction(b.friction.max(0.0))
            .restitution(b.restitution.clamp(0.0, 1.0))
            .density(density)
            .build();
        let collider = self
            .collider_set
            .insert_with_parent(collider, handle, &mut self.rb_set);
        Ok((handle, collider, scale))
    }

    /// 建立地面（0.39.1）：看不見的固定半空間，平面在 `z_mm`、
    /// 外法線 +Z（平面以下為實體）。不要用巨大 cuboid 代替：
    /// CI 實測 1000×1000 m 平板會讓靜置在地面上的碰撞後動態
    /// 物件被接觸求解器彈走（1 秒內 z 50→499 mm），推板也因此
    /// 碰不到它；半空間是引擎專門的無限平面形狀，接觸穩定。
    /// 摩擦／反彈係數用 Multiply × 1.0 做中性乘數：合成係數
    /// 等於物件自己設的值（預設平均會把物件摩擦 0 變 0.25、
    /// 反彈係數砍半，地面沒有自己的係數欄位，不該稀釋物件設定）。
    /// 固定剛體：碰撞後動態物件靜置在地面上不會自己醒來
    /// （wake_contacts 只認動態／運動學／已喚醒者的接觸）。
    fn add_ground(&mut self, z_mm: f64) -> ColliderHandle {
        let rb = RigidBodyBuilder::fixed()
            .position(Pose::from_parts(
                Vector::new(0.0, 0.0, z_mm * MM),
                parry_quat(DQuat::IDENTITY),
            ))
            .build();
        let handle = self.rb_set.insert(rb);
        let collider =
            ColliderBuilder::halfspace(Unit::new_unchecked(Vector::new(0.0, 0.0, 1.0)))
                .friction(1.0)
                .friction_combine_rule(CoefficientCombineRule::Multiply)
                .restitution(1.0)
                .restitution_combine_rule(CoefficientCombineRule::Multiply)
                .build();
        self.collider_set
            .insert_with_parent(collider, handle, &mut self.rb_set)
    }

    /// 建立一個關節：錨點／軸向換到兩端物件的局部座標（初始姿態）。
    fn add_joint(
        &mut self,
        ji: usize,
        j: &PhysJoint,
        bodies: &[PhysBody],
        handles: &[RigidBodyHandle],
    ) -> Result<(), String> {
        if j.a >= bodies.len() || j.b.is_some_and(|b| b >= bodies.len()) {
            return Err(format!("關節 {ji} 的物件索引超出範圍"));
        }
        let axis_len = (j.axis[0].powi(2) + j.axis[1].powi(2) + j.axis[2].powi(2)).sqrt();
        if axis_len <= 1e-12 {
            return Err(format!("關節 {ji} 的軸向是零向量"));
        }
        let axis_world = Vector::new(
            j.axis[0] / axis_len,
            j.axis[1] / axis_len,
            j.axis[2] / axis_len,
        );
        let anchor_world = vec_m(j.anchor_mm);
        // 錨點／軸向換到兩端物件的局部座標（初始姿態）。
        let local = |idx: usize| -> (Vector, Vector) {
            let (pose, _) = pose_m(&bodies[idx].world);
            let inv = pose.inverse();
            (inv * anchor_world, inv.rotation * axis_world)
        };
        let (anchor1, axis1) = local(j.a);
        // b 省略：隱形固定錨點剛體，姿態即世界原點，局部座標 = 世界座標。
        let (handle_b, anchor2, axis2) = match j.b {
            Some(bi) => {
                let (a2, ax2) = local(bi);
                (handles[bi], a2, ax2)
            }
            None => {
                let h = self.rb_set.insert(RigidBodyBuilder::fixed().build());
                (h, anchor_world, axis_world)
            }
        };
        match j.kind {
            PhysJointKind::Hinge => {
                self.add_hinge(j, anchor1, axis1, anchor2, axis2, handles[j.a], handle_b)
            }
            PhysJointKind::Slide => {
                self.add_slide(j, anchor1, axis1, anchor2, axis2, handles[j.a], handle_b)
            }
        }
        Ok(())
    }

    fn add_hinge(
        &mut self,
        j: &PhysJoint,
        anchor1: Vector,
        axis1: Vector,
        anchor2: Vector,
        axis2: Vector,
        handle_a: RigidBodyHandle,
        handle_b: RigidBodyHandle,
    ) {
        let mut builder = RevoluteJointBuilder::new(axis1)
            .local_anchor1(anchor1)
            .local_anchor2(anchor2)
            .contacts_enabled(j.contacts_enabled);
        // 兩端局部軸不同（物件初始朝向不同）時直接改 joint frame。
        builder.0.data.set_local_axis2(axis2);
        // Rapier 鉸鏈座標與物件 a 繞 +axis 的轉角反號（同滑軌）：
        // 公開介面的限位／馬達目標以 a 繞 +axis 轉動為正，進引擎
        // 前取負並交換上下限，否則馬達目標 +90° 會把門轉到 -90°
        //（CI hinge 測試 pos≈(2.5,-100) 的根因）。
        if let Some([lo, hi]) = j.limits {
            builder = builder.limits([-hi, -lo]);
        }
        if let Some(m) = &j.motor {
            let negated = PhysMotor {
                target_pos: m.target_pos.map(|v| -v),
                target_vel: m.target_vel.map(|v| -v),
                ..*m
            };
            builder = apply_motor_hinge(builder, &negated);
        }
        self.impulse_joints
            .insert(handle_a, handle_b, builder.build(), true);
    }

    fn add_slide(
        &mut self,
        j: &PhysJoint,
        anchor1: Vector,
        axis1: Vector,
        anchor2: Vector,
        axis2: Vector,
        handle_a: RigidBodyHandle,
        handle_b: RigidBodyHandle,
    ) {
        let mut builder = PrismaticJointBuilder::new(axis1)
            .local_anchor1(anchor1)
            .local_anchor2(anchor2)
            .contacts_enabled(j.contacts_enabled);
        builder.0.data.set_local_axis2(axis2);
        // Rapier 滑軌座標是 (anchor2 − anchor1)·axis1：物件 a 沿
        // +axis 滑出時座標為負。公開介面的限位／馬達目標以 a 的
        // 滑出位移為正，進引擎前取負並交換上下限，否則 [0, 0.4]
        // 會把抽屜擋在原地（CI 抽屜測試 x≈0 的根因）。
        if let Some([lo, hi]) = j.limits {
            builder = builder.limits([-hi, -lo]);
        }
        if let Some(m) = &j.motor {
            let negated = PhysMotor {
                target_pos: m.target_pos.map(|v| -v),
                target_vel: m.target_vel.map(|v| -v),
                ..*m
            };
            builder = apply_motor_slide(builder, &negated);
        }
        self.impulse_joints
            .insert(handle_a, handle_b, builder.build(), true);
    }

    fn step(&mut self, gravity: Vector, params: &IntegrationParameters) {
        self.pipeline.step(
            gravity,
            params,
            &mut self.islands,
            &mut self.broad_phase,
            &mut self.narrow_phase,
            &mut self.rb_set,
            &mut self.collider_set,
            &mut self.impulse_joints,
            &mut self.multibody_joints,
            &mut self.soft_bodies,
            &mut self.ccd,
            &(),
            &(),
        );
    }

    /// 自訂反彈方向：步進後偵測到反彈就把速度改向指定方向、大小保留。
    fn redirect_bounces(
        &mut self,
        handles: &[RigidBodyHandle],
        bounce_dirs: &[Option<Vector>],
        prev_vel: &[Option<Vector>],
        gravity: Vector,
    ) {
        // 這一步發生反彈＝速度沿重力方向的分量由順重力（掉落）轉為
        // 逆重力（彈起），或速度方向大幅反轉（撞牆等非重力方向的
        // 反彈）：把速度改向指定方向、大小保留（角速度不動）。
        // 注意不能用「沿反彈方向的分量由負轉正」偵測：反彈方向設
        // 水平（例如 +X）而掉落速度垂直時，沿方向分量前後都接近 0，
        // 永遠不觸發（CI bounce_dir 兩測試 x≈0／飛錯邊的根因）。
        // 反彈係數為 0 時逆重力分量只會歸零、不反轉，不會誤觸發；
        // 改向後重力再把物件拉下並再次反彈時會再次改向。
        let g_len = (gravity.x * gravity.x + gravity.y * gravity.y + gravity.z * gravity.z).sqrt();
        for (i, dir) in bounce_dirs.iter().enumerate() {
            let (Some(dir), Some(prev)) = (dir, prev_vel[i]) else {
                continue;
            };
            let rb = &mut self.rb_set[handles[i]];
            let v = rb.linvel();
            let prev_speed = (prev.x * prev.x + prev.y * prev.y + prev.z * prev.z).sqrt();
            let speed_now = (v.x * v.x + v.y * v.y + v.z * v.z).sqrt();
            let gravity_flip = if g_len > 1e-9 {
                let prev_along_g =
                    (prev.x * gravity.x + prev.y * gravity.y + prev.z * gravity.z) / g_len;
                let along_g = (v.x * gravity.x + v.y * gravity.y + v.z * gravity.z) / g_len;
                prev_along_g > 0.05 && along_g < -0.01
            } else {
                false
            };
            // 速度方向大幅反轉：新速度在舊速度方向上的分量明顯為負。
            let direction_flip = prev_speed > 0.05
                && speed_now > 0.01
                && (v.x * prev.x + v.y * prev.y + v.z * prev.z) / prev_speed < -0.2 * speed_now;
            if gravity_flip || direction_flip {
                rb.set_linvel(
                    Vector::new(dir.x * speed_now, dir.y * speed_now, dir.z * speed_now),
                    true,
                );
            }
        }
    }

    /// 碰撞喚醒：步進後檢查啟用中的接觸。碰撞後動態物件被動態／
    /// 運動學物件、或已被喚醒（或正在移動）的同類物件碰到時啟用
    /// 重力並疊加初始速度；只碰固定地面／牆不喚醒，靜置不醒來。
    /// 連鎖反應在下一步生效（本步新喚醒者下一步才算喚醒者）。
    /// 回傳本步新喚醒者（反彈方向在喚醒這一步生效，見 run）。
    fn wake_contacts(
        &mut self,
        bodies: &[PhysBody],
        handles: &[RigidBodyHandle],
        colliders: &[ColliderHandle],
        awake: &mut [bool],
    ) -> Vec<bool> {
        let mut wake_now = vec![false; bodies.len()];
        for pair in self.narrow_phase.contact_pairs() {
            if !pair.has_any_active_contact() {
                continue;
            }
            let (Some(i), Some(j)) = (
                colliders.iter().position(|c| *c == pair.collider1),
                colliders.iter().position(|c| *c == pair.collider2),
            ) else {
                continue;
            };
            for (me, other) in [(i, j), (j, i)] {
                if bodies[me].kind != PhysBodyKind::WakeOnHit || awake[me] {
                    continue;
                }
                let hit = match bodies[other].kind {
                    PhysBodyKind::Dynamic | PhysBodyKind::Kinematic => true,
                    PhysBodyKind::WakeOnHit => {
                        awake[other] || {
                            let v = self.rb_set[handles[other]].linvel();
                            v.x * v.x + v.y * v.y + v.z * v.z > 0.0001 // 10 mm/s
                        }
                    }
                    PhysBodyKind::Fixed => false,
                };
                if hit {
                    wake_now[me] = true;
                }
            }
        }
        for (i, wake) in wake_now.iter().enumerate() {
            if !wake {
                continue;
            }
            awake[i] = true;
            let b = &bodies[i];
            let rb = &mut self.rb_set[handles[i]];
            rb.set_gravity_scale(1.0, true);
            if b.linvel.iter().any(|v| *v != 0.0) {
                let v = rb.linvel() + vec_m(b.linvel);
                rb.set_linvel(v, true);
            }
            if b.angvel.iter().any(|v| *v != 0.0) {
                let w = rb.angvel()
                    + Vector::new(b.angvel[0], b.angvel[1], b.angvel[2]);
                rb.set_angvel(w, true);
            }
        }
        wake_now
    }

    /// 喚醒／撞地改向（0.39.1）：把速度改為反彈方向 × 反彈速度。
    /// 反彈速度為 0 時保留撞擊當下的速度大小（`impact_speed` m/s）、
    /// 只改方向。沒有反彈方向的物件不作用。角速度不動。
    /// 為什麼不等「真正反彈」：被推醒或反彈係數 0 撞地時速度不會
    /// 反轉，舊的 redirect_bounces 永遠不觸發，物件只會往下掉；
    /// 推擠速度又小、重力大，只改向不給速度也看不出反彈。
    fn apply_bounce_launch(
        &mut self,
        i: usize,
        bodies: &[PhysBody],
        handles: &[RigidBodyHandle],
        bounce_dirs: &[Option<Vector>],
        impact_speed: f64,
    ) {
        let Some(dir) = bounce_dirs[i] else {
            return;
        };
        let speed = if bodies[i].bounce_speed > 0.0 {
            bodies[i].bounce_speed * MM
        } else {
            impact_speed
        };
        self.rb_set[handles[i]].set_linvel(
            Vector::new(dir.x * speed, dir.y * speed, dir.z * speed),
            true,
        );
    }

    /// 本步新碰到地面的物件（上一步沒接觸、這一步接觸）。
    /// 只認新接觸：靜置／滾動中持續接觸不重複觸發，免得物件在
    /// 地面上被反覆發射。`was` 是上一步的地面接觸狀態，呼叫後更新。
    fn ground_hits(
        &self,
        colliders: &[ColliderHandle],
        ground: Option<ColliderHandle>,
        was: &mut [bool],
    ) -> Vec<bool> {
        let mut now = vec![false; colliders.len()];
        if let Some(ground) = ground {
            for pair in self.narrow_phase.contact_pairs() {
                if !pair.has_any_active_contact() {
                    continue;
                }
                let other = if pair.collider1 == ground {
                    pair.collider2
                } else if pair.collider2 == ground {
                    pair.collider1
                } else {
                    continue;
                };
                if let Some(i) = colliders.iter().position(|c| *c == other) {
                    now[i] = true;
                }
            }
        }
        let hits: Vec<bool> = now
            .iter()
            .zip(was.iter())
            .map(|(n, w)| *n && !*w)
            .collect();
        was.copy_from_slice(&now);
        hits
    }
}

/// 建好的場景與步進中的狀態；整段模擬與邊跑邊算（`live.rs`）共用。
struct Scene {
    world: SimWorld,
    handles: Vec<RigidBodyHandle>,
    colliders: Vec<ColliderHandle>,
    scales: Vec<DVec3>,
    bounce_dirs: Vec<Option<Vector>>,
    ground: Option<ColliderHandle>,
    /// 碰撞後動態物件是否已被喚醒。
    awake: Vec<bool>,
    /// 上一步是否接觸地面（撞地改向只認新接觸，見 ground_hits）。
    ground_contact: Vec<bool>,
}

impl Scene {
    fn build(bodies: &[PhysBody], joints: &[PhysJoint], ground_mm: Option<f64>) -> Result<Self, String> {
        let mut out = Self {
            world: SimWorld::new(),
            handles: Vec::with_capacity(bodies.len()),
            colliders: Vec::with_capacity(bodies.len()),
            scales: Vec::with_capacity(bodies.len()),
            bounce_dirs: normalized_bounce_dirs(bodies)?,
            ground: None,
            awake: vec![false; bodies.len()],
            ground_contact: vec![false; bodies.len()],
        };
        for (i, b) in bodies.iter().enumerate() {
            let (handle, collider, scale) = out.world.add_body(i, b)?;
            out.handles.push(handle);
            out.colliders.push(collider);
            out.scales.push(scale);
        }
        // 關節（建立順序照輸入，重跑一致）。
        for (ji, j) in joints.iter().enumerate() {
            out.world.add_joint(ji, j, bodies, &out.handles)?;
        }
        // 地面最後建立：不佔物件索引，取樣／報告只含使用者物件。
        out.ground = ground_mm.map(|z| out.world.add_ground(z));
        Ok(out)
    }

    /// 走一步。運動學物件的下一步姿態由呼叫端先給。
    fn tick(&mut self, bodies: &[PhysBody], gravity: Vector, params: &IntegrationParameters) {
        let Self { world, handles, colliders, bounce_dirs, ground, awake, ground_contact, .. } = self;
        // 自訂反彈方向：先記步進前速度，步進後比對沿方向分量的正負號。
        let prev_vel: Vec<Option<Vector>> = bounce_dirs
            .iter()
            .enumerate()
            .map(|(i, d)| d.map(|_| world.rb_set[handles[i]].linvel()))
            .collect();
        world.step(gravity, params);
        // 反彈方向在喚醒／撞地這一步生效（0.39.1）：喚醒者以目前
        // 速度大小為撞擊速度；撞地者要步進前有明顯向下速度才算
        // 撞地（靜置被地面頂起、滾動接觸不發射），撞擊速度用
        // 步進前速度。本步已喚醒者不重複觸發撞地改向。
        let woke_now = world.wake_contacts(bodies, handles, colliders, awake);
        for (i, woke) in woke_now.iter().enumerate() {
            if *woke {
                let v = world.rb_set[handles[i]].linvel();
                let impact = (v.x * v.x + v.y * v.y + v.z * v.z).sqrt();
                world.apply_bounce_launch(i, bodies, handles, bounce_dirs, impact);
            }
        }
        let hits = world.ground_hits(colliders, *ground, ground_contact);
        for (i, hit) in hits.iter().enumerate() {
            if *hit
                && !woke_now[i]
                && let Some(prev) = prev_vel[i]
                && prev.z < -0.05
            {
                let impact = (prev.x * prev.x + prev.y * prev.y + prev.z * prev.z).sqrt();
                world.apply_bounce_launch(i, bodies, handles, bounce_dirs, impact);
            }
        }
        world.redirect_bounces(handles, bounce_dirs, &prev_vel, gravity);
    }

    /// 固定步長步進＋取樣；取消時回已取樣的部分結果。
    fn run(
        &mut self,
        bodies: &[PhysBody],
        settings: &PhysSettings,
        steps: usize,
        sample_every: usize,
        ctl: Option<&Control>,
    ) -> (Vec<f64>, Vec<Vec<[f64; 16]>>, usize, bool) {
        let gravity = vec_m(settings.gravity_mm_s2);
        let params = IntegrationParameters {
            dt: settings.dt,
            ..Default::default()
        };
        if let Some(ctl) = ctl {
            ctl.total.store(steps, Ordering::Relaxed);
            ctl.done.store(0, Ordering::Relaxed);
        }
        let mut times = vec![0.0];
        let mut poses = vec![sample_poses(&self.world.rb_set, &self.handles, &self.scales)];
        let mut cancelled = false;
        let mut done_steps = 0usize;
        for step in 1..=steps {
            if ctl.is_some_and(|c| c.cancelled()) {
                cancelled = true;
                break;
            }
            let t_next = step as f64 * settings.dt;
            // 運動學物件：先給下一步姿態，引擎據此估速度並推擠動態物件。
            for (i, b) in bodies.iter().enumerate() {
                if b.kind == PhysBodyKind::Kinematic {
                    let pose = track_pose(&b.kinematic_track, t_next, &b.world);
                    self.world.rb_set[self.handles[i]].set_next_kinematic_position(pose);
                }
            }
            self.tick(bodies, gravity, &params);
            done_steps = step;
            if let Some(ctl) = ctl {
                ctl.done.store(step, Ordering::Relaxed);
            }
            if step % sample_every == 0 || step == steps {
                times.push(t_next);
                poses.push(sample_poses(&self.world.rb_set, &self.handles, &self.scales));
            }
        }
        (times, poses, done_steps, cancelled)
    }
}

fn apply_motor_hinge(mut builder: RevoluteJointBuilder, m: &PhysMotor) -> RevoluteJointBuilder {
    builder = match (m.target_pos, m.target_vel) {
        (Some(pos), Some(vel)) => builder.motor(pos, vel, m.stiffness, m.damping),
        (Some(pos), None) => builder.motor_position(pos, m.stiffness, m.damping),
        (None, Some(vel)) => builder.motor_velocity(vel, m.damping),
        (None, None) => builder,
    };
    if let Some(f) = m.max_force {
        builder = builder.motor_max_force(f);
    }
    builder
}

fn apply_motor_slide(mut builder: PrismaticJointBuilder, m: &PhysMotor) -> PrismaticJointBuilder {
    builder = match (m.target_pos, m.target_vel) {
        (Some(pos), Some(vel)) => builder.set_motor(pos, vel, m.stiffness, m.damping),
        (Some(pos), None) => builder.motor_position(pos, m.stiffness, m.damping),
        (None, Some(vel)) => builder.motor_velocity(vel, m.damping),
        (None, None) => builder,
    };
    if let Some(f) = m.max_force {
        builder = builder.motor_max_force(f);
    }
    builder
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ShapeMode;

    pub(super) fn cube(size: f64) -> MeshShape {
        let h = size / 2.0;
        let mut positions = Vec::new();
        for z in [-h, h] {
            for y in [-h, h] {
                for x in [-h, h] {
                    positions.push([x, y, z]);
                }
            }
        }
        let quads = [
            [0, 1, 3, 2],
            [4, 6, 7, 5],
            [0, 4, 5, 1],
            [2, 3, 7, 6],
            [0, 2, 6, 4],
            [1, 5, 7, 3],
        ];
        let mut indices = Vec::new();
        for q in quads {
            indices.push([q[0], q[1], q[2]]);
            indices.push([q[0], q[2], q[3]]);
        }
        MeshShape {
            positions,
            indices,
            mode: ShapeMode::Mesh,
        }
    }

    pub(super) fn translate(x: f64, y: f64, z: f64) -> [f64; 16] {
        DMat4::from_translation(DVec3::new(x, y, z)).to_cols_array()
    }

    pub(super) fn dynamic_cube(at: [f64; 16]) -> PhysBody {
        let mut b = PhysBody::new(cube(100.0), at, PhysBodyKind::Dynamic);
        b.density = Some(1000.0);
        b.volume_mm3 = Some(1_000_000.0);
        b
    }

    #[test]
    fn free_fall_lands_on_fixed_floor() {
        // 地板頂面 z=0（2000×2000×100 方塊中心 z=-50 用縮放矩陣表示不便，
        // 直接用大方塊網格：邊長 2000，中心 (0,0,-1000) 頂面 z=0）。
        let floor = PhysBody::new(
            cube(2000.0),
            translate(0.0, 0.0, -1000.0),
            PhysBodyKind::Fixed,
        );
        let ball = dynamic_cube(translate(0.0, 0.0, 500.0));
        let settings = PhysSettings {
            duration: 2.0,
            ..Default::default()
        };
        let r = simulate(&[floor, ball], &[], &settings, None).unwrap();
        let last = r.poses.last().unwrap()[1];
        // 邊長 100 方塊停在地板上：中心 z≈50。
        assert!((last[14] - 50.0).abs() < 5.0, "z={}", last[14]);
        assert_eq!(r.engine, ENGINE_VERSION);
    }

    #[test]
    fn missing_density_is_an_error() {
        let mut b = PhysBody::new(
            cube(100.0),
            translate(0.0, 0.0, 500.0),
            PhysBodyKind::Dynamic,
        );
        b.volume_mm3 = Some(1_000_000.0);
        let err = simulate(&[b], &[], &PhysSettings::default(), None).unwrap_err();
        assert!(err.contains("缺密度"), "{err}");
    }

    #[test]
    fn drawer_slides_under_gravity_and_stops_at_limit() {
        // 驗收例：斜放櫃體中的抽屜沿滑軌滑出並停於限位。
        // 滑軌軸沿 +X 並帶下坡分量由重力驅動：軸 (1,0,-0.2) 正規化，
        // 限位 0..0.4 m；抽屜應滑到限位附近停住。
        let drawer = dynamic_cube(translate(0.0, 0.0, 500.0));
        let joint = PhysJoint {
            kind: PhysJointKind::Slide,
            a: 0,
            b: None,
            anchor_mm: [0.0, 0.0, 500.0],
            axis: [1.0, 0.0, -0.2],
            limits: Some([0.0, 0.4]),
            motor: None,
            contacts_enabled: false,
        };
        let settings = PhysSettings {
            duration: 3.0,
            ..Default::default()
        };
        let r = simulate(&[drawer], &[joint], &settings, None).unwrap();
        let last = r.poses.last().unwrap()[0];
        let axis = DVec3::new(1.0, 0.0, -0.2).normalize();
        let moved = DVec3::new(last[12], last[13], last[14]) - DVec3::new(0.0, 0.0, 500.0);
        let along = moved.dot(axis);
        assert!((along - 400.0).abs() < 20.0, "along={along} pos={moved:?}");
        // 重跑一致（同機同設定）。
        let drawer2 = dynamic_cube(translate(0.0, 0.0, 500.0));
        let joint2 = PhysJoint {
            kind: PhysJointKind::Slide,
            a: 0,
            b: None,
            anchor_mm: [0.0, 0.0, 500.0],
            axis: [1.0, 0.0, -0.2],
            limits: Some([0.0, 0.4]),
            motor: None,
            contacts_enabled: false,
        };
        let r2 = simulate(&[drawer2], &[joint2], &settings, None).unwrap();
        assert_eq!(r.poses, r2.poses);
    }

    #[test]
    fn hinge_motor_rotates_to_target() {
        // 門繞 Z 軸鉸鏈，馬達目標 90°（π/2 rad），無重力。
        let mut door = dynamic_cube(translate(100.0, 0.0, 0.0));
        door.friction = 0.0;
        let joint = PhysJoint {
            kind: PhysJointKind::Hinge,
            a: 0,
            b: None,
            anchor_mm: [0.0, 0.0, 0.0],
            axis: [0.0, 0.0, 1.0],
            limits: Some([0.0, std::f64::consts::PI]),
            motor: Some(PhysMotor {
                target_pos: Some(std::f64::consts::FRAC_PI_2),
                target_vel: None,
                stiffness: 50.0,
                damping: 5.0,
                max_force: None,
            }),
            contacts_enabled: false,
        };
        let settings = PhysSettings {
            gravity_mm_s2: [0.0; 3],
            duration: 3.0,
            ..Default::default()
        };
        let r = simulate(&[door], &[joint], &settings, None).unwrap();
        let last = r.poses.last().unwrap()[0];
        // 中心應轉到 (0,100,0) 附近。
        assert!(
            last[12].abs() < 15.0 && (last[13] - 100.0).abs() < 15.0,
            "pos=({},{})",
            last[12],
            last[13]
        );
    }

    #[test]
    fn kinematic_body_pushes_dynamic() {
        // 運動學推板沿 +X 移動，把動態方塊推走。
        let mut pusher = PhysBody::new(
            cube(100.0),
            translate(-200.0, 0.0, 50.0),
            PhysBodyKind::Kinematic,
        );
        pusher.kinematic_track = vec![
            (0.0, translate(-200.0, 0.0, 50.0)),
            (1.0, translate(200.0, 0.0, 50.0)),
        ];
        let floor = PhysBody::new(
            cube(2000.0),
            translate(0.0, 0.0, -1000.0),
            PhysBodyKind::Fixed,
        );
        let block = dynamic_cube(translate(0.0, 0.0, 50.0));
        let settings = PhysSettings {
            duration: 1.5,
            ..Default::default()
        };
        let r = simulate(&[pusher, floor, block], &[], &settings, None).unwrap();
        let last = r.poses.last().unwrap()[2];
        assert!(last[12] > 150.0, "x={}", last[12]);
    }

    #[test]
    fn bounce_dir_redirects_velocity_on_bounce() {
        // 地板頂面 z=0；方塊自由落體撞地反彈。反彈方向設水平 +X 時，
        // 反彈那一步速度改向 +X（大小保留），之後明顯往 +X 飛；
        // 不設方向時沿接觸法線（+Z）反彈，x 幾乎不動。
        let run = |dir: Option<[f64; 3]>| {
            let mut floor = PhysBody::new(
                cube(2000.0),
                translate(0.0, 0.0, -1000.0),
                PhysBodyKind::Fixed,
            );
            floor.friction = 0.0;
            floor.restitution = 1.0;
            let mut ball = dynamic_cube(translate(0.0, 0.0, 500.0));
            ball.friction = 0.0;
            ball.restitution = 1.0;
            ball.bounce_dir = dir;
            let settings = PhysSettings {
                duration: 1.0,
                ..Default::default()
            };
            simulate(&[floor, ball], &[], &settings, None).unwrap()
        };
        let redirected = run(Some([1.0, 0.0, 0.0]));
        let last = redirected.poses.last().unwrap()[1];
        assert!(last[12] > 500.0, "應往 +X 飛，x={}", last[12]);
        let plain = run(None);
        let last = plain.poses.last().unwrap()[1];
        assert!(last[12].abs() < 5.0, "沿法線反彈 x 不動，x={}", last[12]);
        // 零向量方向明確報錯，不假裝模擬。
        let mut bad = dynamic_cube(translate(0.0, 0.0, 500.0));
        bad.bounce_dir = Some([0.0; 3]);
        let err = simulate(&[bad], &[], &PhysSettings::default(), None).unwrap_err();
        assert!(err.contains("反彈方向"), "{err}");
    }

    pub(super) fn wake_cube(at: [f64; 16]) -> PhysBody {
        let mut b = PhysBody::new(cube(100.0), at, PhysBodyKind::WakeOnHit);
        b.density = Some(1000.0);
        b.volume_mm3 = Some(1_000_000.0);
        b
    }

    fn floor() -> PhysBody {
        PhysBody::new(
            cube(2000.0),
            translate(0.0, 0.0, -1000.0),
            PhysBodyKind::Fixed,
        )
    }

    #[test]
    fn wake_on_hit_resting_on_floor_stays_asleep() {
        // 碰撞後動態靜置在固定地板上：不受重力、不醒來、不移動。
        let block = wake_cube(translate(0.0, 0.0, 50.0));
        let settings = PhysSettings {
            duration: 1.0,
            ..Default::default()
        };
        let r = simulate(&[floor(), block], &[], &settings, None).unwrap();
        let last = r.poses.last().unwrap()[1];
        assert!(!r.woke[1], "靜置不應醒來");
        assert!((last[14] - 50.0).abs() < 2.0, "z={}", last[14]);
        assert!(last[12].abs() < 2.0, "x={}", last[12]);
    }

    #[test]
    fn wake_on_hit_kinematic_pusher_wakes_and_pushes() {
        // 運動學推板碰到碰撞後動態方塊：喚醒後被推走並受重力貼地。
        let mut pusher = PhysBody::new(
            cube(100.0),
            translate(-200.0, 0.0, 50.0),
            PhysBodyKind::Kinematic,
        );
        pusher.kinematic_track = vec![
            (0.0, translate(-200.0, 0.0, 50.0)),
            (1.0, translate(200.0, 0.0, 50.0)),
        ];
        let block = wake_cube(translate(0.0, 0.0, 50.0));
        let settings = PhysSettings {
            duration: 1.5,
            ..Default::default()
        };
        let r = simulate(&[pusher, floor(), block], &[], &settings, None).unwrap();
        let last = r.poses.last().unwrap()[2];
        assert!(r.woke[2], "被推板碰到應醒來");
        assert!(last[12] > 150.0, "x={}", last[12]);
        assert!((last[14] - 50.0).abs() < 10.0, "z={}", last[14]);
    }

    #[test]
    fn wake_on_hit_chain_reaction() {
        // 推板 → 碰撞後動態 A → 碰撞後動態 B：連鎖喚醒。
        let mut pusher = PhysBody::new(
            cube(100.0),
            translate(-200.0, 0.0, 50.0),
            PhysBodyKind::Kinematic,
        );
        pusher.kinematic_track = vec![
            (0.0, translate(-200.0, 0.0, 50.0)),
            (1.0, translate(200.0, 0.0, 50.0)),
        ];
        let a = wake_cube(translate(0.0, 0.0, 50.0));
        let b = wake_cube(translate(150.0, 0.0, 50.0));
        let settings = PhysSettings {
            duration: 2.0,
            ..Default::default()
        };
        let r = simulate(&[pusher, floor(), a, b], &[], &settings, None).unwrap();
        let last = r.poses.last().unwrap()[3];
        assert!(r.woke[2] && r.woke[3], "連鎖喚醒 woke={:?}", r.woke);
        assert!(last[12] > 180.0, "B 應被撞開 x={}", last[12]);
    }

    #[test]
    fn ground_stops_falling_cube_at_configured_height() {
        // 地面頂面 z=0：邊長 100 方塊從 z=500 掉下停在中心 z≈50；
        // 地面高度 -200 時停在中心 z≈-150；不放地面則一直掉。
        let run = |ground: Option<f64>| {
            let ball = dynamic_cube(translate(0.0, 0.0, 500.0));
            let settings = PhysSettings {
                duration: 2.0,
                ground_height_mm: ground,
                ..Default::default()
            };
            simulate(&[ball], &[], &settings, None).unwrap()
        };
        let z = run(Some(0.0)).poses.last().unwrap()[0][14];
        assert!((z - 50.0).abs() < 5.0, "停在地面上 z={z}");
        let z = run(Some(-200.0)).poses.last().unwrap()[0][14];
        assert!((z + 150.0).abs() < 5.0, "停在高度 -200 地面 z={z}");
        let z = run(None).poses.last().unwrap()[0][14];
        assert!(z < -1000.0, "沒地面一直掉 z={z}");
    }

    #[test]
    fn wake_on_hit_resting_on_ground_stays_asleep() {
        // 碰撞後動態靜置在地面（非固定物件地板）上：不醒來、不移動。
        let block = wake_cube(translate(0.0, 0.0, 50.0));
        let settings = PhysSettings {
            duration: 1.0,
            ground_height_mm: Some(0.0),
            ..Default::default()
        };
        let r = simulate(&[block], &[], &settings, None).unwrap();
        let last = r.poses.last().unwrap()[0];
        assert!(!r.woke[0], "靜置在地面不應醒來");
        assert!((last[14] - 50.0).abs() < 2.0, "z={}", last[14]);
        assert!(last[12].abs() < 2.0, "x={}", last[12]);
    }

    #[test]
    fn bounce_dir_launches_on_wake_with_bounce_speed() {
        // 推板碰醒碰撞後動態方塊：喚醒那一步速度改為反彈方向 +X ×
        // 反彈速度 600 mm/s（不等真正反彈），明顯往 +X 離開且不
        // 掉到地面以下。無摩擦讓滑行距離只由反彈速度決定。
        let mut pusher = PhysBody::new(
            cube(100.0),
            translate(-200.0, 0.0, 50.0),
            PhysBodyKind::Kinematic,
        );
        pusher.kinematic_track = vec![
            (0.0, translate(-200.0, 0.0, 50.0)),
            (1.0, translate(200.0, 0.0, 50.0)),
        ];
        let mut block = wake_cube(translate(0.0, 0.0, 50.0));
        block.friction = 0.0;
        block.bounce_dir = Some([1.0, 0.0, 0.0]);
        let settings = PhysSettings {
            duration: 1.5,
            ground_height_mm: Some(0.0),
            ..Default::default()
        };
        let r = simulate(&[pusher, block], &[], &settings, None).unwrap();
        let last = r.poses.last().unwrap()[1];
        assert!(r.woke[1], "被推板碰到應醒來");
        assert!(last[12] > 400.0, "喚醒即沿 +X 以 600 mm/s 離開 x={}", last[12]);
        assert!(last[14] > 40.0, "不掉到地面以下 z={}", last[14]);
    }

    #[test]
    fn bounce_dir_launches_on_ground_hit() {
        // 動態方塊自由落體撞地（反彈係數 0）：撞地那一步沿反彈
        // 方向 (1,0,1) × 600 mm/s 彈出，往 +X 飛且不穿地面。
        let mut ball = dynamic_cube(translate(0.0, 0.0, 500.0));
        ball.friction = 0.0;
        ball.bounce_dir = Some([1.0, 0.0, 1.0]);
        let settings = PhysSettings {
            duration: 1.0,
            ground_height_mm: Some(0.0),
            ..Default::default()
        };
        let r = simulate(&[ball], &[], &settings, None).unwrap();
        let last = r.poses.last().unwrap()[0];
        assert!(last[12] > 200.0, "撞地沿反彈方向飛出 x={}", last[12]);
        assert!(last[14] > 40.0, "不穿地面 z={}", last[14]);
    }

    #[test]
    fn bounce_speed_zero_preserves_impact_speed() {
        // 反彈速度 0：撞地只改方向、保留撞擊速度大小（從 z=500
        // 掉下撞地速度約 2970 mm/s，遠大於預設 600），水平飛出
        // 距離明顯大於用預設速度的情況。
        let run = |speed: f64| {
            let mut ball = dynamic_cube(translate(0.0, 0.0, 500.0));
            ball.friction = 0.0;
            ball.bounce_dir = Some([1.0, 0.0, 0.0]);
            ball.bounce_speed = speed;
            let settings = PhysSettings {
                duration: 0.5,
                ground_height_mm: Some(0.0),
                ..Default::default()
            };
            simulate(&[ball], &[], &settings, None).unwrap()
        };
        let fast = run(0.0).poses.last().unwrap()[0][12];
        let slow = run(600.0).poses.last().unwrap()[0][12];
        assert!(fast > 400.0, "保留撞擊速度飛得遠 x={fast}");
        assert!(slow < 250.0, "預設 600 mm/s 飛得近 x={slow}");
    }

    #[test]
    fn cancel_returns_partial() {
        let ctl = Control::default();
        ctl.cancel.store(true, Ordering::Relaxed);
        let b = dynamic_cube(translate(0.0, 0.0, 500.0));
        let r = simulate(&[b], &[], &PhysSettings::default(), Some(&ctl)).unwrap();
        assert!(r.cancelled);
        assert_eq!(r.times.len(), 1);
    }
}
