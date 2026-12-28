//! 草圖圖元。

use crate::Vec2;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum SketchEntity {
    Line {
        id: String,
        a: Vec2,
        b: Vec2,
    },
    Circle {
        id: String,
        c: Vec2,
        r: f64,
    },
    Arc {
        id: String,
        c: Vec2,
        r: f64,
        a0: f64,
        a1: f64,
    },
    Ellipse {
        id: String,
        c: Vec2,
        rx: f64,
        ry: f64,
        rot: f64,
    },
    Spline {
        id: String,
        pts: Vec<Vec2>,
        closed: bool,
    },
}
