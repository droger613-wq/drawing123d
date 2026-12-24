//! Drawing123D 自訂：引擎使用的安全包裝（C++ 在 src/d123.cpp）。
use super::ffi;
use super::solid::{DisplayMesh, Solid};

/// 任意形體（實體或複合體）
pub struct Shape(cxx::UniquePtr<ffi::D123Shape>);

/// STEP 裝配體實例（共用原型編號＋世界變換＋可選顏色）
pub struct AssemblyInstance {
	pub proto_id: u32,
	pub matrix: [f64; 16],
	pub color: Option<[f32; 3]>,
}

type R<T> = Result<T, String>;

fn shape(r: Result<cxx::UniquePtr<ffi::D123Shape>, cxx::Exception>) -> R<Shape> {
	r.map(Shape).map_err(|e| e.what().to_string())
}

impl Clone for Shape {
	fn clone(&self) -> Self {
		Shape(ffi::d123_clone(&self.0))
	}
}

impl Shape {
	pub fn prim(kind: u32, params: &[f64]) -> R<Shape> {
		shape(ffi::d123_prim(kind, params))
	}
	pub fn read_step(mut data: &[u8]) -> R<Shape> {
		let solids = Solid::read_step(&mut data).map_err(|e| e.to_string())?;
		shape(ffi::d123_from_solids(&Solid::to_ffi(solids.iter())))
	}
	pub fn read_step_assembly(data: &[u8]) -> R<(Vec<Shape>, Vec<AssemblyInstance>)> {
		let asm = ffi::d123_read_step_assembly(data).map_err(|e| e.what().to_string())?;
		let n = ffi::d123_assembly_proto_count(&asm);
		let mut protos = Vec::with_capacity(n as usize);
		for i in 0..n {
			protos.push(shape(ffi::d123_assembly_proto(&asm, i))?);
		}
		let instances = ffi::d123_assembly_instances(&asm)
			.into_iter()
			.map(|it| AssemblyInstance {
				proto_id: it.proto_id,
				matrix: it.matrix,
				color: it.has_color.then_some([it.r, it.g, it.b]),
			})
			.collect();
		Ok((protos, instances))
	}
	pub fn transform(&self, m: &[f64; 16]) -> R<Shape> {
		shape(ffi::d123_transform(&self.0, m))
	}
	/// op：0 聯集、1 差集、2 交集
	pub fn boolean(&self, op: u32, other: &Shape) -> R<Shape> {
		shape(ffi::d123_bool(op, &self.0, &other.0))
	}
	/// 草圖區域資料（格式見 d123.cpp d123_regions）
	pub fn regions(loops: &[f64]) -> R<Vec<f64>> {
		ffi::d123_regions(loops).map_err(|e| e.what().to_string())
	}
	pub fn extrude(loops: &[f64], point: [f64; 2], dist: f64, draft: f64) -> R<Shape> {
		shape(ffi::d123_extrude(loops, point[0], point[1], dist, draft))
	}
	pub fn revolve(loops: &[f64], point: [f64; 2], axis: &[f64; 6], angle: f64) -> R<Shape> {
		shape(ffi::d123_revolve(loops, point[0], point[1], axis, angle))
	}
	pub fn face_extrude(&self, face: u32, dist: f64, draft: f64, outward: bool) -> R<Shape> {
		shape(ffi::d123_face_extrude(&self.0, face, dist, draft, outward))
	}
	/// 圓角（chamfer＝false）或倒角
	pub fn blend(&self, edges: &[u32], value: f64, chamfer: bool) -> R<Shape> {
		shape(ffi::d123_blend(&self.0, edges, value, chamfer))
	}
	/// dir：0 向內、1 向外、2 兩側
	pub fn shell(&self, faces: &[u32], t: f64, dir: u32) -> R<Shape> {
		shape(ffi::d123_shell(&self.0, faces, t, dir))
	}
	/// 微調邊緣／端點；points 是 xyz 連續排列
	pub fn edge_tweak(&self, edges: &[u32], points: &[f64], delta: [f64; 3]) -> R<Shape> {
		shape(ffi::d123_edge_tweak(&self.0, edges, points, delta[0], delta[1], delta[2]))
	}
	/// 拉伸文字（資料格式見 d123.cpp d123_text）
	pub fn text(data: &[f64], z: f64, height: f64) -> R<Shape> {
		shape(ffi::d123_text(data, z, height))
	}
	/// 面邊界投影資料（格式見 d123.cpp d123_project）
	pub fn project(&self, face: u32, m: &[f64; 16]) -> R<Vec<f64>> {
		ffi::d123_project(&self.0, face, m).map_err(|e| e.what().to_string())
	}
	/// mode：0＝保留三角面、1＝合併共面、2＝再還原圓柱（圓角、孔）。回傳（形體、還原的平面數、還原的圓柱數）
	pub fn mesh_solid(positions: &[f32], indices: &[u32], filled: &[u32], mode: u32) -> R<(Shape, u32, u32)> {
		let (mut planes, mut cylinders) = (0u32, 0u32);
		let s = shape(ffi::d123_mesh_solid(positions, indices, filled, mode, &mut planes, &mut cylinders))?;
		Ok((s, planes, cylinders))
	}
	/// 帶曲面分區提示的網格轉實體。`prims` 是 Rust 端擬合好的曲面參數（每張 11 個數，索引對應 `hints` 的編號），
	/// 空陣列代表全部在 C++ 擬合。回傳（形體、平面數、圓柱數、其他解析曲面數）
	pub fn mesh_solid_hinted(positions: &[f32], indices: &[u32], filled: &[u32], mode: u32, hints: &[i32], prims: &[f64]) -> R<(Shape, u32, u32, u32)> {
		let (mut planes, mut cylinders, mut others) = (0u32, 0u32, 0u32);
		let s = shape(ffi::d123_mesh_solid_hinted(positions, indices, filled, mode, hints, prims, &mut planes, &mut cylinders, &mut others))?;
		Ok((s, planes, cylinders, others))
	}
	/// 曲面辨識重建（kind 與資料格式見 d123.cpp d123_rebuild）
	pub fn rebuild(kind: u32, data: &[f64]) -> R<Shape> {
		shape(ffi::d123_rebuild(kind, data))
	}
	/// 4×4 Bézier 控制網（每片 48 個數）縫成實體。回傳（形體、面數）；錯誤是 `bezier:*` 代碼
	pub fn bezier_solid(poles: &[f64], sew_tol: f64) -> R<(Shape, u32)> {
		let mut faces = 0u32;
		let s = shape(ffi::d123_bezier_solid(poles, sew_tol, &mut faces))?;
		Ok((s, faces))
	}
	pub fn compound<'a>(items: impl IntoIterator<Item = &'a Shape>) -> Shape {
		let mut c = ffi::d123_compound_new();
		for s in items {
			ffi::d123_compound_add(c.pin_mut(), &s.0);
		}
		Shape(c)
	}
	pub fn face_count(&self) -> u32 {
		ffi::d123_count_faces(&self.0)
	}
	pub fn solid_count(&self) -> u32 {
		ffi::d123_count_solids(&self.0)
	}
	pub fn bbox(&self, optimal: bool) -> Option<[f64; 6]> {
		let mut b = [0.0; 6];
		ffi::d123_bbox(&self.0, optimal, &mut b).ok()?.then_some(b)
	}
	pub fn volume(&self) -> R<f64> {
		ffi::d123_volume(&self.0).map_err(|e| e.what().to_string())
	}
	pub fn mesh(&self, linear: f64, angular: f64, check_planes: bool) -> R<DisplayMesh> {
		let m = ffi::d123_shape_mesh(&self.0, linear, angular, check_planes).map_err(|e| e.what().to_string())?;
		if !m.success {
			return Err("網格化失敗".into());
		}
		Ok(DisplayMesh { positions: m.positions, normals: m.normals, indices: m.indices, face_tris: m.face_tris, edge_points: m.edge_points, edge_segs: m.edge_segs, bad_faces: m.bad_faces, repaired_faces: m.repaired_faces })
	}
	pub fn write_step(&self) -> R<Vec<u8>> {
		ffi::d123_write_step(&self.0).map_err(|e| e.what().to_string())
	}
}
