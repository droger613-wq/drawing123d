//! 基本平面（矩形面／圓形面／橢圓面／多邊形面）：尺寸欄位與以原點為中心的封閉草圖圖元。
//! 欄位、預設值與頂點排列同 V16 `facePrimEntities`。

use crate::sketch::{new_entity_id, polygon_entities, rect_entities};
use crate::SketchEntity;
use std::collections::BTreeMap;
use std::f64::consts::PI;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FacePrimKind {
    Rect,
    Circle,
    Ellipse,
    Polygon,
}

impl FacePrimKind {
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Rect => "矩形面",
            Self::Circle => "圓形面",
            Self::Ellipse => "橢圓面",
            Self::Polygon => "多邊形面",
        }
    }

    /// （鍵、標籤、是否整數）
    pub fn param_fields(self) -> &'static [(&'static str, &'static str, bool)] {
        match self {
            Self::Rect => &[("w", "長", false), ("d", "寬", false)],
            Self::Circle => &[("r", "半徑", false)],
            Self::Ellipse => &[("rx", "X 半徑", false), ("ry", "Y 半徑", false)],
            Self::Polygon => &[("n", "邊數", true), ("r", "半徑", false)],
        }
    }

    pub fn default_params(self) -> BTreeMap<String, f64> {
        let values: &[(&str, f64)] = match self {
            Self::Rect => &[("w", 20.0), ("d", 20.0)],
            Self::Circle => &[("r", 10.0)],
            Self::Ellipse => &[("rx", 15.0), ("ry", 10.0)],
            Self::Polygon => &[("n", 6.0), ("r", 10.0)],
        };
        values.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect()
    }

    pub fn validate_params(self, p: &BTreeMap<String, f64>) -> Result<(), String> {
        for (key, label, integer) in self.param_fields() {
            let v = p.get(*key).copied().unwrap_or(f64::NAN);
            if !(v.is_finite() && v > 0.0) {
                return Err(format!("「{label}」必須大於 0"));
            }
            if *integer && (v.fract() != 0.0 || !(3.0..=64.0).contains(&v)) {
                return Err(format!("「{label}」必須是 3 到 64 的整數"));
            }
        }
        Ok(())
    }

    /// 以原點為中心的封閉輪廓。
    pub fn entities(self, p: &BTreeMap<String, f64>) -> Result<Vec<SketchEntity>, String> {
        self.validate_params(p)?;
        let v = |k: &str| p[k];
        let mut seq = 0;
        let mut next = || new_entity_id(&mut seq);
        Ok(match self {
            Self::Rect => {
                let (w, d) = (v("w") * 0.5, v("d") * 0.5);
                rect_entities([-w, -d], [w, d], &mut next)
            }
            Self::Circle => vec![SketchEntity::Circle { id: next(), c: [0.0; 2], r: v("r") }],
            Self::Ellipse => vec![SketchEntity::Ellipse { id: next(), c: [0.0; 2], rx: v("rx"), ry: v("ry"), rot: 0.0 }],
            Self::Polygon => {
                // 底邊水平
                let (n, r) = (v("n") as usize, v("r"));
                let a = -PI / 2.0 + PI / n as f64;
                polygon_entities([0.0; 2], [r * a.cos(), r * a.sin()], n, &mut next)
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sketch::{entity_id, sample_entity};

    #[test]
    fn face_prims_make_centered_closed_profiles() {
        use FacePrimKind::*;
        for (kind, count, half) in [(Rect, 4, [10.0, 10.0]), (Circle, 1, [10.0, 10.0]), (Ellipse, 1, [15.0, 10.0]), (Polygon, 6, [10.0, 8.660_254])] {
            let ents = kind.entities(&kind.default_params()).unwrap();
            assert_eq!(ents.len(), count, "{kind:?}");
            let mut ids: Vec<&str> = ents.iter().map(entity_id).collect();
            ids.dedup();
            assert_eq!(ids.len(), count);
            let pts: Vec<[f64; 2]> = ents.iter().flat_map(|e| sample_entity(e, 64)).collect();
            for a in 0..2 {
                let lo = pts.iter().map(|p| p[a]).fold(f64::INFINITY, f64::min);
                let hi = pts.iter().map(|p| p[a]).fold(f64::NEG_INFINITY, f64::max);
                assert!((hi - half[a]).abs() < 1e-3 && (lo + half[a]).abs() < 1e-3, "{kind:?} 軸 {a}：{lo} {hi}");
            }
        }
        let mut bad = Polygon.default_params();
        bad.insert("n".into(), 2.0);
        assert!(Polygon.entities(&bad).is_err());
        bad.insert("n".into(), 5.0);
        bad.insert("r".into(), -1.0);
        assert!(Polygon.entities(&bad).is_err());
    }
}
