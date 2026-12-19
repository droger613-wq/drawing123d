//! 孔型別（HoleFeature/SharedHole/目標/沉孔）與挖孔幾何輔助
//! （孔刀具矩陣、apply_holes/apply_shared_holes）。
use geom::{BoolOp, Geom, Operand, PrimKind, ProfileRef, SketchEntity, Vec2, Vec3};
use geom::sketch_constraints::SketchConstraint;
use glam::{DMat4, DVec3};
use serde::{Deserialize, Serialize};
use crate::{new_id, HoleSpec, ThreadCut, is_false, is_zero};

/// 單顆螺孔的深度選擇（打孔當下選，比照共用孔每次挖時選）：
/// `Through` 貫穿、`Blind(mm)` 盲孔深（自打孔面起算）。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HoleDepth {
    Through,
    Blind(f64),
}

impl HoleDepth {
    /// 換成刀具用的深度：`None` 貫穿、`Some(mm)` 盲孔。
    pub fn to_option(self) -> Option<f64> {
        match self {
            Self::Through => None,
            Self::Blind(d) => Some(d),
        }
    }

    pub(crate) fn is_valid(self) -> bool {
        match self {
            Self::Through => true,
            Self::Blind(d) => d.is_finite() && d > 0.0,
        }
    }
}

/// 孔特徵（V0.20 階段 4；V0.21.2 起一般實體也能打）：位置／方向是
/// 宿主局部座標（一般實體是實體局部、Instance 是原型局部），
/// `direction` 是打孔面的外法線；規格只引用共用 HoleSpec，不存孔徑
/// 等參數。因此孔只影響這一個宿主，改規格或批次換規格才會一次
/// 影響多顆孔。`depth_override` 是這顆孔自己的深度選擇（打孔當下
/// 選，預設帶規格值）：有值時以它為準、之後改規格深度不影響這顆；
/// `None`（舊檔的孔）用規格深度。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HoleFeature {
    pub id: String,
    pub position: Vec3,
    pub direction: Vec3,
    pub spec_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth_override: Option<HoleDepth>,
}

impl HoleFeature {
    /// 這顆孔實際切削的深度：自己的覆寫優先，沒有覆寫用規格深度。
    /// `None` 貫穿、`Some(mm)` 盲孔。
    pub fn effective_depth(&self, spec: &HoleSpec) -> Option<f64> {
        match self.depth_override {
            Some(d) => d.to_option(),
            None => spec.depth,
        }
    }
}

/// 共用孔定義（V0.21，草圖外型）：零件庫不預先有孔數據——先在實體上
/// 以草圖擠出差集挖好孔，選該實體按「共用孔」把差集擠出的草圖外型
/// 擷取進零件庫（或選一張草圖直接擷取）。庫裡存的是平面草圖外型
/// （圖元＋約束＋區域選取點＋拔模角），不是圓孔參數，所以圓／矩形／
/// 異形都行。原點基準：擷取時把圖元平移到區域選取點（擠出 profile 的
/// `point`；草圖擷取用圖元外框中心）為原點，`point` 因此固定 `[0, 0]`，
/// 應用時草圖原點對到點擊點。編輯草圖存回後，全部引用它的已挖洞
/// 依新外型重新挖（flatten 時現組刀具，見 `apply_shared_holes`）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SharedHole {
    pub id: String,
    pub name: String,
    pub entities: Vec<SketchEntity>,
    /// 草圖約束（擠出擷取時原約束已不在幾何裡，為空；草圖擷取／編輯後保留）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub constraints: Vec<SketchConstraint>,
    /// 區域選取點（擷取正規化後為原點 `[0, 0]`；編輯草圖不改它）。
    pub point: Vec2,
    /// 擠出拔模角（度）；擷取自差集擠出時沿用原值，草圖擷取為 0。
    #[serde(default, skip_serializing_if = "is_zero")]
    pub draft: f64,
}

impl SharedHole {
    /// 檢查定義內容；錯誤訊息是中文，session 直接回傳給使用者。
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("共用孔名稱不可空白".into());
        }
        if self.entities.is_empty() {
            return Err("共用孔草圖沒有圖元，無法挖洞".into());
        }
        if self.point.iter().any(|v| !v.is_finite())
            || !self.draft.is_finite()
            || self.draft.abs() >= 89.0
        {
            return Err("共用孔草圖外型不正確".into());
        }
        if !entities_finite(&self.entities) {
            return Err("共用孔草圖外型不正確".into());
        }
        Ok(())
    }
}

