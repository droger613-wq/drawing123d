//! 拖著的積木靠近哪裡會接上去。

use super::layout::{Drop, Layout};
use eframe::egui::{Pos2, Rect, Vec2, pos2};
use logic_ast::{InputKind, Place, Shape, fits};

/// 找最近、放得進去的地方。`at` 是拖著那一串的左上角，`pointer` 是游標，都是畫布座標。
pub(super) fn find(base: &Layout, shape: Shape, size: Vec2, at: Pos2, pointer: Pos2, reach: f32) -> Option<&Drop> {
    let held = Rect::from_min_size(at, size);
    let far = |d: &Drop| -> Option<f32> {
        if d.want != InputKind::Statement {
            let near = d.rect.distance_to_pos(held.left_center()).min(d.rect.distance_to_pos(pointer));
            return (fits(shape, d.want) && near <= reach * 0.6).then_some(near);
        }
        // 事件只能接在一串的最上面
        let above = matches!(d.place, Place::Before(_));
        if !(shape == Shape::Statement || shape == Shape::Event && above) {
            return None;
        }
        let corner = if above { held.left_bottom() } else { held.min };
        let gap = (corner - pos2(d.rect.left(), d.rect.top())).abs();
        (gap.x <= reach * 1.6 && gap.y <= reach).then_some(gap.x + gap.y)
    };
    let mut best: Option<(f32, &Drop)> = None;
    for d in &base.drops {
        if let Some(gap) = far(d)
            && best.is_none_or(|(b, _)| gap <= b)
        {
            best = Some((gap, d));
        }
    }
    best.map(|(_, d)| d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::vec2;

    fn base() -> Layout {
        let line = |place, x, y| Drop { place, want: InputKind::Statement, rect: Rect::from_min_size(pos2(x, y), vec2(70.0, 0.0)) };
        let slot = Drop {
            place: Place::Input { block: "v".into(), name: "SECS".into() },
            want: InputKind::Number,
            rect: Rect::from_min_size(pos2(200.0, 40.0), vec2(30.0, 21.0)),
        };
        let drops = vec![
            line(Place::Before("a".into()), 0.0, 0.0),
            line(Place::After("a".into()), 0.0, 100.0),
            line(Place::Input { block: "a".into(), name: "DO".into() }, 14.0, 90.0),
            slot,
        ];
        Layout { nodes: Vec::new(), drops }
    }

    fn at(shape: Shape, x: f32, y: f32) -> Option<Place> {
        let p = pos2(x, y);
        find(&base(), shape, vec2(80.0, 32.0), p, p + vec2(10.0, 10.0), 24.0).map(|d| d.place.clone())
    }

    #[test]
    fn the_nearest_fitting_place_wins() {
        assert_eq!(at(Shape::Statement, 2.0, 103.0), Some(Place::After("a".into())));
        assert_eq!(at(Shape::Statement, 14.0, 91.0), Some(Place::Input { block: "a".into(), name: "DO".into() }));
        assert_eq!(at(Shape::Statement, 5.0, -30.0), Some(Place::Before("a".into())));
        assert_eq!(at(Shape::Statement, 150.0, 100.0), None);
        // 事件只能放最上面
        assert_eq!(at(Shape::Event, 0.0, 100.0), None);
        assert_eq!(at(Shape::Event, 0.0, -32.0), Some(Place::Before("a".into())));
        // 種類不合的格子不接
        assert!(at(Shape::Value(InputKind::Number), 195.0, 35.0).is_some());
        assert_eq!(at(Shape::Value(InputKind::Boolean), 195.0, 35.0), None);
        assert_eq!(at(Shape::Value(InputKind::Number), 0.0, 100.0), None);
    }
}
