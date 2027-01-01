//! 3D 永久標註的資料型別與測量／引線幾何（檔案格式與行為對齊 V16 `measureMath.ts`、`measureLayer.ts`）。
//! 標註座標是世界座標的固定值，不會跟著物體移動。

use geom::{LengthUnit, Vec3};
use glam::DVec3;
use serde::{Deserialize, Serialize};

/// 距離標註的尺寸線離量測點的距離（mm）。
pub const DIM_OFFSET: f64 = 6.0;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum AnnotationKind {
    Dim {
        a: Vec3,
        b: Vec3,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        offset: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },
    Radius {
        center: Vec3,
        rim: Vec3,
        #[serde(rename = "labelPos")]
        label_pos: Vec3,
        radius: f64,
        #[serde(default)]
        diameter: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        normal: Option<Vec3>,
    },
    Angle {
        vertex: Vec3,
        arm1: Vec3,
        arm2: Vec3,
        #[serde(rename = "arcRadius")]
        arc_radius: f64,
    },
    Note {
        p: Vec3,
        offset: Vec3,
        text: String,
    },
    /// 輔助線：通過 `p`、方向 `dir`（單位長），沒有盡頭。
    Construct {
        p: Vec3,
        dir: Vec3,
    },
    /// 不認得的內容原樣保留，存檔時寫回。
    #[serde(untagged)]
    Other(serde_json::Value),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Annotation {
    #[serde(default)]
    pub id: String,
    #[serde(flatten)]
    pub kind: AnnotationKind,
}

/// 標註在 3D 畫面上要畫的東西。
#[derive(Clone, Debug)]
pub struct Shape {
    pub segments: Vec<[Vec3; 2]>,
    pub dot: Option<Vec3>,
    pub label: Vec3,
    pub text: String,
}

fn v(p: Vec3) -> DVec3 {
    DVec3::from_array(p)
}

fn a(p: DVec3) -> Vec3 {
    p.to_array()
}

fn trimmed(s: String) -> String {
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.') } else { &s };
    if s == "-0" { "0".into() } else { s.to_owned() }
}

/// 長度顯示文字（mm，最多兩位小數）。新程式請用 `LengthUnit::format_mm`。
pub fn fmt_mm(x: f64) -> String {
    LengthUnit::Mm.format_mm(x)
}

/// 角度顯示文字（最多一位小數）。
pub fn fmt_deg(x: f64) -> String {
    trimmed(format!("{x:.1}"))
}

pub fn distance(p: Vec3, q: Vec3) -> f64 {
    v(p).distance(v(q))
}

/// 兩方向向量的夾角（度，0～180）；任一長度為零回傳 0。
pub fn angle_between_deg(n1: Vec3, n2: Vec3) -> f64 {
    match (v(n1).try_normalize(), v(n2).try_normalize()) {
        (Some(x), Some(y)) => x.dot(y).clamp(-1.0, 1.0).acos().to_degrees(),
        _ => 0.0,
    }
}

/// 頂點與兩邊上各一點形成的夾角（度）。
pub fn angle_3pt_deg(vertex: Vec3, arm1: Vec3, arm2: Vec3) -> f64 {
    angle_between_deg(a(v(arm1) - v(vertex)), a(v(arm2) - v(vertex)))
}

/// 距離標註的尺寸線兩端與中點：優先朝 +Z 抬起，量測線接近垂直時改朝 +X。
pub fn dim_geometry(from: Vec3, to: Vec3, offset: f64) -> (Vec3, Vec3, Vec3) {
    let (p, q) = (v(from), v(to));
    let Some(u) = (q - p).try_normalize() else {
        let top = a(p + DVec3::Z * offset);
        return (top, top, top);
    };
    let reference = if u.z.abs() < 0.9 { DVec3::Z } else { DVec3::X };
    let lift = (reference - u * reference.dot(u)).normalize_or(DVec3::X) * offset;
    (a(p + lift), a(q + lift), a((p + q) * 0.5 + lift))
}

fn any_perpendicular(n: DVec3) -> DVec3 {
    let reference = if n.x.abs() < 0.9 { DVec3::X } else { DVec3::Y };
    (reference - n * reference.dot(n)).normalize_or(DVec3::X)
}

/// 半徑／直徑引線：游標投影到圓所在平面後決定圓周點與文字位置。
pub fn radial_pull(center: Vec3, radius: f64, cursor: Vec3, normal: Option<Vec3>) -> (Vec3, Vec3) {
    let c = v(center);
    let n = normal.and_then(|n| v(n).try_normalize());
    let mut p = v(cursor);
    if let Some(n) = n {
        p -= n * (p - c).dot(n);
    }
    let len = (p - c).length();
    let u = (p - c).try_normalize().unwrap_or_else(|| n.map_or(DVec3::X, any_perpendicular));
    // 游標太靠近圓心時，把文字放到圓外
    let label = if len < radius * 0.25 { c + u * (radius + (radius * 0.35).max(8.0)) } else { p };
    (a(c + u * radius), a(label))
}

fn radial_segments(center: DVec3, rim: DVec3, label: DVec3, normal: Option<Vec3>, diameter: bool) -> Vec<[Vec3; 2]> {
    let r = (rim - center).length().max(1e-9);
    let u = (rim - center) / r;
    let n = normal.and_then(|n| v(n).try_normalize()).unwrap_or(if u.z.abs() < 0.9 { DVec3::Z } else { DVec3::X });
    let t = n.cross(u).try_normalize().unwrap_or_else(|| any_perpendicular(u));
    let len = (r * 0.14).clamp(1.2, 4.0);
    let wid = len * 0.42;
    let mut out = Vec::new();
    let arrow = |out: &mut Vec<[Vec3; 2]>, tip: DVec3, back: DVec3| {
        for side in [wid, -wid] {
            out.push([a(tip), a(tip + back * len + t * side)]);
        }
    };
    if diameter {
        let opposite = center - u * r;
        out.push([a(opposite), a(rim)]);
        out.push([a(rim), a(label)]);
        arrow(&mut out, rim, -u);
        arrow(&mut out, opposite, u);
    } else {
        out.push([a(center), a(rim)]);
        out.push([a(rim), a(label)]);
        arrow(&mut out, rim, if (label - center).length() > r { u } else { -u });
    }
    out
}

/// 角度標註拉出時的弧半徑（游標投影到三點平面後量距）。
pub fn angle_pull_radius(vertex: Vec3, arm1: Vec3, arm2: Vec3, cursor: Vec3) -> f64 {
    let o = v(vertex);
    let mut p = v(cursor) - o;
    if let Some(n) = (v(arm1) - o).cross(v(arm2) - o).try_normalize() {
        p -= n * p.dot(n);
    }
    p.length().max(4.0)
}

/// 尚未拉出弧線時使用的半徑。
pub fn default_arc_radius(vertex: Vec3, arm1: Vec3, arm2: Vec3) -> f64 {
    (distance(vertex, arm1).min(distance(vertex, arm2)) * 0.65).clamp(6.0, 40.0)
}

/// 角度標註的夾角、線段（兩邊、圓弧、箭頭）與文字位置。
pub fn angle_arc(vertex: Vec3, arm1: Vec3, arm2: Vec3, arc_radius: f64) -> (f64, Vec<[Vec3; 2]>, Vec3) {
    let o = v(vertex);
    let (d1, d2) = (v(arm1) - o, v(arm2) - o);
    let (u1, u2) = (d1.normalize_or(DVec3::X), d2.normalize_or(DVec3::X));
    let dot = u1.dot(u2).clamp(-1.0, 1.0);
    let theta = dot.acos();
    let perp = (u2 - u1 * dot).try_normalize().unwrap_or_else(|| any_perpendicular(u1));
    let r = arc_radius.max(2.0);
    let at = |t: f64, radius: f64| o + (u1 * t.cos() + perp * t.sin()) * radius;
    let mut out = vec![
        [vertex, a(o + u1 * d1.length().max(r * 1.1))],
        [vertex, a(o + u2 * d2.length().max(r * 1.1))],
    ];
    let steps = ((theta / (std::f64::consts::PI / 24.0)).ceil() as usize).max(8);
    for i in 0..steps {
        out.push([a(at(theta * i as f64 / steps as f64, r)), a(at(theta * (i + 1) as f64 / steps as f64, r))]);
    }
    if theta * r > 3.5 {
        let len = (r * 0.14).clamp(1.0, 3.5);
        let wid = len * 0.4;
        let (start, end) = (at(0.0, r), at(theta, r));
        let back = u1 * theta.sin() - perp * theta.cos();
        for side in [wid, -wid] {
            out.push([a(start), a(start + perp * len + u1 * side)]);
            out.push([a(end), a(end + back * len + u2 * side)]);
        }
    }
    let label = at(theta * 0.5, if theta < 0.35 { r + 2.0 } else { r });
    (theta.to_degrees(), out, a(label))
}

/// 由兩個面上的點與法向做出角度標註；法向平行時沒有角度可標。
pub fn face_angle(p1: Vec3, n1: Vec3, p2: Vec3, n2: Vec3) -> Option<AnnotationKind> {
    let deg = angle_between_deg(n1, n2);
    if !(0.1..=179.9).contains(&deg) {
        return None;
    }
    let mid = (v(p1) + v(p2)) * 0.5;
    let d = (distance(p1, p2) * 0.5).clamp(8.0, 25.0);
    Some(AnnotationKind::Angle {
        vertex: a(mid),
        arm1: a(mid + v(n1).normalize() * d),
        arm2: a(mid + v(n2).normalize() * d),
        arc_radius: d * 0.85,
    })
}

/// 文字註解引線的位移：沿面法向拉出，側面另外抬高。
pub fn note_offset(normal: Vec3) -> Vec3 {
    let n = v(normal).normalize_or(DVec3::Z);
    a(n * 10.0 + if n.z.abs() < 0.3 { DVec3::Z * 6.0 } else { DVec3::ZERO })
}

impl AnnotationKind {
    /// 新增前的檢查。
    pub fn validate(&self) -> Result<(), String> {
        let finite = |points: &[Vec3]| points.iter().flatten().all(|x| x.is_finite());
        let ok = match self {
            Self::Dim { a, b, offset, .. } => {
                if !finite(&[*a, *b]) || offset.is_some_and(|o| !o.is_finite()) {
                    false
                } else if distance(*a, *b) < 1e-6 {
                    return Err("兩個標註點重合，無法標註距離".into());
                } else {
                    true
                }
            }
            Self::Radius { center, rim, label_pos, radius, .. } => finite(&[*center, *rim, *label_pos]) && radius.is_finite() && *radius > 0.0,
            Self::Angle { vertex, arm1, arm2, arc_radius } => {
                if !finite(&[*vertex, *arm1, *arm2]) || !arc_radius.is_finite() {
                    false
                } else if angle_3pt_deg(*vertex, *arm1, *arm2) < 0.1 {
                    return Err("兩邊方向重疊，無法標註角度".into());
                } else {
                    true
                }
            }
            Self::Note { p, offset, text } => {
                if text.trim().is_empty() {
                    return Err("請先輸入註解文字".into());
                }
                finite(&[*p, *offset])
            }
            Self::Construct { p, dir } => finite(&[*p, *dir]) && v(*dir).length() > 1e-9,
            Self::Other(_) => false,
        };
        if ok { Ok(()) } else { Err("標註數值不正確".into()) }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            Self::Dim { .. } => "距離標註",
            Self::Radius { diameter: true, .. } => "直徑標註",
            Self::Radius { .. } => "半徑標註",
            Self::Angle { .. } => "角度標註",
            Self::Note { .. } => "文字註解",
            Self::Construct { .. } => "輔助線",
            Self::Other(_) => "標註",
        }
    }

    pub fn is_construct(&self) -> bool {
        matches!(self, Self::Construct { .. })
    }

    /// 畫面上的線段與文字（mm 顯示）；輔助線與不認得的標註回傳 `None`。
    pub fn shape(&self) -> Option<Shape> {
        self.shape_with_unit(LengthUnit::Mm)
    }

    /// 同 `shape`，但長度文字以指定顯示單位呈現（座標仍是 mm）。
    pub fn shape_with_unit(&self, unit: LengthUnit) -> Option<Shape> {
        Some(match self {
            Self::Dim { a: from, b: to, offset, label } => {
                let (p1, p2, mid) = dim_geometry(*from, *to, offset.unwrap_or(DIM_OFFSET));
                let prefix = label.as_deref().filter(|l| !l.is_empty()).map(|l| format!("{l} ")).unwrap_or_default();
                Shape {
                    segments: vec![[*from, p1], [*to, p2], [p1, p2]],
                    dot: None,
                    label: mid,
                    text: format!("{prefix}{} {}", unit.format_mm(distance(*from, *to)), unit.code()),
                }
            }
            Self::Radius { center, rim, label_pos, radius, diameter, normal } => Shape {
                segments: radial_segments(v(*center), v(*rim), v(*label_pos), *normal, *diameter),
                dot: Some(*center),
                label: *label_pos,
                text: if *diameter {
                    format!("Ø {} {}", unit.format_mm(radius * 2.0), unit.code())
                } else {
                    format!("R {} {}", unit.format_mm(*radius), unit.code())
                },
            },
            Self::Angle { vertex, arm1, arm2, arc_radius } => {
                let (deg, segments, label) = angle_arc(*vertex, *arm1, *arm2, *arc_radius);
                Shape { segments, dot: Some(*vertex), label, text: format!("{}°", fmt_deg(deg)) }
            }
            Self::Note { p, offset, text } => {
                let tip = a(v(*p) + v(*offset));
                Shape { segments: vec![[*p, tip]], dot: Some(*p), label: tip, text: text.clone() }
            }
            Self::Construct { .. } | Self::Other(_) => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(p: Vec3, q: Vec3) -> bool {
        distance(p, q) < 1e-6
    }

    #[test]
    fn measure_and_leader_geometry() {
        assert_eq!(distance([0.0; 3], [3.0, 4.0, 0.0]), 5.0);
        assert!((angle_between_deg([1.0, 0.0, 0.0], [0.0, 2.0, 0.0]) - 90.0).abs() < 1e-9);
        let (p1, p2, mid) = dim_geometry([0.0; 3], [10.0, 0.0, 0.0], 6.0);
        assert!(close(p1, [0.0, 0.0, 6.0]) && close(p2, [10.0, 0.0, 6.0]) && close(mid, [5.0, 0.0, 6.0]));
        assert!(close(dim_geometry([0.0; 3], [0.0, 0.0, 10.0], 6.0).0, [6.0, 0.0, 0.0]));

        let (rim, label) = radial_pull([0.0; 3], 10.0, [0.0, 30.0, 7.0], Some([0.0, 0.0, 1.0]));
        assert!(close(rim, [0.0, 10.0, 0.0]) && close(label, [0.0, 30.0, 0.0]));
        let (rim, label) = radial_pull([0.0; 3], 10.0, [0.0; 3], None);
        assert!((distance(rim, [0.0; 3]) - 10.0).abs() < 1e-9 && distance(label, [0.0; 3]) > 10.0);

        let (deg, segs, label) = angle_arc([0.0; 3], [20.0, 0.0, 0.0], [0.0, 20.0, 0.0], 10.0);
        assert!((deg - 90.0).abs() < 1e-9 && segs.len() > 10);
        assert!((distance(label, [0.0; 3]) - 10.0).abs() < 1e-9);
        assert!((angle_pull_radius([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [3.0, 4.0, 9.0]) - 5.0).abs() < 1e-9);
        assert!(face_angle([0.0; 3], [0.0, 0.0, 1.0], [5.0, 0.0, 0.0], [0.0, 0.0, 1.0]).is_none());
        assert!(face_angle([0.0; 3], [0.0, 0.0, 1.0], [5.0, 0.0, 0.0], [1.0, 0.0, 0.0]).is_some());
        assert_eq!(fmt_mm(20.0), "20");
        assert_eq!(fmt_mm(2.5), "2.5");
        assert_eq!(fmt_mm(-0.0001), "0");
    }

    #[test]
    fn annotation_file_format_matches_v16() {
        let json = r#"[
            {"id":"a1","kind":"dim","a":[0,0,0],"b":[3,4,0],"offset":6,"label":"總長"},
            {"id":"a2","kind":"radius","center":[0,0,0],"rim":[10,0,0],"labelPos":[20,0,0],"radius":10,"diameter":true},
            {"id":"a3","kind":"angle","vertex":[0,0,0],"arm1":[1,0,0],"arm2":[0,1,0],"arcRadius":8},
            {"id":"a4","kind":"note","p":[1,2,3],"offset":[0,0,10],"text":"備註"},
            {"id":"a5","kind":"future","x":1}
        ]"#;
        let list: Vec<Annotation> = serde_json::from_str(json).unwrap();
        let texts: Vec<_> = list.iter().map(|x| x.kind.shape().map(|s| s.text)).collect();
        assert_eq!(
            texts,
            [Some("總長 5 mm".into()), Some("Ø 20 mm".into()), Some("90°".into()), Some("備註".into()), None]
        );
        let back: serde_json::Value = serde_json::to_value(&list).unwrap();
        assert_eq!(back[1]["labelPos"][0], 20.0);
        assert_eq!(back[2]["arcRadius"], 8.0);
        assert_eq!(back[4], serde_json::json!({"id":"a5","kind":"future","x":1}));
        // 顯示單位只換文字，座標不變
        assert_eq!(list[0].kind.shape_with_unit(LengthUnit::Cm).unwrap().text, "總長 0.5 cm");
        assert_eq!(list[1].kind.shape_with_unit(LengthUnit::In).unwrap().text, "Ø 0.7874 in");
        assert!(list[4].kind.validate().is_err());
        assert!(AnnotationKind::Dim { a: [1.0; 3], b: [1.0; 3], offset: None, label: None }.validate().is_err());
    }
}