/// 圖元座標／尺寸是否都是有限數值（壞檔防呆）。
fn entities_finite(entities: &[SketchEntity]) -> bool {
    entities.iter().all(|e| match e {
        SketchEntity::Line { a, b, .. } => a.iter().chain(b).all(|v| v.is_finite()),
        SketchEntity::Circle { c, r, .. } => {
            c.iter().all(|v| v.is_finite()) && r.is_finite() && *r > 0.0
        }
        SketchEntity::Arc { c, r, a0, a1, .. } => {
            c.iter().all(|v| v.is_finite())
                && r.is_finite()
                && *r > 0.0
                && a0.is_finite()
                && a1.is_finite()
        }
        SketchEntity::Ellipse { c, rx, ry, rot, .. } => {
            c.iter().all(|v| v.is_finite())
                && rx.is_finite()
                && *rx > 0.0
                && ry.is_finite()
                && *ry > 0.0
                && rot.is_finite()
        }
        SketchEntity::Spline { pts, .. } => {
            pts.len() >= 2 && pts.iter().flatten().all(|v| v.is_finite())
        }
    })
}

/// 把圖元整體平移 `d`（擷取正規化：區域選取點移到原點）。
pub(crate) fn translate_entities(entities: &mut [SketchEntity], d: Vec2) {
    fn mv(p: &mut Vec2, d: Vec2) {
        p[0] += d[0];
        p[1] += d[1];
    }
    for e in entities {
        match e {
            SketchEntity::Line { a, b, .. } => {
                mv(a, d);
                mv(b, d);
            }
            SketchEntity::Circle { c, .. }
            | SketchEntity::Arc { c, .. }
            | SketchEntity::Ellipse { c, .. } => mv(c, d),
            SketchEntity::Spline { pts, .. } => {
                for p in pts {
                    mv(p, d);
                }
            }
        }
    }
}

/// 圖元外框中心（草圖擷取的原點基準）；算不出來回 `None`。
pub(crate) fn entities_bbox_center(entities: &[SketchEntity]) -> Option<Vec2> {
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    let mut grow = |p: Vec2| {
        for i in 0..2 {
            lo[i] = lo[i].min(p[i]);
            hi[i] = hi[i].max(p[i]);
        }
    };
    for e in entities {
        match e {
            SketchEntity::Line { a, b, .. } => {
                grow(*a);
                grow(*b);
            }
            SketchEntity::Circle { c, r, .. } | SketchEntity::Arc { c, r, .. } => {
                grow([c[0] - r, c[1] - r]);
                grow([c[0] + r, c[1] + r]);
            }
            SketchEntity::Ellipse { c, rx, ry, .. } => {
                let r = rx.max(*ry);
                grow([c[0] - r, c[1] - r]);
                grow([c[0] + r, c[1] + r]);
            }
            SketchEntity::Spline { pts, .. } => {
                for p in pts {
                    grow(*p);
                }
            }
        }
    }
    if lo.iter().chain(&hi).all(|v| v.is_finite()) {
        Some([(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0])
    } else {
        None
    }
}

/// 圖元外框半寬／半高的較大者（刀具 margin 縮放用）；算不出來回 `None`。
fn entities_bbox_half_extent(entities: &[SketchEntity]) -> Option<f64> {
    let center = entities_bbox_center(entities)?;
    let mut extent = 0.0f64;
    for e in entities {
        let (c, r) = match e {
            SketchEntity::Line { a, b, .. } => {
                extent = extent
                    .max((a[0] - center[0]).abs())
                    .max((a[1] - center[1]).abs());
                extent = extent
                    .max((b[0] - center[0]).abs())
                    .max((b[1] - center[1]).abs());
                continue;
            }
            SketchEntity::Circle { c, r, .. } | SketchEntity::Arc { c, r, .. } => (*c, *r),
            SketchEntity::Ellipse { c, rx, ry, .. } => (*c, rx.max(*ry)),
            SketchEntity::Spline { pts, .. } => {
                for p in pts {
                    extent = extent
                        .max((p[0] - center[0]).abs())
                        .max((p[1] - center[1]).abs());
                }
                continue;
            }
        };
        extent = extent
            .max((c[0] - center[0]).abs() + r)
            .max((c[1] - center[1]).abs() + r);
    }
    Some(extent)
}

/// 共用孔的已挖洞（V0.21）：記來源共用孔 id＋位置／方向／面內基準／
/// 深度模式，編輯定義後依此重新挖。位置／方向是宿主局部座標
/// （一般實體是實體局部、Instance 是原型局部，與 `HoleFeature` 一致）；
/// `position` 是打孔面上的點（擷取的原孔是擠出起點平面上的區域點，
/// 可能在表面外側 embed 距離處，深度以此起算、孔底位置不變）；
/// `direction` 是打孔面外法線，`x_dir` 是草圖 +X 在宿主局部座標的
/// 方向（面內旋轉基準，存入時正交化）；`depth=None` 貫穿、
/// `Some(mm)` 盲孔深（自 `position` 起算，每次挖時選，不存進定義）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SharedHoleFeature {
    pub id: String,
    pub shared_id: String,
    pub position: Vec3,
    pub direction: Vec3,
    pub x_dir: Vec3,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<f64>,
}

