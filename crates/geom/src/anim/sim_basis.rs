//! 物理烘焙片段的「依據」：模擬當時前面動作的指紋。前面動作改了，
//! 指紋就對不上，介面標「要重算」。停點時間與名稱不算內容。

use super::{ActionKind, AnimAction};
use serde_json::Value;

/// 前面動作（模擬片段之前的整份清單）的指紋。
pub fn sim_basis(prefix: &[AnimAction]) -> String {
    let mut list = prefix.to_vec();
    super::touch::clear_list(&mut list);
    let mut value = serde_json::to_value(&list).unwrap_or(Value::Null);
    normalize(&mut value);
    crate::hash_bytes(value.to_string().as_bytes())
}

/// 去掉名稱；小數固定到 6 位，存檔再讀回的末位誤差不會被當成改動。
fn normalize(v: &mut Value) {
    match v {
        Value::Number(n) if n.is_f64() => {
            let text = format!("{:.6}", n.as_f64().unwrap_or(0.0));
            *v = Value::String(text);
        }
        Value::Array(a) => a.iter_mut().for_each(normalize),
        Value::Object(o) => {
            o.remove("name");
            o.values_mut().for_each(normalize);
        }
        _ => {}
    }
}

/// 清單中要重算的物理片段 id（沒記依據的舊片段不標）。
pub fn stale_physics(actions: &[AnimAction]) -> Vec<String> {
    actions
        .iter()
        .enumerate()
        .filter(|(i, a)| match &a.kind {
            ActionKind::Sampled {
                basis: Some(b), ..
            } => !a.disabled && *b != sim_basis(&actions[..*i]),
            _ => false,
        })
        .map(|(_, a)| a.id.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn actions(delta: f64, basis: Option<String>) -> Vec<AnimAction> {
        let mut list: Vec<AnimAction> = serde_json::from_value(serde_json::json!([
            {"id": "m", "kind": {"type": "move", "delta": [delta, 0.0, 0.0]}, "duration": 1.0},
            {"id": "p", "kind": {"type": "sampled", "tracks": []}, "duration": 1.0}
        ]))
        .unwrap();
        if let ActionKind::Sampled { basis: b, .. } = &mut list[1].kind {
            *b = basis;
        }
        list
    }

    #[test]
    fn physics_goes_stale_only_when_earlier_content_changes() {
        let basis = sim_basis(&actions(10.0, None)[..1]);
        let mut same = actions(10.0, Some(basis.clone()));
        same[0].name = "改名".into();
        same[0].stop = Some(crate::anim::TouchStop { at: None });
        // 開關「碰到就停」會改變結果，要重算；只有停點時間不同則不用。
        assert_eq!(stale_physics(&same), vec!["p".to_string()]);
        same[0].stop = None;
        assert!(stale_physics(&same).is_empty());
        assert_eq!(
            stale_physics(&actions(20.0, Some(basis))),
            vec!["p".to_string()]
        );
        assert!(stale_physics(&actions(20.0, None)).is_empty());
    }
}
