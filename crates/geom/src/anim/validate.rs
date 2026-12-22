//! 段落資料檢查：存入文件前拒絕無法求值的數值（NaN、非正時長、零向量軸、
//! 非正縮放倍率、空的合併動作或路徑、重複 ID）。訊息是給使用者看的文字。

use super::{ActionKind, AnimAction, AnimClip, Motion};
use crate::Vec3;
use std::collections::HashSet;

fn finite3(v: &Vec3) -> bool {
    v.iter().all(|x| x.is_finite())
}

fn nonzero3(v: &Vec3) -> bool {
    finite3(v) && v.iter().map(|x| x * x).sum::<f64>() > 1e-24
}

fn positive3(v: &Vec3) -> bool {
    v.iter().all(|x| x.is_finite() && *x > 0.0)
}

fn check_motion(m: &Motion, name: &str) -> Result<(), String> {
    if !finite3(&m.translate) || !finite3(&m.pivot) || !m.angle_deg.is_finite() {
        return Err(format!("動作「{name}」的數值不是有限數"));
    }
    if m.angle_deg != 0.0 && !nonzero3(&m.axis) {
        return Err(format!("動作「{name}」的旋轉軸不能是零向量"));
    }
    if !positive3(&m.scale) {
        return Err(format!("動作「{name}」的縮放倍率必須大於 0"));
    }
    Ok(())
}

fn check_action(a: &AnimAction, ids: &mut HashSet<String>) -> Result<(), String> {
    let name = if a.name.is_empty() {
        a.id.as_str()
    } else {
        a.name.as_str()
    };
    if a.id.is_empty() || !ids.insert(a.id.clone()) {
        return Err(format!("動作「{name}」的 ID 空白或重複"));
    }
    if !(a.delay.is_finite() && a.delay >= 0.0) {
        return Err(format!("動作「{name}」的延遲必須是 0 或正數"));
    }
    let needs_duration = !matches!(a.kind, ActionKind::Group { .. });
    if needs_duration && !(a.duration.is_finite() && a.duration > 0.0) {
        return Err(format!("動作「{name}」的時長必須大於 0"));
    }
    let needs_targets = !matches!(
        a.kind,
        ActionKind::Group { .. }
            | ActionKind::Dwell
            | ActionKind::Pose { .. }
            | ActionKind::Sampled { .. }
    );
    if needs_targets && a.targets.is_empty() {
        return Err(format!("動作「{name}」沒有指定物件"));
    }
    match &a.kind {
        ActionKind::Move { delta } => {
            if !finite3(delta) {
                return Err(format!("動作「{name}」的位移不是有限數"));
            }
        }
        ActionKind::Rotate {
            axis,
            angle_deg,
            pivot,
        } => {
            if !nonzero3(axis) {
                return Err(format!("動作「{name}」的旋轉軸不能是零向量"));
            }
            if !angle_deg.is_finite() || !finite3(pivot) {
                return Err(format!("動作「{name}」的數值不是有限數"));
            }
        }
        ActionKind::Scale { factor, pivot } => {
            if !positive3(factor) {
                return Err(format!("動作「{name}」的縮放倍率必須大於 0"));
            }
            if pivot.is_some_and(|p| !finite3(&p)) {
                return Err(format!("動作「{name}」的數值不是有限數"));
            }
        }
        ActionKind::Pose { items, .. } => {
            if items.is_empty() {
                return Err(format!("動作「{name}」沒有指定物件"));
            }
            for it in items {
                check_motion(&it.motion, name)?;
            }
        }
        ActionKind::Path(p) => {
            if p.segments.is_empty() {
                return Err(format!("動作「{name}」沒有選路徑"));
            }
            if !(p.closed_start.is_finite() && finite3(&p.base_local)) {
                return Err(format!("動作「{name}」的數值不是有限數"));
            }
        }
        ActionKind::Sampled { tracks, .. } => {
            if tracks.is_empty() {
                return Err(format!("動作「{name}」沒有取樣軌"));
            }
            for tr in tracks {
                if tr.keys.is_empty() {
                    return Err(format!("動作「{name}」有空的取樣軌"));
                }
                let mut prev = f64::NEG_INFINITY;
                for k in &tr.keys {
                    if !k.t.is_finite() || k.t < prev || k.t < 0.0 || k.t > a.duration + 1e-9 {
                        return Err(format!("動作「{name}」的取樣時間無效或未遞增"));
                    }
                    if !k.world.iter().all(|v| v.is_finite()) {
                        return Err(format!("動作「{name}」的取樣姿態含有非有限數值"));
                    }
                    prev = k.t;
                }
            }
        }
        ActionKind::Dwell => {}
        ActionKind::Group { children } => {
            if children.is_empty() {
                return Err(format!("合併動作「{name}」是空的"));
            }
            for c in children {
                check_action(c, ids)?;
            }
        }
    }
    Ok(())
}

/// 檢查整個段落；第一個錯誤以使用者可讀的文字回傳。
pub fn validate_clip(clip: &AnimClip) -> Result<(), String> {
    if clip.id.is_empty() {
        return Err("動畫段落缺少 ID".into());
    }
    if clip.name.trim().is_empty() {
        return Err("動畫段落需要名稱".into());
    }
    let mut ids = HashSet::new();
    for a in &clip.actions {
        check_action(a, &mut ids)?;
    }
    for sp in &clip.start_poses {
        if !sp.local.iter().all(|v| v.is_finite()) {
            return Err("起始姿態含有非有限數值".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::{AnimTarget, RefFrame, StartRule};

    fn mv() -> AnimAction {
        AnimAction {
            id: "a".into(),
            name: String::new(),
            targets: vec![AnimTarget::node("x")],
            frame: RefFrame::Parent,
            kind: ActionKind::Move {
                delta: [1.0, 0.0, 0.0],
            },
            duration: 1.0,
            start: StartRule::AfterPrevious,
            delay: 0.0,
            easing: Default::default(),
            disabled: false,
            reversed: false,
            stop: None,
        }
    }

    #[test]
    fn rejects_bad_values() {
        let mut c = AnimClip {
            id: "c".into(),
            name: "c".into(),
            actions: vec![mv()],
            start_poses: vec![],
            play: Default::default(),
        };
        assert!(validate_clip(&c).is_ok());
        c.actions[0].duration = 0.0;
        assert!(validate_clip(&c).is_err());
        c.actions[0].duration = 1.0;
        c.actions[0].kind = ActionKind::Scale {
            factor: [1.0, 0.0, 1.0],
            pivot: None,
        };
        assert!(validate_clip(&c).is_err());
        c.actions[0].kind = ActionKind::Rotate {
            axis: [0.0; 3],
            angle_deg: 10.0,
            pivot: [0.0; 3],
        };
        assert!(validate_clip(&c).is_err());
        c.actions[0].kind = ActionKind::Move {
            delta: [f64::NAN, 0.0, 0.0],
        };
        assert!(validate_clip(&c).is_err());
        c.actions[0].kind = ActionKind::Move {
            delta: [1.0, 0.0, 0.0],
        };
        c.actions.push(mv());
        assert!(validate_clip(&c).is_err(), "duplicate id");
    }
}