/// 共用孔已挖洞的宿主：一般實體、Instance 節點、或組裝內實例。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SharedHoleTarget {
    Solid(String),
    Instance {
        assembly_id: Option<String>,
        instance_id: String,
    },
}

/// 螺紋孔的宿主（V0.21.2）：一般實體、Instance 節點、或組裝內實例，
/// 與 `SharedHoleTarget` 同形狀。舊的 `(assembly_id, instance_id)`
/// 簽名保留為 Instance 宿主的包裝（見 `Doc::holes_for` 等）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HoleTarget {
    Solid(String),
    Instance {
        assembly_id: Option<String>,
        instance_id: String,
    },
}

impl HoleTarget {
    /// 舊簽名的 `(assembly_id, instance_id)` 換成 Instance 宿主。
    pub(crate) fn instance(assembly_id: Option<&str>, instance_id: &str) -> Self {
        Self::Instance {
            assembly_id: assembly_id.map(str::to_owned),
            instance_id: instance_id.to_owned(),
        }
    }
}

/// 沉孔／埋頭：`conical=false` 是平底沉孔（counterbore），
/// `true` 是錐形埋頭（countersink）；直徑是表面開口直徑。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct HoleCountersink {
    pub diameter: f64,
    pub depth: f64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub conical: bool,
}


/// 孔座標套一個矩陣（編輯零件存回：實體世界擺放烘進幾何時，
/// 孔跟著換到原型座標）。位置套完整矩陣、方向套線性部分後
/// 正規化；盲孔深度沿孔軸的縮放倍率調整（等比縮放時精確，
/// 非等比時以孔軸方向的倍率近似）。
pub(crate) fn transform_hole(hole: &HoleFeature, m: DMat4) -> HoleFeature {
    if m == DMat4::IDENTITY {
        return hole.clone();
    }
    let dir = m.transform_vector3(DVec3::from_array(hole.direction));
    let scale = dir.length();
    HoleFeature {
        position: m
            .transform_point3(DVec3::from_array(hole.position))
            .to_array(),
        direction: dir.normalize_or_zero().to_array(),
        depth_override: hole.depth_override.map(|d| match d {
            HoleDepth::Through => HoleDepth::Through,
            HoleDepth::Blind(v) => HoleDepth::Blind(v * scale),
        }),
        ..hole.clone()
    }
}

/// 共用孔已挖洞座標套一個矩陣（比照 `transform_hole`，面內
/// 基準 `x_dir` 一併套並正交化回打孔面內）。
pub(crate) fn transform_shared_hole(hole: &SharedHoleFeature, m: DMat4) -> SharedHoleFeature {
    if m == DMat4::IDENTITY {
        return hole.clone();
    }
    let dir = m.transform_vector3(DVec3::from_array(hole.direction));
    let scale = dir.length();
    let direction = dir.normalize_or_zero();
    let x = m.transform_vector3(DVec3::from_array(hole.x_dir));
    let x_dir = (x - direction * x.dot(direction)).normalize_or_zero();
    SharedHoleFeature {
        position: m
            .transform_point3(DVec3::from_array(hole.position))
            .to_array(),
        direction: direction.to_array(),
        x_dir: if x_dir.length_squared() > 1e-18 {
            x_dir.to_array()
        } else {
            hole.x_dir
        },
        depth: hole.depth.map(|v| v * scale),
        ..hole.clone()
    }
}

