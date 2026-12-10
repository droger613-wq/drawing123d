//! `add_face`、`add_sketch`：建立 2D 面與草圖。

use super::{check_keys, require_top, run_checked, to_entities, EntitySpec, FaceKind};
use crate::{ApiError, Code};
use doc::euler_deg_to_quat;
use geom::Transform;
use kernel_api::GeometryKernel;
use session::{Command, Session};
use std::collections::BTreeMap;

pub fn add_face<K: GeometryKernel>(
    session: &mut Session,
    kernel: &mut K,
    kind: FaceKind,
    params: &BTreeMap<String, f64>,
    pos: [f64; 3],
    rot_deg: [f64; 3],
    host: Option<&str>,
) -> Result<String, ApiError> {
    let fk = kind.to_prim();
    let allowed: Vec<&str> = fk.param_fields().iter().map(|f| f.0).collect();
    check_keys(&allowed, params, &format!("{fk:?}"))?;
    if let Some(h) = host {
        require_top(&session.doc, std::slice::from_ref(&h.to_owned()))?;
    }
    let mut full = fk.default_params();
    full.extend(params.iter().map(|(k, v)| (k.clone(), *v)));
    let t = Transform { p: pos, q: euler_deg_to_quat(rot_deg), s: [1.0; 3] };
    run_checked(
        session,
        kernel,
        Command::AddFacePrim { kind: fk, params: full, t, host_id: host.map(str::to_owned) },
    )
}

pub fn add_sketch<K: GeometryKernel>(
    session: &mut Session,
    kernel: &mut K,
    entities: &[EntitySpec],
    pos: [f64; 3],
    rot_deg: [f64; 3],
    host: Option<&str>,
    name: Option<&str>,
) -> Result<String, ApiError> {
    if entities.is_empty() {
        return Err(ApiError::new(Code::Schema, "草圖的圖元不能是空的"));
    }
    if let Some(h) = host {
        require_top(&session.doc, std::slice::from_ref(&h.to_owned()))?;
    }
    let t = Transform { p: pos, q: euler_deg_to_quat(rot_deg), s: [1.0; 3] };
    run_checked(
        session,
        kernel,
        Command::AddSketch {
            t,
            host_id: host.map(str::to_owned),
            name: name.map(str::to_owned),
            entities: to_entities(entities),
        },
    )
}
