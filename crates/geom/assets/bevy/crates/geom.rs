//! Drawing123D 計算姿態、節點與鏡頭的程式；其他模組原樣照抄。
#![allow(dead_code, unused_imports)]

pub mod anim;
pub mod b64;
mod hash;
pub mod interact;
mod prim;
mod sketch_entity;

pub mod sketch {
    mod curve;
    pub use curve::*;
}

pub use hash::{hash_bytes, hash_text};
pub use prim::{BoolOp, PrimKind, Quat, Transform, Vec2, Vec3};
pub use sketch_entity::SketchEntity;