/// 複製螺紋孔並換新 id（模板→Instance、實體→模板時用，
/// 避免與來源的孔 id 重複）。
pub(crate) fn clone_holes_fresh(holes: &[HoleFeature]) -> Vec<HoleFeature> {
    holes
        .iter()
        .map(|h| HoleFeature {
            id: new_id("hole"),
            ..h.clone()
        })
        .collect()
}

/// 複製共用孔已挖洞並換新 id（模板→Instance、實體→模板時用，
/// 避免與來源的洞 id 重複）。
pub(crate) fn clone_shared_holes_fresh(holes: &[SharedHoleFeature]) -> Vec<SharedHoleFeature> {
    holes
        .iter()
        .map(|h| SharedHoleFeature {
            id: new_id("shole"),
            ..h.clone()
        })
        .collect()
}


/// 孔刀具的擺放矩陣：圓柱／圓錐的局部 +Z 沿打孔方向（外法線的反向），
/// 原點在表面外側 `margin` 處，避免刀具端面與零件表面共面造成布林不穩。
fn hole_cutter_matrix(position: Vec3, outward: DVec3, margin: f64) -> [f64; 16] {
    let z = -outward;
    let helper = if z.x.abs() <= z.y.abs() && z.x.abs() <= z.z.abs() {
        DVec3::X
    } else if z.y.abs() <= z.z.abs() {
        DVec3::Y
    } else {
        DVec3::Z
    };
    let x = helper.cross(z).normalize();
    let y = z.cross(x);
    let origin = DVec3::from_array(position) + outward * margin;
    DMat4::from_cols(
        x.extend(0.0),
        y.extend(0.0),
        z.extend(0.0),
        origin.extend(1.0),
    )
    .to_cols_array()
}

