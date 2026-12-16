//! 從文件層的碰撞輸入執行檢查：三角化（幾何核心）→ 碰撞形狀 → 搜尋。
//! 三角化與形狀都可快取，鍵含幾何、弦高、縮放與形狀策略。

use crate::mesh::MeshData;
use crate::shape::{self, BodyShape};
use crate::sweep::{self, SweepBody, rigid};
use crate::{BodyRef, CollideOpts, CollideReport, Control, LimitCode, Limitation};
use geom::anim::eval::{Evaluator, world_with};
use geom::anim::math::{self, IDENTITY, M4};
use geom::collide_plan::CollidePlan;
use kernel_api::GeometryKernel;
use std::collections::HashMap;
use std::sync::Arc;

/// 三角化與碰撞形狀快取（背景工作長期持有，同一模型重跑不必重建）。
#[derive(Default)]
pub struct ShapeCache {
    meshes: HashMap<String, Arc<MeshData>>,
    shapes: HashMap<String, Arc<BodyShape>>,
}

impl ShapeCache {
    pub fn clear(&mut self) {
        self.meshes.clear();
        self.shapes.clear();
    }

    fn mesh<K: GeometryKernel + ?Sized>(
        &mut self,
        kernel: &mut K,
        g: &geom::Geom,
        linear: f64,
    ) -> Result<Arc<MeshData>, String> {
        let key = format!("{}|{linear}", geom::geom_key(g));
        if let Some(m) = self.meshes.get(&key) {
            return Ok(m.clone());
        }
        let soup = kernel.export_stl(&[(IDENTITY, g.clone())], linear)?;
        let m = Arc::new(MeshData::from_soup(&soup));
        self.meshes.insert(key, m.clone());
        Ok(m)
    }

    fn shape(
        &mut self,
        mesh_key: &str,
        mesh: &MeshData,
        scale: [f64; 3],
        opts: &CollideOpts,
    ) -> Result<Arc<BodyShape>, String> {
        let key = format!(
            "{mesh_key}|{:.9}|{:.9}|{:.9}|{}",
            scale[0],
            scale[1],
            scale[2],
            opts.shape.name()
        );
        if let Some(s) = self.shapes.get(&key) {
            return Ok(s.clone());
        }
        let s = Arc::new(shape::build(mesh, scale, opts.shape)?);
        self.shapes.insert(key, s.clone());
        Ok(s)
    }
}

/// 段落的切點（各動作起訖）與長度。
fn clip_times(plan: &CollidePlan) -> (Vec<f64>, f64) {
    let Some(clip) = &plan.clip else {
        return (Vec::new(), 0.0);
    };
    let ev = Evaluator::new(&plan.scene, clip);
    let mut breaks = Vec::new();
    for (_, span) in ev.spans() {
        breaks.push(span.start);
        breaks.push(span.end);
    }
    (breaks, ev.duration)
}

/// 三角化後、搜尋前的中間結果：形狀都已建好，之後的搜尋不需要幾何核心，
/// 可以丟到別的執行緒跑。
pub struct Prepared {
    bodies: Vec<SweepBody>,
    limits: Vec<Limitation>,
    breaks: Vec<f64>,
    t0: f64,
    t1: f64,
}

fn poses_at(plan: &CollidePlan, ev: Option<&Evaluator>, t: f64) -> Vec<M4> {
    let local = ev.map(|e| e.eval(t).local).unwrap_or_default();
    plan.bodies
        .iter()
        .map(|b| {
            world_with(&plan.scene, &local, &b.target)
                .map(|w| math::mul(&w, &b.offset))
                .unwrap_or(b.offset)
        })
        .collect()
}

/// 第一步：用幾何核心三角化並建碰撞形狀（快取）。
pub fn prepare<K: GeometryKernel + ?Sized>(
    kernel: &mut K,
    plan: &CollidePlan,
    opts: &CollideOpts,
    ctl: &Control,
    cache: &mut ShapeCache,
) -> Result<Prepared, String> {
    let (breaks, duration) = clip_times(plan);
    let t0 = opts.t0.unwrap_or(0.0).clamp(0.0, duration);
    let t1 = opts.t1.unwrap_or(duration).clamp(t0, duration);
    let ev = plan.clip.as_ref().map(|c| Evaluator::new(&plan.scene, c));
    let start = poses_at(plan, ev.as_ref(), t0);
    let mut limits = Vec::new();
    let mut bodies = Vec::with_capacity(plan.bodies.len());
    for (k, b) in plan.bodies.iter().enumerate() {
        if ctl.cancelled() {
            break;
        }
        let r#ref = BodyRef {
            id: b.id.clone(),
            name: b.name.clone(),
        };
        let (_, scale, ortho) = rigid(&start[k]);
        let limit = |code: LimitCode, detail: String| Limitation {
            code,
            body: Some(r#ref.clone()),
            t0,
            t1,
            detail,
        };
        let g = &plan.meshes[b.mesh];
        let shape = if !ortho {
            limits.push(limit(LimitCode::NotRigid, String::new()));
            None
        } else {
            match cache.mesh(kernel, g, opts.linear) {
                Ok(m) if m.is_empty() => {
                    limits.push(limit(LimitCode::NoMesh, String::new()));
                    None
                }
                Ok(m) => {
                    if !m.closed && opts.shape == crate::ShapeMode::Mesh {
                        limits.push(limit(LimitCode::OpenMesh, String::new()));
                    }
                    let mk = format!("{}|{}", geom::geom_key(g), opts.linear);
                    match cache.shape(&mk, &m, scale, opts) {
                        Ok(s) => Some(s),
                        Err(e) => {
                            limits.push(limit(LimitCode::NoMesh, e));
                            None
                        }
                    }
                }
                Err(e) => {
                    limits.push(limit(LimitCode::NoMesh, e));
                    None
                }
            }
        };
        bodies.push(SweepBody {
            r#ref,
            shape,
            scale,
        });
    }
    Ok(Prepared {
        bodies,
        limits,
        breaks,
        t0,
        t1,
    })
}

/// 第二步：沿時間軸搜尋接觸，不需要幾何核心。
pub fn run_prepared(
    plan: &CollidePlan,
    prep: Prepared,
    opts: &CollideOpts,
    ctl: &Control,
) -> CollideReport {
    let ev = plan.clip.as_ref().map(|c| Evaluator::new(&plan.scene, c));
    let poses = |t: f64| poses_at(plan, ev.as_ref(), t);
    let mut rep = sweep::sweep(
        &prep.bodies,
        &poses,
        prep.t0,
        prep.t1,
        &prep.breaks,
        opts,
        ctl,
        prep.limits,
    );
    rep.clip_id = plan.clip.as_ref().map(|c| c.id.clone());
    rep
}

/// 執行動畫碰撞預覽（P1a）。沒有段落時只檢查靜止姿態的起始重疊與貼合。
pub fn check_motion<K: GeometryKernel + ?Sized>(
    kernel: &mut K,
    plan: &CollidePlan,
    opts: &CollideOpts,
    ctl: &Control,
    cache: &mut ShapeCache,
) -> Result<CollideReport, String> {
    let prep = prepare(kernel, plan, opts, ctl, cache)?;
    Ok(run_prepared(plan, prep, opts, ctl))
}
