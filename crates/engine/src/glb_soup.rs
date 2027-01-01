//! 匯出 GLB 用的三角形：一個物件一份，塗過的面排在後面、各自記住從哪裡開始。

use geom::face_paint::painted_faces;
use geom::glb::{GlbItem, GlbPart, mesh_uv_soup, write_glb};
use geom::{DisplayMesh, ExportItem, Geom, export_pairs};
use glam::{DMat4, DVec3};
use kernel_api::GeometryKernel;

pub(crate) struct Soup {
    pub(crate) tris: Vec<f32>,
    uv: Option<Vec<f32>>,
    color: String,
    /// （從第幾個 f32 開始，第幾個塗色）
    cuts: Vec<(usize, usize)>,
}

impl Soup {
    pub(crate) fn new<K: GeometryKernel + ?Sized>(kernel: &mut K, item: &ExportItem, linear: f64) -> Result<Self, String> {
        let color = item.effective_color();
        if !item.paints.is_empty() {
            let mesh = kernel.mesh(&item.geom)?.mesh;
            let (tris, uv, cuts) = painted(&mesh, item);
            return Ok(Self { tris, uv: Some(uv), color, cuts });
        }
        // 含 UV 的網格保留 TEXCOORD_0，其餘走 kernel
        let (tris, uv) = match mesh_uv_soup(item) {
            Some((tris, uv)) => (tris, Some(uv)),
            None => (kernel.export_stl(&export_pairs(std::slice::from_ref(item)), linear)?, None),
        };
        Ok(Self { tris, uv, color, cuts: Vec::new() })
    }

    pub(crate) fn glb<'a>(&'a self, item: &'a ExportItem) -> GlbItem<'a> {
        let part = |&(from, i): &(usize, usize)| {
            let p = &item.paints[i];
            GlbPart { from, color: p.effective_color(), mat: p.look.mat.as_ref(), custom: p.custom.as_ref(), textures: &p.textures }
        };
        GlbItem {
            parts: self.cuts.iter().map(part).collect(),
            tris: &self.tris,
            name: &item.name,
            color: &self.color,
            mat: item.mat.as_ref(),
            custom: item.custom.as_ref(),
            double_sided: matches!(&item.geom, Geom::Nurbs { capped: false, .. }),
            uv: self.uv.as_deref(),
            textures: &item.textures,
        }
    }
}

/// 沒有動畫的 GLB：位置烘進頂點，一個物件一個節點。
pub fn static_glb<K: GeometryKernel + ?Sized>(kernel: &mut K, items: &[ExportItem], linear: f64) -> Result<Vec<u8>, String> {
    let soups = items.iter().map(|i| Soup::new(kernel, i, linear)).collect::<Result<Vec<_>, _>>()?;
    let list: Vec<GlbItem<'_>> = soups.iter().zip(items).map(|(s, i)| s.glb(i)).collect();
    write_glb(&list)
}

/// 沒塗的面在前，塗過的依塗色排在後面。
fn painted(mesh: &DisplayMesh, item: &ExportItem) -> (Vec<f32>, Vec<f32>, Vec<(usize, usize)>) {
    let faces = painted_faces(mesh, &item.paints.iter().map(|p| p.look.clone()).collect::<Vec<_>>());
    let world = DMat4::from_cols_array(&item.world);
    let order = if world.determinant() < 0.0 { [0, 2, 1] } else { [0, 1, 2] };
    let (mut tris, mut uv, mut cuts) = (Vec::new(), Vec::new(), Vec::new());
    for which in std::iter::once(None).chain((0..item.paints.len()).map(Some)) {
        let from = tris.len();
        for (_, r) in mesh.faces.iter().enumerate().filter(|(f, _)| faces[*f] == which) {
            for t in mesh.indices[r.start as usize * 3..(r.start + r.count) as usize * 3].chunks_exact(3) {
                let at = |i: u32| DVec3::from_array(std::array::from_fn(|k| f64::from(mesh.positions[i as usize * 3 + k])));
                let corners = [at(t[0]), at(t[1]), at(t[2])];
                let normal = (corners[1] - corners[0]).cross(corners[2] - corners[0]).normalize_or_zero().to_array();
                for k in order {
                    tris.extend(world.transform_point3(corners[k]).to_array().map(|v| v as f32));
                    let own = mesh.uv.get(t[k] as usize * 2..t[k] as usize * 2 + 2);
                    match (which, own) {
                        (Some(i), _) => uv.extend(item.paints[i].uv(corners[k].to_array(), normal)),
                        (None, Some(own)) => uv.extend_from_slice(own),
                        (None, None) => uv.extend(geom::face_paint::box_uv(corners[k].to_array(), normal, item.tile())),
                    }
                }
            }
        }
        if let Some(i) = which.filter(|_| tris.len() > from) {
            cuts.push((from, i));
        }
    }
    (tris, uv, cuts)
}

#[cfg(test)]
#[path = "glb_soup_tests.rs"]
mod tests;