/// 幾何的近似外框（宿主局部座標）：貫穿螺孔估宿主厚度用，只需
/// 保守（可高估、不可低估太多）。STEP 匯入／網格沒有參數可算，
/// 回 `None`（牙型退回切滿上限圈數）。
fn geom_bounds(g: &Geom) -> Option<(DVec3, DVec3)> {
    fn grow(acc: &mut Option<(DVec3, DVec3)>, p: DVec3) {
        if !p.is_finite() {
            return;
        }
        *acc = Some(match *acc {
            None => (p, p),
            Some((lo, hi)) => (lo.min(p), hi.max(p)),
        });
    }
    fn expand(b: (DVec3, DVec3), e: DVec3) -> (DVec3, DVec3) {
        (b.0 - e, b.1 + e)
    }
    match g {
        Geom::Prim { kind, params } => {
            let defs = kind.default_params();
            let get = |k: &str| {
                params
                    .get(k)
                    .or_else(|| defs.get(k))
                    .copied()
                    .unwrap_or(0.0)
            };
            let (lo, hi) = match kind {
                PrimKind::Box | PrimKind::Wedge => (
                    DVec3::new(-get("w") / 2.0, -get("d") / 2.0, 0.0),
                    DVec3::new(get("w") / 2.0, get("d") / 2.0, get("h")),
                ),
                PrimKind::Sphere | PrimKind::Hemisphere => {
                    let r = get("r");
                    (DVec3::new(-r, -r, 0.0), DVec3::new(r, r, 2.0 * r))
                }
                PrimKind::Cylinder | PrimKind::Prism | PrimKind::Pyramid => {
                    let r = get("r");
                    (DVec3::new(-r, -r, 0.0), DVec3::new(r, r, get("h")))
                }
                PrimKind::Cone => {
                    let r = get("r1").max(get("r2"));
                    (DVec3::new(-r, -r, 0.0), DVec3::new(r, r, get("h")))
                }
                PrimKind::Torus => {
                    let r = get("R") + get("r");
                    (DVec3::new(-r, -r, 0.0), DVec3::new(r, r, 2.0 * get("r")))
                }
                PrimKind::Thread => {
                    let r = get("d") / 2.0;
                    (DVec3::new(-r, -r, 0.0), DVec3::new(r, r, get("h")))
                }
            };
            (lo.is_finite() && hi.is_finite()).then_some((lo, hi))
        }
        Geom::Bool { groups, .. } => {
            let mut acc = None;
            for op in groups.iter().flatten() {
                let b = geom_bounds(&op.geom)?;
                let m = DMat4::from_cols_array(&op.m);
                for x in [b.0.x, b.1.x] {
                    for y in [b.0.y, b.1.y] {
                        for z in [b.0.z, b.1.z] {
                            grow(&mut acc, m.transform_point3(DVec3::new(x, y, z)));
                        }
                    }
                }
            }
            acc
        }
        Geom::Extrude {
            profile,
            dist,
            draft,
        } => {
            let c = entities_bbox_center(&profile.entities)?;
            let e = entities_bbox_half_extent(&profile.entities)? + draft.abs() * dist.abs();
            Some((
                DVec3::new(c[0] - e, c[1] - e, dist.min(0.0)),
                DVec3::new(c[0] + e, c[1] + e, dist.max(0.0)),
            ))
        }
        Geom::Revolve { profile, axis, .. } => {
            let c = entities_bbox_center(&profile.entities)?;
            let e = entities_bbox_half_extent(&profile.entities)?;
            let center = DVec3::new(c[0], c[1], 0.0);
            let r = (center - DVec3::from_array(axis.p)).length() + e;
            let p = DVec3::from_array(axis.p);
            Some((p - DVec3::splat(r), p + DVec3::splat(r)))
        }
        Geom::FaceExtrude { base, dist, .. } => {
            geom_bounds(base).map(|b| expand(b, DVec3::splat(dist.abs())))
        }
        Geom::Fillet { base, .. } | Geom::Chamfer { base, .. } | Geom::Shell { base, .. } => {
            geom_bounds(base)
        }
        Geom::EdgeTweak { base, delta, .. } => {
            geom_bounds(base).map(|b| expand(b, DVec3::from_array(*delta).abs()))
        }
        Geom::TextExtrude {
            contours,
            dist,
            embed,
            ..
        } => {
            let mut acc = None;
            for p in contours.iter().flatten() {
                grow(
                    &mut acc,
                    DVec3::new(p[0], p[1], embed.map_or(0.0, |e| -e.abs())),
                );
                grow(&mut acc, DVec3::new(p[0], p[1], *dist));
            }
            acc
        }
        Geom::Nurbs { surface, .. } => {
            let mut acc = None;
            for p in &surface.points {
                grow(&mut acc, DVec3::from_array(*p));
            }
            acc
        }
        Geom::Imported { .. } | Geom::Mesh { .. } => None,
    }
}

/// 貫穿孔需要的牙型長度估計：打孔面沿鑽入方向到宿主外框遠側的
/// 距離（外框高估時牙型多切一點、差集自然只切到重疊部分）。
/// 估不出來回 `None`。
fn through_thread_depth(base: &Geom, position: Vec3, outward: DVec3) -> Option<f64> {
    let (lo, hi) = geom_bounds(base)?;
    let pos = DVec3::from_array(position);
    let into = -outward;
    let mut need = 0.0f64;
    for x in [lo.x, hi.x] {
        for y in [lo.y, hi.y] {
            for z in [lo.z, hi.z] {
                need = need.max((DVec3::new(x, y, z) - pos).dot(into));
            }
        }
    }
    (need.is_finite() && need > 0.0).then_some(need)
}

// 孔不烘進存檔幾何：攤平顯示/運算時才即時挖，改規格或移孔位
// 不必重建實體；刀具形狀由 HoleSpec 推導（見 thread.rs）。
/// 把宿主的螺孔套到基礎幾何上：`Geom::Bool(Cut, [[base], [刀具…]])`。
/// 刀具參數與矩陣都進 `geom_key`，所以改規格、換規格、移動孔都會讓
/// 網格快取正確失效；沒有孔的 Instance 維持原本共用 proto 的 Imported 幾何。
/// 引用不存在或內容不正確的規格（壞檔）略過該孔，不讓實例消失。
pub(crate) fn apply_holes(base: Geom, holes: &[HoleFeature], specs: &[HoleSpec]) -> Geom {
    if holes.is_empty() {
        return base;
    }
    let mut cutters = Vec::new();
    for hole in holes {
        let Some(spec) = specs.iter().find(|s| s.id == hole.spec_id) else {
            continue;
        };
        if spec.validate().is_err()
            || hole.position.iter().any(|v| !v.is_finite())
            || hole.depth_override.is_some_and(|d| !d.is_valid())
        {
            continue;
        }
        let outward = DVec3::from_array(hole.direction);
        if outward.to_array().iter().any(|v| !v.is_finite()) || outward.length_squared() <= 1e-18 {
            continue;
        }
        let outward = outward.normalize();
        let margin = (spec.diameter * 0.1).clamp(0.1, 2.0);
        let m = hole_cutter_matrix(hole.position, outward, margin);
        // 貫穿孔用足夠長的刀具；盲孔深自打孔面起算（再加表面外 margin）。
        // 深度以這顆孔的覆寫優先，沒有覆寫用規格深度（舊檔的孔）
        let depth = hole.effective_depth(spec);
        let length = margin + depth.unwrap_or(10_000.0);
        let tap_cylinder = |h: f64| Operand {
            geom: Geom::Prim {
                kind: PrimKind::Cylinder,
                params: [("r".into(), spec.diameter / 2.0), ("h".into(), h)].into(),
            },
            m,
        };
        match spec.thread_profile() {
            // 真牙型刀具：Thread prim 的 profile=2/3 是內螺紋牙溝
            // 刀具（底孔圓柱＋螺旋三角／梯形牙溝，見 cadrum
            // d123.cpp），d=公稱徑、clearance=(公稱徑−底孔徑)/2
            // 即牙高，hand=-1 左旋（螺旋方向反轉）。導角不適用
            // 螺孔（入口倒角走沉孔／埋頭），leadIn 固定 0。
            // 實際切削圈數 = min(需要圈數, 上限)：上限是規格自訂
            // 值，或自動＝建議圈數（需要牙長÷螺距進位），需要
            // 長度未知（貫穿估不出宿主厚度，STEP 匯入等）才退回
            // FALLBACK_THREAD_TURNS。貫穿先估宿主厚度只切需要的
            // 牙長：薄宿主切滿固定上限是螺孔顯示慢的主因之一。
            // 超過上限的其餘孔壁由底孔圓柱刀具補切。
            Some(ThreadCut {
                nominal_diameter: nominal,
                pitch,
                profile,
                left_hand,
            }) => {
                let needed = match depth {
                    Some(d) => Some(d),
                    None => through_thread_depth(&base, hole.position, outward),
                };
                let cap = spec.effective_max_turns(needed, pitch) * pitch;
                let want = match needed {
                    Some(need) if depth.is_none() => need + pitch,
                    Some(need) => need,
                    None => cap,
                };
                let thread_len = margin + want.min(cap);
                cutters.push(Operand {
                    geom: Geom::Prim {
                        kind: PrimKind::Thread,
                        params: [
                            ("d".into(), nominal),
                            ("pitch".into(), pitch),
                            ("h".into(), thread_len),
                            ("clearance".into(), (nominal - spec.diameter) / 2.0),
                            ("profile".into(), profile.internal_param()),
                            ("hand".into(), if left_hand { -1.0 } else { 1.0 }),
                            ("leadIn".into(), 0.0),
                        ]
                        .into(),
                    },
                    m,
                });
                if want > cap || depth.is_none() {
                    // 貫穿一律補底孔圓柱確保打通（牙型估長可能略短）；
                    // 超深盲孔補切到孔底
                    cutters.push(tap_cylinder(length));
                }
            }
            // 退回底孔：螺距未知（舊檔遷移）或參數不合，見 thread_profile
            None => cutters.push(tap_cylinder(length)),
        }
        if let Some(cs) = spec.countersink {
            let cs_length = margin + cs.depth;
            let geom = if cs.conical {
                // 錐形埋頭：表面處半徑 = cs.diameter/2、深處收斂到孔半徑；
                // 刀具起點在表面外 margin，底半徑依斜率外推。
                let slope = (cs.diameter - spec.diameter) / (2.0 * cs.depth);
                Geom::Prim {
                    kind: PrimKind::Cone,
                    params: [
                        ("r1".into(), cs.diameter / 2.0 + slope * margin),
                        ("r2".into(), spec.diameter / 2.0),
                        ("h".into(), cs_length),
                    ]
                    .into(),
                }
            } else {
                Geom::Prim {
                    kind: PrimKind::Cylinder,
                    params: [("r".into(), cs.diameter / 2.0), ("h".into(), cs_length)].into(),
                }
            };
            cutters.push(Operand { geom, m });
        }
    }
    if cutters.is_empty() {
        return base;
    }
    Geom::Bool {
        op: BoolOp::Cut,
        groups: vec![
            vec![Operand {
                geom: base,
                m: DMat4::IDENTITY.to_cols_array(),
            }],
            cutters,
        ],
    }
}

/// 把共用孔已挖洞套到基礎幾何上：每洞一支草圖擠出刀具，
/// `Geom::Bool(Cut, [[base], [刀具…]])`。刀具 profile（定義圖元）與
/// 擺放矩陣都進 `geom_key`，所以編輯定義、改深度、移動洞都會讓網格
/// 快取正確失效，全部已挖洞一起重挖。刀具起點在打孔面外側 `margin`
/// 處避免共面布林不穩；盲孔深自 `position` 起算（刀具長度加 margin），
/// 貫穿用足夠長的刀具。引用不存在或內容不正確的定義（壞檔）略過該洞，
/// 不讓宿主消失；外型超出實體時差集自然只切到重疊部分。
pub(crate) fn apply_shared_holes(base: Geom, holes: &[SharedHoleFeature], defs: &[SharedHole]) -> Geom {
    if holes.is_empty() {
        return base;
    }
    let mut cutters = Vec::new();
    for hole in holes {
        let Some(def) = defs.iter().find(|d| d.id == hole.shared_id) else {
            continue;
        };
        if def.validate().is_err()
            || hole.position.iter().any(|v| !v.is_finite())
            || hole.depth.is_some_and(|d| !d.is_finite() || d <= 0.0)
        {
            continue;
        }
        let outward = DVec3::from_array(hole.direction);
        let x_in = DVec3::from_array(hole.x_dir);
        if !outward.is_finite() || outward.length_squared() <= 1e-18 || !x_in.is_finite() {
            continue;
        }
        let z = outward.normalize();
        let mut x = (x_in - z * x_in.dot(z)).normalize_or_zero();
        if x.length_squared() <= 1e-18 {
            let helper = if z.x.abs() <= z.y.abs() && z.x.abs() <= z.z.abs() {
                DVec3::X
            } else if z.y.abs() <= z.z.abs() {
                DVec3::Y
            } else {
                DVec3::Z
            };
            x = helper.cross(z).normalize();
        }
        let y = z.cross(x);
        // margin 依外型大小縮放（比照擠出 embed 的量級，避免蓋皮）：
        // 外框半寬／半高取大者（矩形 8×4 → 4 → margin 0.4）
        let size = entities_bbox_half_extent(&def.entities).unwrap_or(1.0);
        let margin = (size * 0.1).clamp(0.1, 2.0);
        let origin = DVec3::from_array(hole.position) + z * margin;
        let m = DMat4::from_cols(
            x.extend(0.0),
            y.extend(0.0),
            z.extend(0.0),
            origin.extend(1.0),
        )
        .to_cols_array();
        let length = margin + hole.depth.unwrap_or(10_000.0);
        cutters.push(Operand {
            geom: Geom::Extrude {
                profile: ProfileRef {
                    entities: def.entities.clone(),
                    point: def.point,
                },
                dist: -length,
                draft: def.draft,
            },
            m,
        });
    }
    if cutters.is_empty() {
        return base;
    }
    Geom::Bool {
        op: BoolOp::Cut,
        groups: vec![
            vec![Operand {
                geom: base,
                m: DMat4::IDENTITY.to_cols_array(),
            }],
            cutters,
        ],
    }
}
