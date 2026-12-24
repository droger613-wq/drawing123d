// Drawing123D 引擎用的 OCCT 綁定。建模做法逐項比照 V15 的 src/geom/kernel.ts，
// 讓面／邊的走訪順序和舊核心一致（一致性以 App 的 --probe-parity 實測）。
#include "cadrum/src/ffi.rs.h"

#include <BRepAdaptor_Curve.hxx>
#include <BRepBuilderAPI_MakeSolid.hxx>
#include <BRepBuilderAPI_Sewing.hxx>
#include <BRepFill_TypeOfContact.hxx>
#include <BRepLib.hxx>
#include <BRepLib_ToolTriangulatedShape.hxx>
#include <BRepMesh_IncrementalMesh.hxx>
#include <IMeshTools_Parameters.hxx>
#include <Interface_EntityIterator.hxx>
#include <Interface_Graph.hxx>
#include <STEPConstruct_RenderingProperties.hxx>
#include <STEPConstruct_Styles.hxx>
#include <STEPControl_Reader.hxx>
#include <StepShape_ShapeRepresentation.hxx>
#include <StepVisual_ColourRgb.hxx>
#include <StepVisual_OverRidingStyledItem.hxx>
#include <StepVisual_StyledItem.hxx>
#include <TopoDS_Iterator.hxx>
#include <TransferBRep.hxx>
#include <Transfer_TransientProcess.hxx>
#include <XSControl_WorkSession.hxx>
#include <unordered_set>
#include <BRepOffsetAPI_MakePipeShell.hxx>
#include <BRepTools.hxx>
#include <BRepTools_WireExplorer.hxx>
#include <BRep_Tool.hxx>
#include <GeomAPI_PointsToBSpline.hxx>
#include <Geom2d_Line.hxx>
#include <Geom_BSplineCurve.hxx>
#include <Geom_TrimmedCurve.hxx>
#include <Geom_BezierSurface.hxx>
#include <Precision.hxx>
#include <TColgp_Array2OfPnt.hxx>
#include <TopoDS_Shell.hxx>
#include <Geom_ConicalSurface.hxx>
#include <Geom_CylindricalSurface.hxx>
#include <Geom_SphericalSurface.hxx>
#include <Geom_Surface.hxx>
#include <Geom_ToroidalSurface.hxx>
#include <Poly_PolygonOnTriangulation.hxx>
#include <Poly_Triangulation.hxx>
#include <ShapeFix_Face.hxx>
#include <ShapeFix_Solid.hxx>
#include <gp_Ax3.hxx>
#include <gp_Dir2d.hxx>
#include <array>
#include <map>
#include <memory>
#include <unordered_map>
#include <vector>
#include <BRepAdaptor_Surface.hxx>
#include <BRepAlgoAPI_Common.hxx>
#include <BRepAlgoAPI_Cut.hxx>
#include <BRepAlgoAPI_Fuse.hxx>
#include <BRepBndLib.hxx>
#include <BRepCheck_Analyzer.hxx>
#include <BRepBuilderAPI_GTransform.hxx>
#include <BRepBuilderAPI_MakeEdge.hxx>
#include <BRepBuilderAPI_MakeFace.hxx>
#include <BRepBuilderAPI_MakePolygon.hxx>
#include <BRepBuilderAPI_MakeVertex.hxx>
#include <BRepBuilderAPI_MakeWire.hxx>
#include <BRepBuilderAPI_Transform.hxx>
#include <BRepFilletAPI_MakeChamfer.hxx>
#include <BRepFilletAPI_MakeFillet.hxx>
#include <BRepGProp.hxx>
#include <BRepOffsetAPI_MakeOffset.hxx>
#include <BRepOffsetAPI_MakeOffsetShape.hxx>
#include <BRepOffsetAPI_MakeThickSolid.hxx>
#include <BRepOffsetAPI_ThruSections.hxx>
#include <BRepPrimAPI_MakeBox.hxx>
#include <BRepPrimAPI_MakeCone.hxx>
#include <BRepPrimAPI_MakeCylinder.hxx>
#include <BRepPrimAPI_MakePrism.hxx>
#include <BRepPrimAPI_MakeRevol.hxx>
#include <BRepPrimAPI_MakeSphere.hxx>
#include <BRepPrimAPI_MakeTorus.hxx>
#include <BRep_Builder.hxx>
#include <Bnd_Box.hxx>
#include <GC_MakeArcOfCircle.hxx>
#include <GProp_GProps.hxx>
#include <Geom_BezierCurve.hxx>
#include <Geom_TrimmedCurve.hxx>
#include <Interface_Static.hxx>
#include <Message_ProgressRange.hxx>
#include <STEPControl_Writer.hxx>
#include <ShapeUpgrade_UnifySameDomain.hxx>
#include <TColgp_Array1OfPnt.hxx>
#include <TopExp.hxx>
#include <TopExp_Explorer.hxx>
#include <TopTools_IndexedMapOfShape.hxx>
#include <TopTools_ListOfShape.hxx>
#include <TopoDS.hxx>
#include <TopoDS_Compound.hxx>
#include <gp_Circ.hxx>
#include <gp_Elips.hxx>
#include <gp_GTrsf.hxx>
#include <gp_Pln.hxx>
#include <gp_Trsf.hxx>
#include <algorithm>
#include <cmath>
#include <sstream>
#include <stdexcept>
#include <string>

namespace cadrum {

namespace {

/** V15：面數超過這個值的形體跳過全域合併與體積比對 */
constexpr uint32_t HEAVY_FACES = 300;

std::unique_ptr<D123Shape> wrap(const TopoDS_Shape& s) {
    if (s.IsNull()) throw std::runtime_error("empty shape");
    return std::make_unique<D123Shape>(D123Shape{s});
}

uint32_t count(const TopoDS_Shape& s, TopAbs_ShapeEnum what) {
    uint32_t n = 0;
    for (TopExp_Explorer ex(s, what); ex.More(); ex.Next()) ++n;
    return n;
}

double plain_volume(const TopoDS_Shape& s) {
    GProp_GProps p;
    BRepGProp::VolumeProperties(s, p);
    return p.Mass();
}

TopoDS_Wire poly_wire(std::initializer_list<gp_Pnt> pts) {
    BRepBuilderAPI_MakePolygon poly;
    for (const auto& p : pts) poly.Add(p);
    poly.Close();
    return poly.Wire();
}

/** 正多邊形（和 kernel.ts polygonPoints 相同） */
TopoDS_Wire ngon(int n, double r) {
    BRepBuilderAPI_MakePolygon poly;
    for (int k = 0; k < n; k++) {
        const double a = -M_PI / 2 + M_PI / n + (2 * M_PI * k) / n;
        poly.Add(gp_Pnt(r * std::cos(a), r * std::sin(a), 0));
    }
    poly.Close();
    return poly.Wire();
}

TopoDS_Shape prism_of(const TopoDS_Wire& w, const gp_Vec& v) {
    BRepBuilderAPI_MakeFace f(w, true);
    if (!f.IsDone()) throw std::runtime_error("face failed");
    return BRepPrimAPI_MakePrism(f.Face(), v, false, true).Shape();
}

TopoDS_Shape moved_z(const TopoDS_Shape& s, double z) {
    gp_Trsf t;
    t.SetTranslation(gp_Vec(0, 0, z));
    return BRepBuilderAPI_Transform(s, t, true).Shape();
}

/** 內螺紋牙溝刀具（profile=2 三角／3 梯形，螺紋孔真牙型切削用）：
 *  底孔圓柱（小徑）聯集螺旋牙溝，差集切進宿主後留下內螺紋。
 *  p＝d, pitch, h, clearance, profile, hand, leadIn；d 是公稱徑
 *  （大徑），clearance 是牙高（(公稱徑−底孔徑)/2），小徑半徑
 *  = d/2 − clearance。hand=-1 左旋（螺旋方向反轉，與外螺紋同）。
 *  leadIn 不適用螺孔（入口倒角走沉孔／埋頭），忽略。
 *  三角牙溝截面：大徑處牙根平坦寬 pitch/8（ISO 內螺紋牙根），
 *  牙側 60°（半角 30°），往小徑方向張開。梯形牙溝（Tr，30°，
 *  半角 15°）：大徑處牙根平坦寬 0.366*pitch（與外螺紋梯形牙
 *  頂平坦同寬，見 thread_solid 的 crest=0.183*pitch 半寬），
 *  牙側往小徑以 tan15° 張開，小徑處開口寬約 0.634*pitch。
 *  截面內側伸進底孔圓柱一小段確保聯集重疊。做法比照下面的
 *  外螺紋 thread_solid。 */
TopoDS_Shape internal_thread_cutter(rust::Slice<const double> p) {
    const double d = p[0], pitch = p[1], h = p[2], clearance = p[3];
    const double hand = p[5] == -1 ? -1 : 1;
    const bool trapezoid = p[4] == 3;
    const double R = d / 2;
    const double minor_r = R - clearance;
    const double in_r = std::max(0.05, minor_r - std::min(0.25, minor_r * 0.2));
    const double turns = h / pitch + 1.2;
    const double z0 = -0.6 * pitch;

    occ::handle<Geom_CylindricalSurface> cyl = new Geom_CylindricalSurface(gp_Ax3(), minor_r);
    occ::handle<Geom2d_Line> line = new Geom2d_Line(gp_Pnt2d(0, z0), gp_Dir2d(hand * 2 * M_PI, pitch));
    const double len = std::hypot(2 * M_PI * turns, pitch * turns);
    const TopoDS_Edge edge = BRepBuilderAPI_MakeEdge(line, cyl, 0.0, len).Edge();
    const TopoDS_Wire spine = BRepBuilderAPI_MakeWire(edge).Wire();
    BRepLib::BuildCurves3d(spine);

    // 牙根平坦半寬與牙側斜率：三角 pitch/16、tan30°；梯形
    // 0.183*pitch、tan15°（與外螺紋梯形牙頂／牙側互補）
    const double root = trapezoid ? pitch * 0.183 : pitch / 16;
    const double flank = trapezoid ? 0.2679491924311227 : 0.5773502691896258;
    const double w_in = std::min(pitch * 0.49, root + (R - in_r) * flank);
    const TopoDS_Wire prof = poly_wire({gp_Pnt(in_r, 0, z0 - w_in), gp_Pnt(R, 0, z0 - root), gp_Pnt(R, 0, z0 + root), gp_Pnt(in_r, 0, z0 + w_in)});

    BRepOffsetAPI_MakePipeShell pipe(spine);
    const TopoDS_Wire aux = BRepBuilderAPI_MakeWire(BRepBuilderAPI_MakeEdge(gp_Pnt(0, 0, z0), gp_Pnt(0, 0, z0 + turns * pitch)).Edge()).Wire();
    pipe.SetMode(aux, true, BRepFill_NoContact);
    pipe.Add(prof, false, false);
    pipe.Build();
    if (!pipe.IsDone()) throw std::runtime_error("螺紋建立失敗");
    pipe.MakeSolid();
    const TopoDS_Shape groove = pipe.Shape();

    const TopoDS_Shape core = moved_z(BRepPrimAPI_MakeCylinder(minor_r, h + 2 * pitch).Shape(), -pitch);
    BRepAlgoAPI_Fuse fuse(core, groove);
    if (!fuse.IsDone()) throw std::runtime_error("螺紋合併失敗");
    const TopoDS_Shape clip = BRepPrimAPI_MakeCylinder(R + 0.5, h).Shape();
    BRepAlgoAPI_Common common(fuse.Shape(), clip);
    if (!common.IsDone()) throw std::runtime_error("螺紋裁切失敗");
    return common.Shape();
}

/** 3D 螺紋（比照 V15 kernel.ts 的 'thread'）。p＝d, pitch, h, clearance, profile, hand, leadIn；
 *  profile=2/3 是內螺紋牙溝刀具（見 internal_thread_cutter）。 */
TopoDS_Shape thread_solid(rust::Slice<const double> p) {
    if (p[4] == 2 || p[4] == 3) return internal_thread_cutter(p);
    const double d = p[0], pitch = p[1], h = p[2], clearance = p[3];
    const bool trapezoid = p[4] == 1;
    const double hand = p[5] == -1 ? -1 : 1;
    const bool lead_in = p[6] != 0;
    const double depth = (trapezoid ? 0.5 : 0.6134) * pitch;
    const double R = d / 2 - clearance;
    const double core_r = R - depth;
    const double in_r = std::max(0.05, core_r - std::min(0.25, core_r * 0.2));
    const double turns = h / pitch + 1.2;
    const double z0 = -0.6 * pitch;

    occ::handle<Geom_CylindricalSurface> cyl = new Geom_CylindricalSurface(gp_Ax3(), core_r);
    occ::handle<Geom2d_Line> line = new Geom2d_Line(gp_Pnt2d(0, z0), gp_Dir2d(hand * 2 * M_PI, pitch));
    const double len = std::hypot(2 * M_PI * turns, pitch * turns);
    const TopoDS_Edge edge = BRepBuilderAPI_MakeEdge(line, cyl, 0.0, len).Edge();
    const TopoDS_Wire spine = BRepBuilderAPI_MakeWire(edge).Wire();
    BRepLib::BuildCurves3d(spine);

    const double crest = trapezoid ? pitch * 0.183 : pitch * 0.08;
    const double root = trapezoid ? pitch * 0.317 : pitch * 0.43;
    const double extra = (core_r - in_r) * ((root - crest) / std::max(1e-6, R - core_r));
    const double root_in = std::min(pitch * 0.49, root + extra);
    const TopoDS_Wire prof = poly_wire({gp_Pnt(in_r, 0, z0 - root_in), gp_Pnt(R, 0, z0 - crest), gp_Pnt(R, 0, z0 + crest), gp_Pnt(in_r, 0, z0 + root_in)});

    BRepOffsetAPI_MakePipeShell pipe(spine);
    const TopoDS_Wire aux = BRepBuilderAPI_MakeWire(BRepBuilderAPI_MakeEdge(gp_Pnt(0, 0, z0), gp_Pnt(0, 0, z0 + turns * pitch)).Edge()).Wire();
    pipe.SetMode(aux, true, BRepFill_NoContact);
    pipe.Add(prof, false, false);
    pipe.Build();
    if (!pipe.IsDone()) throw std::runtime_error("螺紋建立失敗");
    pipe.MakeSolid();
    const TopoDS_Shape ridge = pipe.Shape();

    const TopoDS_Shape core = moved_z(BRepPrimAPI_MakeCylinder(core_r, h + 2 * pitch).Shape(), -pitch);
    TopoDS_Shape clip;
    if (lead_in && h > depth * 2.5) {
        const double c = std::min(depth * 1.15, h * 0.2);
        const TopoDS_Wire w = poly_wire({gp_Pnt(0, 0, 0), gp_Pnt(core_r, 0, 0), gp_Pnt(R + 0.5, 0, c), gp_Pnt(R + 0.5, 0, h - c), gp_Pnt(core_r, 0, h), gp_Pnt(0, 0, h)});
        BRepBuilderAPI_MakeFace f(w, true);
        if (!f.IsDone()) throw std::runtime_error("斷面建立失敗");
        clip = BRepPrimAPI_MakeRevol(f.Face(), gp_Ax1(gp_Pnt(0, 0, 0), gp_Dir(0, 0, 1)), M_PI * 2, false).Shape();
    } else {
        clip = BRepPrimAPI_MakeCylinder(R + 0.5, h).Shape();
    }
    BRepAlgoAPI_Fuse fuse(core, ridge);
    if (!fuse.IsDone()) throw std::runtime_error("螺紋合併失敗");
    BRepAlgoAPI_Common common(fuse.Shape(), clip);
    if (!common.IsDone()) throw std::runtime_error("螺紋裁切失敗");
    return common.Shape();
}

} // namespace

// kind：0 box(w,d,h) 1 sphere(r) 2 cylinder(r,h) 3 cone(r1,r2,h) 4 torus(R,r) 5 wedge(w,d,h)
//       6 prism(n,r,h) 7 pyramid(n,r,h) 8 hemisphere(r) 9 thread。尺寸檢查在呼叫端。
std::unique_ptr<D123Shape> d123_prim(uint32_t kind, rust::Slice<const double> p) {
    switch (kind) {
    case 0: return wrap(BRepPrimAPI_MakeBox(gp_Pnt(-p[0] / 2, -p[1] / 2, 0), p[0], p[1], p[2]).Shape());
    case 1: return wrap(moved_z(BRepPrimAPI_MakeSphere(p[0]).Shape(), p[0]));
    case 2: return wrap(BRepPrimAPI_MakeCylinder(p[0], p[1]).Shape());
    case 3:
        if (std::abs(p[0] - p[1]) < 1e-9) return wrap(BRepPrimAPI_MakeCylinder(p[0], p[2]).Shape());
        return wrap(BRepPrimAPI_MakeCone(p[0], p[1], p[2]).Shape());
    case 4: return wrap(moved_z(BRepPrimAPI_MakeTorus(p[0], p[1]).Shape(), p[1]));
    case 5: {
        const double w = p[0], d = p[1], h = p[2];
        return wrap(prism_of(poly_wire({gp_Pnt(-w / 2, -d / 2, 0), gp_Pnt(w / 2, -d / 2, 0), gp_Pnt(-w / 2, -d / 2, h)}), gp_Vec(0, d, 0)));
    }
    case 6: return wrap(prism_of(ngon(static_cast<int>(p[0]), p[1]), gp_Vec(0, 0, p[2])));
    case 7: {
        BRepOffsetAPI_ThruSections ts(true, true, 1e-6);
        ts.AddWire(ngon(static_cast<int>(p[0]), p[1]));
        ts.AddVertex(BRepBuilderAPI_MakeVertex(gp_Pnt(0, 0, p[2])).Vertex());
        ts.Build();
        if (!ts.IsDone()) throw std::runtime_error("pyramid failed");
        return wrap(ts.Shape());
    }
    case 8: return wrap(BRepPrimAPI_MakeSphere(p[0], 0.0, M_PI / 2).Shape());
    case 9: return wrap(thread_solid(p));
    default: throw std::runtime_error("unknown primitive");
    }
}

std::unique_ptr<D123Shape> d123_from_solids(const std::vector<TopoDS_Solid>& solids) {
    if (solids.empty()) throw std::runtime_error("no solid");
    if (solids.size() == 1) return wrap(solids[0]);
    BRep_Builder b;
    TopoDS_Compound c;
    b.MakeCompound(c);
    for (const auto& s : solids) b.Add(c, s);
    return wrap(c);
}

std::unique_ptr<D123Shape> d123_clone(const D123Shape& s) { return std::make_unique<D123Shape>(D123Shape{s.shape}); }

// m：4x4 column-major。旋轉×等比（含鏡射）用 gp_Trsf，其餘（非等比）用 GTransform。
std::unique_ptr<D123Shape> d123_transform(const D123Shape& s, rust::Slice<const double> m) {
    bool identity = true;
    for (int i = 0; i < 16; i++)
        if (std::abs(m[i] - (i % 5 == 0 ? 1.0 : 0.0)) > 1e-12) identity = false;
    if (identity) return wrap(s.shape);
    double len[3];
    for (int j = 0; j < 3; j++) len[j] = std::sqrt(m[j * 4] * m[j * 4] + m[j * 4 + 1] * m[j * 4 + 1] + m[j * 4 + 2] * m[j * 4 + 2]);
    const double k = len[0];
    bool similar = k >= 1e-12;
    for (int i = 0; similar && i < 3; i++) if (std::abs(len[i] - k) > 1e-9 * std::max(1.0, k)) similar = false;
    for (int i = 0; similar && i < 3; i++) {
        const int a = i == 2 ? 1 : 0, b = i == 0 ? 1 : 2;
        const double d = m[a * 4] * m[b * 4] + m[a * 4 + 1] * m[b * 4 + 1] + m[a * 4 + 2] * m[b * 4 + 2];
        if (std::abs(d) > 1e-9 * k * k) similar = false;
    }
    if (similar) {
        gp_Trsf t;
        t.SetValues(m[0], m[4], m[8], m[12], m[1], m[5], m[9], m[13], m[2], m[6], m[10], m[14]);
        return wrap(BRepBuilderAPI_Transform(s.shape, t, true).Shape());
    }
    gp_GTrsf g;
    for (int r = 0; r < 3; r++)
        for (int c = 0; c < 3; c++) g.SetValue(r + 1, c + 1, m[c * 4 + r]);
    g.SetTranslationPart(gp_XYZ(m[12], m[13], m[14]));
    BRepBuilderAPI_GTransform op(s.shape, g, true);
    if (!op.IsDone()) throw std::runtime_error("scale failed");
    return wrap(op.Shape());
}

// op：0 聯集 1 差集 2 交集（和 kernel.ts boolPair 相同）
std::unique_ptr<D123Shape> d123_bool(uint32_t op, const D123Shape& a, const D123Shape& b) {
    const bool heavy = count(a.shape, TopAbs_FACE) > HEAVY_FACES || count(b.shape, TopAbs_FACE) > HEAVY_FACES;
    std::unique_ptr<BRepAlgoAPI_BooleanOperation> algo;
    if (op == 0) algo = std::make_unique<BRepAlgoAPI_Fuse>();
    else if (op == 1) algo = std::make_unique<BRepAlgoAPI_Cut>();
    else algo = std::make_unique<BRepAlgoAPI_Common>();
    TopTools_ListOfShape args, tools;
    args.Append(a.shape);
    tools.Append(b.shape);
    algo->SetArguments(args);
    algo->SetTools(tools);
    if (heavy) algo->SetCheckInverted(false);
    algo->SetRunParallel(false);
    algo->Build();
    if (!algo->IsDone() || algo->HasErrors()) throw std::runtime_error("boolean failed");
    const TopoDS_Shape raw = algo->Shape();
    if (heavy) return wrap(raw);
    // 合併共面的面；合併後體積或實體數改變就保留原結果
    try {
        ShapeUpgrade_UnifySameDomain u(raw, true, true, false);
        u.Build();
        const TopoDS_Shape unified = u.Shape();
        const double v0 = plain_volume(raw), v1 = plain_volume(unified);
        if (std::abs(v1 - v0) <= 1e-6 * std::max(1.0, std::abs(v0)) && count(unified, TopAbs_SOLID) == count(raw, TopAbs_SOLID))
            return wrap(unified);
    } catch (const std::exception&) {
    }
    return wrap(raw);
}

std::unique_ptr<D123Shape> d123_compound_new() {
    BRep_Builder b;
    TopoDS_Compound c;
    b.MakeCompound(c);
    return wrap(c);
}

void d123_compound_add(D123Shape& c, const D123Shape& s) { BRep_Builder().Add(c.shape, s.shape); }

uint32_t d123_count_faces(const D123Shape& s) { return count(s.shape, TopAbs_FACE); }
uint32_t d123_count_solids(const D123Shape& s) { return count(s.shape, TopAbs_SOLID); }

bool d123_bbox(const D123Shape& s, bool optimal, rust::Slice<double> out) {
    Bnd_Box box;
    if (optimal) BRepBndLib::AddOptimal(s.shape, box, false, false);
    else BRepBndLib::Add(s.shape, box, false);
    if (box.IsVoid() || out.size() < 6) return false;
    box.Get(out[0], out[1], out[2], out[3], out[4], out[5]);
    return true;
}

// 自適應積分：非等比縮放（轉成 NURBS）後，預設積分會差到 0.86%
double d123_volume(const D123Shape& s) {
    GProp_GProps p;
    BRepGProp::VolumeProperties(s.shape, p, 1e-6, false);
    return p.Mass();
}

D123Mesh d123_shape_mesh(const D123Shape& s, double linear, double angular, bool check_planes) {
    return d123_mesh_of(s.shape, linear, angular, check_planes);
}

// 單一產品、多個實體（顏色在畫面端用 stepColors.ts 寫入）
rust::Vec<uint8_t> d123_write_step(const D123Shape& s) {
    STEPControl_Writer w; // 先建立寫檔器，靜態參數才會註冊
    Interface_Static::SetIVal("write.step.assembly", 0);
    if (w.Transfer(s.shape, STEPControl_AsIs) != IFSelect_RetDone) throw std::runtime_error("STEP transfer failed");
    std::ostringstream os;
    if (w.WriteStream(os) != IFSelect_RetDone) throw std::runtime_error("STEP write failed");
    const std::string text = os.str();
    rust::Vec<uint8_t> out;
    out.reserve(text.size());
    for (const char ch : text) out.push_back(static_cast<uint8_t>(ch));
    return out;
}

// ==================== 特徵（比照 V15 src/geom/features.ts） ====================

namespace {

std::vector<TopoDS_Face> faces_of(const TopoDS_Shape& s) {
    std::vector<TopoDS_Face> out;
    for (TopExp_Explorer ex(s, TopAbs_FACE); ex.More(); ex.Next()) out.push_back(TopoDS::Face(ex.Current()));
    return out;
}

double area_of(const TopoDS_Shape& s) {
    GProp_GProps p;
    BRepGProp::SurfaceProperties(s, p, false, false);
    return std::abs(p.Mass());
}

/** 失敗時回傳空面 */
TopoDS_Face face_from_wire(const TopoDS_Wire& w) {
    try {
        BRepBuilderAPI_MakeFace f(w, true);
        if (f.IsDone()) return f.Face();
    } catch (const Standard_Failure&) {
    }
    return TopoDS_Face();
}

TopoDS_Edge curve_edge(const occ::handle<Geom_Curve>& c) {
    BRepBuilderAPI_MakeEdge mk(c);
    if (!mk.IsDone()) throw std::runtime_error("草圖曲線建立失敗");
    return mk.Edge();
}

// 圖元編碼（畫面端 src/geom/profile.ts）：迴圈數、每個迴圈的曲線數、每條曲線＝種類＋參數
//   0 直線 ax ay bx by；1 圓 cx cy r；2 圓弧 三點 x y；3 橢圓 cx cy rx ry cos sin（rx ≥ ry）；4 三次貝茲 四點 x y
std::vector<TopoDS_Wire> loop_wires(rust::Slice<const double> d) {
    size_t at = 0;
    auto next = [&]() -> double {
        if (at >= d.size()) throw std::runtime_error("草圖資料長度不足");
        return d[at++];
    };
    auto pnt = [&]() {
        const double x = next(), y = next();
        return gp_Pnt(x, y, 0);
    };
    std::vector<TopoDS_Wire> out;
    const int loops = static_cast<int>(next());
    for (int l = 0; l < loops; l++) {
        const int curves = static_cast<int>(next());
        BRepBuilderAPI_MakeWire mw;
        for (int i = 0; i < curves; i++) {
            const int kind = static_cast<int>(next());
            if (kind == 0) {
                const gp_Pnt a = pnt(), b = pnt();
                mw.Add(BRepBuilderAPI_MakeEdge(a, b).Edge());
            } else if (kind == 1) {
                const gp_Pnt c = pnt();
                const double r = next();
                mw.Add(BRepBuilderAPI_MakeEdge(gp_Circ(gp_Ax2(c, gp_Dir(0, 0, 1)), r)).Edge());
            } else if (kind == 2) {
                const gp_Pnt a = pnt(), b = pnt(), c = pnt();
                GC_MakeArcOfCircle mk(a, b, c);
                if (!mk.IsDone()) throw std::runtime_error("草圖圓弧建立失敗");
                mw.Add(curve_edge(mk.Value()));
            } else if (kind == 3) {
                const gp_Pnt c = pnt();
                const double rx = next(), ry = next(), cs = next(), sn = next();
                const gp_Ax2 ax(c, gp_Dir(0, 0, 1), gp_Dir(cs, sn, 0));
                if (std::abs(rx - ry) < 1e-9) mw.Add(BRepBuilderAPI_MakeEdge(gp_Circ(ax, rx)).Edge());
                else mw.Add(BRepBuilderAPI_MakeEdge(gp_Elips(ax, rx, ry)).Edge());
            } else if (kind == 4) {
                TColgp_Array1OfPnt poles(1, 4);
                for (int k = 1; k <= 4; k++) poles.SetValue(k, pnt());
                mw.Add(curve_edge(new Geom_BezierCurve(poles)));
            } else {
                throw std::runtime_error("未知的草圖曲線");
            }
        }
        if (mw.IsDone()) out.push_back(mw.Wire());
    }
    return out;
}

struct Region {
    TopoDS_Face face;
    double area;
    double point[2];
    std::vector<float> tris; // x,y 交錯，每 6 個數字一個三角形
};

std::vector<Region> build_regions(rust::Slice<const double> d) {
    std::vector<std::pair<double, TopoDS_Face>> loop_faces;
    for (const auto& w : loop_wires(d)) {
        const TopoDS_Face f = face_from_wire(w);
        if (f.IsNull()) continue;
        const double a = area_of(f);
        if (a > 1e-9) loop_faces.emplace_back(a, f);
    }
    std::stable_sort(loop_faces.begin(), loop_faces.end(), [](const auto& x, const auto& y) { return x.first > y.first; });
    std::vector<TopoDS_Face> cells, prev;
    auto keep = [](const TopoDS_Shape& s, std::vector<TopoDS_Face>& into) {
        for (const auto& f : faces_of(s))
            if (area_of(f) > 1e-7) into.push_back(f);
    };
    for (const auto& item : loop_faces) {
        const TopoDS_Face& F = item.second;
        std::vector<TopoDS_Face> next;
        for (const auto& c : cells) {
            keep(BRepAlgoAPI_Common(c, F).Shape(), next);
            keep(BRepAlgoAPI_Cut(c, F).Shape(), next);
        }
        std::vector<TopoDS_Face> rest{F};
        for (const auto& p : prev) {
            std::vector<TopoDS_Face> r2;
            for (const auto& r : rest) keep(BRepAlgoAPI_Cut(r, p).Shape(), r2);
            rest.swap(r2);
        }
        next.insert(next.end(), rest.begin(), rest.end());
        cells.swap(next);
        prev.push_back(F);
    }
    std::vector<Region> out;
    for (const auto& face : cells) {
        const D123Mesh m = d123_mesh_of(face, 0.05, 0.2, true);
        Region r{face, area_of(face), {0, 0}, {}};
        double best = -1;
        for (size_t t = 0; t + 2 < m.indices.size(); t += 3) {
            double P[3][2];
            for (int j = 0; j < 3; j++)
                for (int c = 0; c < 2; c++) {
                    P[j][c] = m.positions[m.indices[t + j] * 3 + c];
                    r.tris.push_back(m.positions[m.indices[t + j] * 3 + c]);
                }
            const double a = std::abs((P[1][0] - P[0][0]) * (P[2][1] - P[0][1]) - (P[2][0] - P[0][0]) * (P[1][1] - P[0][1])) / 2;
            if (a > best) {
                best = a;
                for (int c = 0; c < 2; c++) r.point[c] = (P[0][c] + P[1][c] + P[2][c]) / 3;
            }
        }
        out.push_back(std::move(r));
    }
    return out;
}

bool region_contains(const std::vector<float>& t, double px, double py) {
    for (size_t i = 0; i + 5 < t.size(); i += 6) {
        auto side = [&](double ax, double ay, double bx, double by) { return (bx - ax) * (py - ay) - (by - ay) * (px - ax); };
        const double d1 = side(t[i], t[i + 1], t[i + 2], t[i + 3]), d2 = side(t[i + 2], t[i + 3], t[i + 4], t[i + 5]), d3 = side(t[i + 4], t[i + 5], t[i], t[i + 1]);
        const bool neg = d1 < -1e-9 || d2 < -1e-9 || d3 < -1e-9, pos = d1 > 1e-9 || d2 > 1e-9 || d3 > 1e-9;
        if (!(neg && pos)) return true;
    }
    return false;
}

TopoDS_Face region_face(rust::Slice<const double> d, double px, double py) {
    const std::vector<Region> rs = build_regions(d);
    if (rs.empty()) throw std::runtime_error("草圖中沒有封閉的輪廓");
    for (const auto& r : rs)
        if (region_contains(r.tris, px, py)) return r.face;
    throw std::runtime_error("找不到所選的草圖區域");
}

TopoDS_Shape translated(const TopoDS_Shape& s, const gp_Vec& v) {
    gp_Trsf t;
    t.SetTranslation(v);
    return BRepBuilderAPI_Transform(s, t, true).Shape();
}

/** 平面輪廓的偏移：grow=true 放大、false 縮小（尖角保持尖角） */
TopoDS_Wire offset_wire(const TopoDS_Wire& w, double delta, bool grow) {
    const TopoDS_Face base = face_from_wire(w);
    const double a0 = base.IsNull() ? 0 : area_of(base);
    for (const double v : {delta, -delta}) {
        try {
            BRepOffsetAPI_MakeOffset mo(w, GeomAbs_Intersection, false);
            mo.Perform(v, 0);
            if (!mo.IsDone()) continue;
            TopExp_Explorer ex(mo.Shape(), TopAbs_WIRE);
            if (!ex.More()) continue;
            const TopoDS_Wire r = TopoDS::Wire(ex.Current());
            const TopoDS_Face f = face_from_wire(r);
            if (f.IsNull()) continue;
            const double a = area_of(f);
            if ((grow && a > a0) || (!grow && a < a0)) return r;
        } catch (const Standard_Failure&) {
        }
    }
    throw std::runtime_error("拔模角度太大：輪廓縮到消失了，請減小角度或距離");
}

TopoDS_Shape loft(const TopoDS_Wire& w0, const TopoDS_Shape& w1) {
    BRepOffsetAPI_ThruSections ts(true, true, 1e-6);
    ts.AddWire(w0);
    ts.AddWire(TopoDS::Wire(w1));
    ts.Build();
    if (!ts.IsDone()) throw std::runtime_error("拔模擠出失敗");
    return ts.Shape();
}

/** 平面的朝外法線。旋轉成形的端面、鏡射後的面可能是左手座標（!Direct），參數面法線和 Axis() 相反，要再翻一次 */
gp_Vec plane_normal(const BRepAdaptor_Surface& ad, const TopoDS_Face& face) {
    const gp_Pln pln = ad.Plane();
    gp_Vec n(pln.Axis().Direction());
    if (!pln.Position().Direct()) n.Reverse();
    if (face.Orientation() == TopAbs_REVERSED) n.Reverse();
    return n;
}

/** 由平面面沿 n 方向擠出 dist；draft>0 時往內收 */
TopoDS_Shape prism_from_face(const TopoDS_Face& face, const gp_Vec& n, double dist, double draft) {
    if (std::abs(dist) < 1e-9) throw std::runtime_error("擠出距離不可為 0");
    const gp_Vec v = n * dist;
    if (draft == 0) return BRepPrimAPI_MakePrism(face, v, false, true).Shape();
    if (std::abs(draft) >= 89) throw std::runtime_error("拔模角度必須介於 -89° 到 89° 之間");
    const double delta = std::abs(dist) * std::tan(std::abs(draft) * M_PI / 180);
    const bool shrink = draft > 0;
    std::vector<std::pair<double, TopoDS_Wire>> wires;
    for (TopExp_Explorer ex(face, TopAbs_WIRE); ex.More(); ex.Next()) {
        const TopoDS_Wire w = TopoDS::Wire(ex.Current());
        const TopoDS_Face f = face_from_wire(w);
        wires.emplace_back(f.IsNull() ? area_of(w) : area_of(f), w);
    }
    if (wires.empty()) throw std::runtime_error("拔模擠出失敗");
    std::stable_sort(wires.begin(), wires.end(), [](const auto& x, const auto& y) { return x.first > y.first; });
    TopoDS_Shape solid = loft(wires[0].second, translated(offset_wire(wires[0].second, delta, !shrink), v));
    for (size_t i = 1; i < wires.size(); i++) {
        const TopoDS_Shape hole = loft(wires[i].second, translated(offset_wire(wires[i].second, delta, shrink), v));
        solid = BRepAlgoAPI_Cut(solid, hole).Shape();
    }
    return solid;
}

TopoDS_Shape thick(const TopoDS_Shape& base, const TopTools_ListOfShape& faces, double offset) {
    BRepOffsetAPI_MakeThickSolid mt;
    mt.MakeThickSolidByJoin(base, faces, offset, 1e-3, BRepOffset_Skin, true, false, GeomAbs_Intersection, false);
    return mt.Shape();
}

/** 整個實體等距偏移（尖角保持尖角） */
TopoDS_Shape offset_shape(const TopoDS_Shape& base, double offset) {
    try {
        BRepOffsetAPI_MakeOffsetShape mo;
        mo.PerformByJoin(base, offset, 1e-3, BRepOffset_Skin, true, false, GeomAbs_Intersection, false);
        const TopoDS_Shape s = mo.Shape();
        if (!s.IsNull()) return s;
    } catch (const Standard_Failure&) {
    }
    return thick(base, TopTools_ListOfShape(), offset); // 退而求其次：不移除任何面的加厚
}

bool is_solid_result(const TopoDS_Shape& s) { return !s.IsNull() && plain_volume(s) > 1e-9 && count(s, TopAbs_SOLID) >= 1; }

std::string num(double v) {
    std::ostringstream os;
    os << v;
    return os.str();
}

} // namespace

// 回傳：區域數，每個區域＝面積、區域內一點 x y、三角形數 m、m×6 個座標
rust::Vec<double> d123_regions(rust::Slice<const double> loops) {
    const std::vector<Region> rs = build_regions(loops);
    rust::Vec<double> out;
    out.push_back(static_cast<double>(rs.size()));
    for (const auto& r : rs) {
        out.push_back(r.area);
        out.push_back(r.point[0]);
        out.push_back(r.point[1]);
        out.push_back(static_cast<double>(r.tris.size() / 6));
        for (const float v : r.tris) out.push_back(v);
    }
    return out;
}

std::unique_ptr<D123Shape> d123_extrude(rust::Slice<const double> loops, double px, double py, double dist, double draft) {
    return wrap(prism_from_face(region_face(loops, px, py), gp_Vec(0, 0, 1), dist, draft));
}

// axis＝軸上一點、方向（6 個數字）
std::unique_ptr<D123Shape> d123_revolve(rust::Slice<const double> loops, double px, double py, rust::Slice<const double> axis, double angle) {
    if (axis.size() != 6) throw std::runtime_error("旋轉軸資料不正確");
    const TopoDS_Face face = region_face(loops, px, py);
    const gp_Ax1 ax(gp_Pnt(axis[0], axis[1], axis[2]), gp_Dir(axis[3], axis[4], axis[5]));
    const double ang = std::max(-360.0, std::min(360.0, angle));
    if (std::abs(ang) < 1e-6) throw std::runtime_error("旋轉角度不可為 0");
    const bool full = std::abs(std::abs(ang) - 360) < 1e-9;
    const auto mk = full ? std::make_unique<BRepPrimAPI_MakeRevol>(face, ax, true)
                         : std::make_unique<BRepPrimAPI_MakeRevol>(face, ax, ang * M_PI / 180, true);
    if (!mk->IsDone()) throw std::runtime_error("旋轉成形失敗：旋轉軸可能穿過輪廓"); // OCCT 檢查到輪廓與軸相交
    const TopoDS_Shape s = mk->Shape();
    if (!(std::abs(plain_volume(s)) > 1e-9)) throw std::runtime_error("旋轉成形失敗：旋轉軸可能穿過輪廓");
    return wrap(s);
}

// outward＝false：0.40.7 以前的檔案，左手座標的面維持當時（相反）的方向
std::unique_ptr<D123Shape> d123_face_extrude(const D123Shape& base, uint32_t index, double dist, double draft, bool outward) {
    const std::vector<TopoDS_Face> faces = faces_of(base.shape);
    if (index >= faces.size()) throw std::runtime_error("找不到所選的面");
    const TopoDS_Face& face = faces[index];
    BRepAdaptor_Surface ad(face, true);
    if (ad.GetType() != GeomAbs_Plane) throw std::runtime_error("只能按壓／拉伸平面");
    gp_Vec n = plane_normal(ad, face);
    if (!outward && !ad.Plane().Position().Direct()) n.Reverse();
    return wrap(prism_from_face(face, n, dist, draft));
}

std::unique_ptr<D123Shape> d123_blend(const D123Shape& base, rust::Slice<const uint32_t> edges, double v, bool chamfer) {
    const std::string word = chamfer ? "倒角距離" : "圓角半徑";
    if (!(v > 0)) throw std::runtime_error(word + "必須大於 0");
    TopTools_IndexedMapOfShape map; // 走訪順序、重複判斷和 V15 edgeList 相同
    TopExp::MapShapes(base.shape, TopAbs_EDGE, map);
    for (const uint32_t i : edges)
        if (i >= static_cast<uint32_t>(map.Extent())) throw std::runtime_error("找不到所選的邊");
    const std::string fail = word + " " + num(v) + " mm 太大：比相鄰的邊或面還寬，無法建立。請改小一點（模型保持原狀）";
    TopoDS_Shape res;
    try {
        std::unique_ptr<BRepFilletAPI_LocalOperation> mk;
        if (chamfer) {
            auto c = std::make_unique<BRepFilletAPI_MakeChamfer>(base.shape);
            for (const uint32_t i : edges) c->Add(v, TopoDS::Edge(map(static_cast<int>(i) + 1)));
            mk = std::move(c);
        } else {
            auto f = std::make_unique<BRepFilletAPI_MakeFillet>(base.shape, ChFi3d_Rational);
            for (const uint32_t i : edges) f->Add(v, TopoDS::Edge(map(static_cast<int>(i) + 1)));
            mk = std::move(f);
        }
        mk->Build();
        if (!mk->IsDone()) throw std::runtime_error(fail);
        res = mk->Shape();
    } catch (const Standard_Failure&) {
        throw std::runtime_error(fail);
    }
    if (!is_solid_result(res)) throw std::runtime_error(word + " " + num(v) + " mm 太大，無法建立（模型保持原狀）");
    // OCCT 8：圓角互相重疊時可能照樣回傳壞掉的實體（V15 的核心則是失敗）。原本就不合格的匯入檔不在此限
    if (!BRepCheck_Analyzer(res).IsValid() && BRepCheck_Analyzer(base.shape).IsValid()) throw std::runtime_error(fail);
    return wrap(res);
}

// dir：0 向內 1 向外 2 兩側
std::unique_ptr<D123Shape> d123_shell(const D123Shape& base, rust::Slice<const uint32_t> faces, double t, uint32_t dir) {
    if (!(t > 0)) throw std::runtime_error("薄殼厚度必須大於 0");
    const std::vector<TopoDS_Face> all = faces_of(base.shape);
    TopTools_ListOfShape list;
    for (const uint32_t i : faces) {
        if (i >= all.size()) throw std::runtime_error("找不到所選的面");
        list.Append(all[i]);
    }
    const std::string fail = "薄殼厚度 " + num(t) + " mm 無法建立：可能比物體最薄處還厚（模型保持原狀）";
    TopoDS_Shape res;
    try {
        if (faces.empty()) { // 不開口：整個實體抽成中空
            const TopoDS_Shape outer = dir == 0 ? base.shape : offset_shape(base.shape, dir == 1 ? t : t / 2);
            const TopoDS_Shape inner = dir == 1 ? base.shape : offset_shape(base.shape, dir == 0 ? -t : -t / 2);
            res = BRepAlgoAPI_Cut(outer, inner).Shape();
        } else if (dir == 2) {
            res = BRepAlgoAPI_Fuse(thick(base.shape, list, -t / 2), thick(base.shape, list, t / 2)).Shape();
        } else {
            res = thick(base.shape, list, dir == 0 ? -t : t);
        }
    } catch (const Standard_Failure&) {
        throw std::runtime_error(fail);
    }
    if (!is_solid_result(res)) throw std::runtime_error(fail);
    // OCCT 8：向內厚到挖不出空腔時會原樣回傳實體（V15 的核心則是失敗）
    if (!faces.empty() && dir == 0 && plain_volume(res) >= plain_volume(base.shape) * (1 - 1e-9)) throw std::runtime_error(fail);
    return wrap(res);
}

// ==================== 畫面網格與破面備援（比照 V15 kernel.ts mesh／remeshFace／polygonFace） ====================

namespace {

bool is_planar(const TopoDS_Face& f) { return BRepAdaptor_Surface(f, true).GetType() == GeomAbs_Plane; }

double triangulated_area(const TopoDS_Face& face) {
    TopLoc_Location loc;
    const occ::handle<Poly_Triangulation>& t = BRep_Tool::Triangulation(face, loc);
    if (t.IsNull()) return 0;
    const gp_Trsf trsf = loc.Transformation();
    double area = 0;
    for (int i = 1; i <= t->NbTriangles(); i++) {
        int a, b, c;
        t->Triangle(i).Get(a, b, c);
        const gp_Pnt p = t->Node(a).Transformed(trsf), q = t->Node(b).Transformed(trsf), r = t->Node(c).Transformed(trsf);
        area += gp_Vec(p, q).Crossed(gp_Vec(p, r)).Magnitude() * 0.5;
    }
    return area;
}

/** 對單一面換不同的精度重新網格化，保留面積最接近精確面積的結果；沒有更好就還原原精度 */
void remesh_face(const TopoDS_Face& face, double lin, double ang, double exact, double current) {
    // 前 3 組很快；後 3 組（角度 0.02）單一面可能要 5～10 秒，只在前面都差超過 5% 時才試
    const double tries[][2] = { {lin, 0.1}, {lin / 4, 0.05}, {lin / 16, 0.05}, {lin, 0.02}, {lin / 4, 0.02}, {lin / 2, 0.02} };
    auto run = [&](double l, double a) {
        BRepTools::Clean(face);
        BRepMesh_IncrementalMesh m(face, std::max(l, 1e-5), false, a, false);
    };
    int best = -1;
    double best_area = 0;
    for (int i = 0; i < 6; i++) {
        if (i == 3 && best >= 0 && std::abs(exact - best_area) <= 0.05 * exact) break;
        try { run(tries[i][0], tries[i][1]); } catch (const Standard_Failure&) { continue; }
        const double area = triangulated_area(face);
        if (area > 0 && (best < 0 || std::abs(exact - area) < std::abs(exact - best_area))) { best = i; best_area = area; }
        if (best >= 0 && std::abs(exact - best_area) <= 0.02 * exact) break;
    }
    try {
        if (best < 0 || std::abs(exact - best_area) >= std::abs(exact - current)) run(lin, ang);
        else run(tries[best][0], tries[best][1]);
    } catch (const Standard_Failure&) {
    }
}

/** 邊上等參數取 n 點（順著邊在線框裡的走向） */
std::vector<gp_Pnt> sample_edge(const TopoDS_Edge& e, int n) {
    BRepAdaptor_Curve c(e);
    const double t0 = c.FirstParameter(), t1 = c.LastParameter();
    std::vector<gp_Pnt> seg;
    for (int i = 0; i < n; i++) seg.push_back(c.Value(t0 + ((t1 - t0) * i) / (n - 1)));
    if (e.Orientation() == TopAbs_REVERSED) std::reverse(seg.begin(), seg.end());
    return seg;
}

double chord_of(const TopoDS_Edge& e) {
    BRepAdaptor_Curve c(e);
    return c.Value(c.FirstParameter()).Distance(c.Value(c.LastParameter()));
}

bool is_line(const TopoDS_Edge& e) { return BRepAdaptor_Curve(e).GetType() == GeomAbs_Line; }

TopoDS_Wire closed_polygon(const std::vector<gp_Pnt>& pts) {
    BRepBuilderAPI_MakePolygon poly;
    for (const auto& p : pts) poly.Add(p);
    poly.Close();
    return poly.Wire();
}

/** 網格化失敗的平面：邊界取樣成多邊形重建一個只含直線邊的平面並網格化（僅供顯示）。失敗回傳空面 */
TopoDS_Face polygon_face(const TopoDS_Face& face, double lin) {
    try {
        if (!is_planar(face)) return TopoDS_Face();
        const TopoDS_Wire outer = BRepTools::OuterWire(face);
        std::vector<std::vector<gp_Pnt>> loops;
        int outer_at = -1;
        for (TopExp_Explorer we(face, TopAbs_WIRE); we.More(); we.Next()) {
            const TopoDS_Wire w = TopoDS::Wire(we.Current());
            std::vector<gp_Pnt> pts;
            for (BRepTools_WireExplorer ex(w, face); ex.More(); ex.Next()) {
                const TopoDS_Edge e = ex.Current();
                int n = 2;
                if (!is_line(e)) n = static_cast<int>(std::max(4.0, std::min(80.0, std::ceil(std::max(chord_of(e), 1e-6) / std::max(lin * 4, 1e-4)))));
                for (const auto& p : sample_edge(e, n))
                    if (pts.empty() || p.Distance(pts.back()) > 1e-9) pts.push_back(p);
            }
            while (pts.size() > 1 && pts.front().Distance(pts.back()) < 1e-9) pts.pop_back();
            if (pts.size() >= 3) {
                if (outer_at < 0 && w.IsSame(outer)) outer_at = static_cast<int>(loops.size());
                loops.push_back(std::move(pts));
            }
        }
        if (loops.empty()) return TopoDS_Face();
        const size_t o = outer_at < 0 ? 0 : static_cast<size_t>(outer_at);
        BRepBuilderAPI_MakeFace mk(closed_polygon(loops[o]), true);
        if (!mk.IsDone()) return TopoDS_Face();
        for (size_t i = 0; i < loops.size(); i++)
            if (i != o) mk.Add(closed_polygon(loops[i]));
        TopoDS_Face f = mk.Face();
        try {
            ShapeFix_Face fix(f);
            fix.Perform();
            f = fix.Face();
        } catch (const Standard_Failure&) {
        }
        BRepMesh_IncrementalMesh m(f, lin, false, 0.25, false);
        return f;
    } catch (const Standard_Failure&) {
        return TopoDS_Face();
    }
}

} // namespace

D123Mesh d123_mesh_of(const TopoDS_Shape& shape, double linear, double angular, bool check_planes) {
    D123Mesh result;
    result.bad_faces = 0;
    result.repaired_faces = 0;
    result.success = false;
    IMeshTools_Parameters params;
    params.Deflection = linear;
    params.Angle = angular;
    params.Relative = false;
    params.InParallel = true;
    params.InternalVerticesMode = true;
    params.ControlSurfaceDeflection = true;
    BRepMesh_IncrementalMesh mesher(shape, params);
    if (!mesher.IsDone()) return result;

    // 沒有產生網格的面：單獨換精度重試（OCCT 網格化對參數敏感）；重型模型只做 2 次快速重試
    {
        const double fast_tries[][2] = { {1.0, 0.25}, {4.0, 0.5} };
        const double full_tries[][2] = { {1.0, 0.1}, {0.25, 0.1}, {0.25, 0.5}, {4.0, 0.5}, {0.0625, 0.05} };
        const size_t n_tries = check_planes ? 5 : 2;
        const auto* tries = check_planes ? full_tries : fast_tries;
        for (TopExp_Explorer ex(shape, TopAbs_FACE); ex.More(); ex.Next()) {
            const TopoDS_Face face = TopoDS::Face(ex.Current());
            TopLoc_Location loc;
            if (!BRep_Tool::Triangulation(face, loc).IsNull()) continue;
            for (size_t i = 0; i < n_tries; i++) {
                try {
                    BRepTools::Clean(face);
                    BRepMesh_IncrementalMesh retry(face, std::max(linear * tries[i][0], 1e-5), false, tries[i][1], false);
                    const occ::handle<Poly_Triangulation>& tr = BRep_Tool::Triangulation(face, loc);
                    if (!tr.IsNull() && tr->NbTriangles() > 0) break;
                } catch (const Standard_Failure&) {
                }
            }
        }
    }

    TopTools_IndexedMapOfShape edgeMap;
    TopExp::MapShapes(shape, TopAbs_EDGE, edgeMap);
    std::vector<std::vector<float>> perEdge(edgeMap.Extent());
    std::vector<char> done(edgeMap.Extent(), 0);
    uint32_t base = 0;

    for (TopExp_Explorer explorer(shape, TopAbs_FACE); explorer.More(); explorer.Next()) {
        const TopoDS_Face face = TopoDS::Face(explorer.Current());
        TopoDS_Face shown = face; // 備援時換成取樣多邊形的面
        bool broken = false;      // 修補前有問題（沒有網格，或平面面積明顯不足）
        double exact = 0;
        const bool planar = check_planes && is_planar(face);
        TopLoc_Location location;
        if (planar) {
            exact = area_of(face);
            double got = triangulated_area(face);
            if (exact > 1e-9 && got < 0.98 * exact) {
                broken = true;
                remesh_face(face, linear, angular, exact, got);
                got = triangulated_area(face);
            }
            if (exact > 1e-9 && std::abs(exact - got) > 0.02 * exact) {
                const TopoDS_Face alt = polygon_face(face, linear);
                if (!alt.IsNull() && triangulated_area(alt) > 0 && std::abs(exact - triangulated_area(alt)) < std::abs(exact - got)) shown = alt;
            }
        }
        if (BRep_Tool::Triangulation(shown, location).IsNull()) {
            broken = true;
            const TopoDS_Face alt = polygon_face(face, linear);
            if (!alt.IsNull() && !BRep_Tool::Triangulation(alt, location).IsNull()) shown = alt;
        }
        const bool fallback = !shown.IsSame(face);
        const occ::handle<Poly_Triangulation> tri = BRep_Tool::Triangulation(shown, location);
        if (!tri.IsNull()) BRepLib_ToolTriangulatedShape::ComputeNormals(shown, tri);
        if (tri.IsNull() || !tri->HasNormals() || tri->NbTriangles() == 0) {
            result.face_tris.push_back(0);
            result.bad_faces++;
            continue;
        }
        const gp_Trsf trsf = location.Transformation();
        const bool reversed = shown.Orientation() == TopAbs_REVERSED;
        const int nn = tri->NbNodes(), nt = tri->NbTriangles();
        std::vector<gp_Pnt> pts(nn);
        for (int i = 1; i <= nn; i++) {
            gp_Pnt p = tri->Node(i);
            p.Transform(trsf);
            pts[i - 1] = p;
            result.positions.push_back(static_cast<float>(p.X()));
            result.positions.push_back(static_cast<float>(p.Y()));
            result.positions.push_back(static_cast<float>(p.Z()));
            gp_Dir n = tri->Normal(i);
            n.Transform(trsf);
            if (reversed) n.Reverse();
            result.normals.push_back(static_cast<float>(n.X()));
            result.normals.push_back(static_cast<float>(n.Y()));
            result.normals.push_back(static_cast<float>(n.Z()));
        }
        for (int i = 1; i <= nt; i++) {
            int a, b, c;
            tri->Triangle(i).Get(a, b, c);
            if (reversed) std::swap(b, c);
            result.indices.push_back(base + a - 1);
            result.indices.push_back(base + b - 1);
            result.indices.push_back(base + c - 1);
        }
        result.face_tris.push_back(static_cast<uint32_t>(nt));
        base += nn;
        if (planar && exact > 1e-9 && triangulated_area(shown) < 0.98 * exact) result.bad_faces++;
        else if (broken) result.repaired_faces++;
        if (fallback) continue; // 取樣多邊形的面沒有對應的邊折線
        // 邊線：取第一個用到這條邊的面的三角網格節點（退化邊與接縫邊不畫）
        for (TopExp_Explorer ex(face, TopAbs_EDGE); ex.More(); ex.Next()) {
            const TopoDS_Edge edge = TopoDS::Edge(ex.Current());
            if (BRep_Tool::Degenerated(edge) || BRep_Tool::IsClosed(edge, face)) continue;
            const int k = edgeMap.FindIndex(edge) - 1;
            if (k < 0 || done[k]) continue;
            done[k] = 1;
            const occ::handle<Poly_PolygonOnTriangulation>& poly = BRep_Tool::PolygonOnTriangulation(edge, tri, location);
            if (poly.IsNull()) continue;
            for (int i = 1; i < poly->NbNodes(); i++) {
                const int n0 = poly->Node(i), n1 = poly->Node(i + 1);
                if (n0 < 1 || n0 > nn || n1 < 1 || n1 > nn) continue;
                for (const int node : { n0, n1 }) {
                    const gp_Pnt& p = pts[node - 1];
                    perEdge[k].push_back(static_cast<float>(p.X()));
                    perEdge[k].push_back(static_cast<float>(p.Y()));
                    perEdge[k].push_back(static_cast<float>(p.Z()));
                }
            }
        }
    }
    for (const auto& seg : perEdge) {
        result.edge_segs.push_back(static_cast<uint32_t>(seg.size() / 6));
        for (const float v : seg) result.edge_points.push_back(v);
    }
    BRepTools::Clean(shape);
    result.success = true;
    return result;
}

// ==================== 微調邊緣／端點（比照 V15 features.ts edgeTweak） ====================

namespace {

using Pts = std::vector<gp_Pnt>;

bool has_point(const Pts& list, const gp_Pnt& p) {
    for (const auto& q : list)
        if (p.Distance(q) < 1e-4) return true;
    return false;
}

Pts vertices_of(const TopoDS_Shape& s) {
    Pts out;
    for (TopExp_Explorer ex(s, TopAbs_VERTEX); ex.More(); ex.Next()) {
        const gp_Pnt p = BRep_Tool::Pnt(TopoDS::Vertex(ex.Current()));
        if (!has_point(out, p)) out.push_back(p);
    }
    return out;
}

Pts dedup_loop(const Pts& pts) {
    Pts out;
    for (const auto& p : pts)
        if (out.empty() || out.back().Distance(p) > 1e-6) out.push_back(p);
    while (out.size() > 1 && out.front().Distance(out.back()) <= 1e-6) out.pop_back();
    return out;
}

gp_XYZ newell_normal(const Pts& pts) {
    double x = 0, y = 0, z = 0;
    for (size_t i = 0; i < pts.size(); i++) {
        const gp_Pnt &a = pts[i], &b = pts[(i + 1) % pts.size()];
        x += (a.Y() - b.Y()) * (a.Z() + b.Z());
        y += (a.Z() - b.Z()) * (a.X() + b.X());
        z += (a.X() - b.X()) * (a.Y() + b.Y());
    }
    return gp_XYZ(x, y, z);
}

/** 投影到法向垂直平面上的 2D 座標 */
std::vector<std::array<double, 2>> flatten(const Pts& pts, const gp_XYZ& normal) {
    const gp_XYZ ref = std::abs(normal.X()) < 0.8 ? gp_XYZ(1, 0, 0) : gp_XYZ(0, 1, 0);
    gp_XYZ u = normal.Crossed(ref);
    const double len = u.Modulus();
    u.Divide(len > 0 ? len : 1);
    const gp_XYZ v = normal.Crossed(u);
    std::vector<std::array<double, 2>> out;
    for (const auto& p : pts) out.push_back({p.XYZ().Dot(u), p.XYZ().Dot(v)});
    return out;
}

double cross2(const std::array<double, 2>& o, const std::array<double, 2>& a, const std::array<double, 2>& b) {
    return (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0]);
}

bool self_crossing(const Pts& pts, const gp_XYZ& normal) {
    if (pts.size() < 4) return false;
    const auto q = flatten(pts, normal);
    const size_t n = q.size();
    for (size_t i = 0; i < n; i++) {
        for (size_t j = i + 2; j < n; j++) {
            if (i == 0 && j == n - 1) continue;
            const auto &a = q[i], &b = q[(i + 1) % n], &c = q[j], &d = q[(j + 1) % n];
            const double d1 = cross2(a, b, c), d2 = cross2(a, b, d), d3 = cross2(c, d, a), d4 = cross2(c, d, b);
            if (((d1 > 1e-7 && d2 < -1e-7) || (d1 < -1e-7 && d2 > 1e-7)) && ((d3 > 1e-7 && d4 < -1e-7) || (d3 < -1e-7 && d4 > 1e-7))) return true;
        }
    }
    return false;
}

/** 耳切三角化（索引三元組） */
std::vector<std::array<int, 3>> ear_clip(const Pts& pts, const gp_XYZ& normal) {
    const int count_pts = static_cast<int>(pts.size());
    if (count_pts < 3) return {};
    if (count_pts == 3) return {{0, 1, 2}};
    const auto p2 = flatten(pts, normal);
    double area2 = 0;
    for (int i = 0; i < count_pts; i++) area2 += p2[i][0] * p2[(i + 1) % count_pts][1] - p2[(i + 1) % count_pts][0] * p2[i][1];
    const bool ccw = area2 >= 0;
    std::vector<int> idx(count_pts);
    for (int i = 0; i < count_pts; i++) idx[i] = i;
    std::vector<std::array<int, 3>> tris;
    auto inside = [&](int p, int a, int b, int c) {
        const double c1 = cross2(p2[a], p2[b], p2[p]), c2 = cross2(p2[b], p2[c], p2[p]), c3 = cross2(p2[c], p2[a], p2[p]);
        return ccw ? (c1 >= -1e-9 && c2 >= -1e-9 && c3 >= -1e-9) : (c1 <= 1e-9 && c2 <= 1e-9 && c3 <= 1e-9);
    };
    long long guard = static_cast<long long>(count_pts) * count_pts;
    while (idx.size() > 3 && guard-- > 0) {
        bool clipped = false;
        const size_t n = idx.size();
        for (size_t k = 0; k < n; k++) {
            const int i0 = idx[(k + n - 1) % n], i1 = idx[k], i2 = idx[(k + 1) % n];
            const double cr = cross2(p2[i0], p2[i1], p2[i2]);
            if (ccw ? cr <= 1e-9 : cr >= -1e-9) continue;
            bool blocked = false;
            for (const int j : idx)
                if (j != i0 && j != i1 && j != i2 && inside(j, i0, i1, i2)) { blocked = true; break; }
            if (blocked) continue;
            tris.push_back({i0, i1, i2});
            idx.erase(idx.begin() + k);
            clipped = true;
            break;
        }
        if (!clipped) break;
    }
    if (idx.size() == 3) tris.push_back({idx[0], idx[1], idx[2]});
    else if (idx.size() > 3)
        for (size_t k = 1; k + 1 < idx.size(); k++) tris.push_back({idx[0], idx[k], idx[k + 1]});
    return tris;
}

TopoDS_Wire poly3_wire(const Pts& pts) {
    const Pts clean = dedup_loop(pts);
    if (clean.size() < 3) return TopoDS_Wire();
    BRepBuilderAPI_MakePolygon poly;
    for (const auto& p : clean) poly.Add(p);
    poly.Close();
    return poly.IsDone() ? poly.Wire() : TopoDS_Wire();
}

void add_triangle(std::vector<TopoDS_Shape>& out, const gp_Pnt& a, const gp_Pnt& b, const gp_Pnt& c) {
    if (gp_Vec(a, b).Crossed(gp_Vec(a, c)).Magnitude() < 1e-8) return;
    const TopoDS_Wire w = poly3_wire({a, b, c});
    if (w.IsNull()) return;
    const TopoDS_Face f = face_from_wire(w);
    if (!f.IsNull()) out.push_back(f);
}

double triangle_area(const gp_Pnt& a, const gp_Pnt& b, const gp_Pnt& c) { return 0.5 * gp_Vec(a, b).Crossed(gp_Vec(a, c)).Magnitude(); }

TopoDS_Shape solid_from_shell(const TopoDS_Shape& shell) {
    TopoDS_Shape so = BRepBuilderAPI_MakeSolid(TopoDS::Shell(shell)).Solid();
    try {
        ShapeFix_Solid fix(TopoDS::Solid(so));
        fix.Perform();
        so = fix.Solid();
    } catch (const Standard_Failure&) {
    }
    return so;
}

TopoDS_Shape compound_or_single(const std::vector<TopoDS_Shape>& list) {
    if (list.size() == 1) return list[0];
    BRep_Builder b;
    TopoDS_Compound c;
    b.MakeCompound(c);
    for (const auto& s : list) b.Add(c, s);
    return c;
}

struct Loop {
    bool outer;
    bool touched;
    TopoDS_Wire wire;
    Pts orig, moved;
};

/** 與 flatten 相同的投影基底（u、v 與 normal 構成右手系）。 */
void flatten_basis(const gp_XYZ& normal, gp_XYZ& u, gp_XYZ& v) {
    const gp_XYZ ref = std::abs(normal.X()) < 0.8 ? gp_XYZ(1, 0, 0) : gp_XYZ(0, 1, 0);
    u = normal.Crossed(ref);
    const double len = u.Modulus();
    u.Divide(len > 0 ? len : 1);
    v = normal.Crossed(u);
}

double signed_area2(const std::vector<std::array<double, 2>>& q) {
    double a = 0;
    for (size_t i = 0; i < q.size(); i++) {
        const auto& p = q[i];
        const auto& r = q[(i + 1) % q.size()];
        a += p[0] * r[1] - r[0] * p[1];
    }
    return a * 0.5;
}

/**
 * 扭曲（非共面）且帶孔的平面面重建：把移動後的外框與孔環投影到
 * 新法向平面，在投影平面上建帶孔平面面並用 OCCT 網格化三角化，
 * 再把每個網格節點抬回移動後的位置（邊界節點用原移動點、邊上
 * 節點線性內插、內部節點以邊界位移的反距離加權內插），逐三角形
 * 建平面面。未被選到的孔環維持原位置（圓孔仍是原圓、孔壁不變），
 * 被選到的孔環頂點已在 loops 的 moved 裡跟著移動，圓孔因此可變形。
 * 成功（至少建出一個三角形且投影面積吻合）回 true。
 */
bool add_twisted_face_with_holes(std::vector<TopoDS_Shape>& out, const std::vector<Loop>& loops, size_t outer_at, const gp_XYZ& normal) {
    gp_XYZ u, v;
    flatten_basis(normal, u, v);
    struct FlatLoop {
        Pts moved;
        std::vector<std::array<double, 2>> q;
    };
    std::vector<FlatLoop> flat;
    for (const auto& loop : loops) {
        if (loop.moved.size() < 3) return false;
        flat.push_back({loop.moved, flatten(loop.moved, normal)});
    }
    const double outer_area = signed_area2(flat[outer_at].q);
    if (std::abs(outer_area) < 1e-9) return false;
    double expect_area = std::abs(outer_area);
    for (size_t i = 0; i < flat.size(); i++) {
        if (i == outer_at) continue;
        const double hole_area = signed_area2(flat[i].q);
        if (std::abs(hole_area) < 1e-12) return false;
        expect_area -= std::abs(hole_area);
        // 孔環走向須與外框相反，MakeFace 才認得它是孔
        if ((hole_area > 0) == (outer_area > 0)) {
            std::reverse(flat[i].moved.begin(), flat[i].moved.end());
            std::reverse(flat[i].q.begin(), flat[i].q.end());
        }
    }
    if (expect_area <= 1e-9) return false;
    auto planar_pts = [&](const FlatLoop& loop) {
        Pts pts;
        for (const auto& q : loop.q) {
            const gp_XYZ p = u.Multiplied(q[0]) + v.Multiplied(q[1]);
            pts.push_back(gp_Pnt(p));
        }
        return pts;
    };
    const TopoDS_Wire ow = poly3_wire(planar_pts(flat[outer_at]));
    if (ow.IsNull()) return false;
    BRepBuilderAPI_MakeFace mk(ow, true);
    if (!mk.IsDone()) return false;
    for (size_t i = 0; i < flat.size(); i++) {
        if (i == outer_at) continue;
        const TopoDS_Wire hw = poly3_wire(planar_pts(flat[i]));
        if (hw.IsNull()) return false;
        mk.Add(hw);
    }
    TopoDS_Face face = mk.Face();
    try {
        ShapeFix_Face fix(face);
        fix.Perform();
        face = fix.Face();
    } catch (const Standard_Failure&) {
    }
    // 大撓度：直線邊不細分、內部盡量不加節點，三角化只受邊界約束
    double min_x = flat[outer_at].q[0][0], max_x = min_x, min_y = flat[outer_at].q[0][1], max_y = min_y;
    for (const auto& q : flat[outer_at].q) {
        min_x = std::min(min_x, q[0]); max_x = std::max(max_x, q[0]);
        min_y = std::min(min_y, q[1]); max_y = std::max(max_y, q[1]);
    }
    const double diag = std::hypot(max_x - min_x, max_y - min_y);
    try {
        BRepMesh_IncrementalMesh mesher(face, std::max(diag, 1.0), false, 0.5, false);
        if (!mesher.IsDone()) return false;
    } catch (const Standard_Failure&) {
        return false;
    }
    TopLoc_Location loc;
    const occ::handle<Poly_Triangulation>& tri = BRep_Tool::Triangulation(face, loc);
    if (tri.IsNull() || tri->NbTriangles() == 0 || tri->NbNodes() == 0) return false;
    const gp_Trsf trsf = loc.Transformation();

    // 邊界頂點：投影座標、移動後位置、沿法向的偏移量
    struct BoundaryPt {
        std::array<double, 2> q;
        gp_Pnt moved;
        double offset;
    };
    std::vector<BoundaryPt> boundary;
    for (const auto& loop : flat) {
        for (size_t i = 0; i < loop.q.size(); i++) {
            const gp_XYZ base = u.Multiplied(loop.q[i][0]) + v.Multiplied(loop.q[i][1]);
            boundary.push_back({loop.q[i], loop.moved[i], (loop.moved[i].XYZ() - base).Dot(normal)});
        }
    }
    auto lift = [&](const std::array<double, 2>& q) {
        // 邊界頂點：原樣用移動後的位置（孔環因此精確貼回孔壁）
        double best_d2 = 1e-6;
        const BoundaryPt* best = nullptr;
        for (const auto& b : boundary) {
            const double dx = q[0] - b.q[0], dy = q[1] - b.q[1];
            const double d2 = dx * dx + dy * dy;
            if (d2 < best_d2) { best_d2 = d2; best = &b; }
        }
        if (best) return best->moved;
        // 邊上節點：沿該邊線性內插，邊界維持直線段供縫合
        for (const auto& loop : flat) {
            const size_t n = loop.q.size();
            for (size_t i = 0; i < n; i++) {
                const auto& a = loop.q[i];
                const auto& b = loop.q[(i + 1) % n];
                const double ex = b[0] - a[0], ey = b[1] - a[1];
                const double len2 = ex * ex + ey * ey;
                if (len2 < 1e-18) continue;
                const double t = ((q[0] - a[0]) * ex + (q[1] - a[1]) * ey) / len2;
                if (t < 0 || t > 1) continue;
                const double px = a[0] + ex * t, py = a[1] + ey * t;
                if (std::hypot(q[0] - px, q[1] - py) < 1e-7) {
                    const gp_XYZ pa = loop.moved[i].XYZ();
                    const gp_XYZ pb = loop.moved[(i + 1) % n].XYZ();
                    return gp_Pnt(pa + (pb - pa).Multiplied(t));
                }
            }
        }
        // 內部節點：邊界偏移反距離加權，靠近孔環時趨近孔環偏移
        double wsum = 0, osum = 0;
        for (const auto& b : boundary) {
            const double dx = q[0] - b.q[0], dy = q[1] - b.q[1];
            const double w = 1.0 / (dx * dx + dy * dy + 1e-9);
            wsum += w;
            osum += w * b.offset;
        }
        const double offset = wsum > 0 ? osum / wsum : 0;
        return gp_Pnt(u.Multiplied(q[0]) + v.Multiplied(q[1]) + normal.Multiplied(offset));
    };

    std::vector<gp_Pnt> nodes;
    std::vector<std::array<double, 2>> node_q;
    for (int i = 1; i <= tri->NbNodes(); i++) {
        gp_Pnt p = tri->Node(i);
        p.Transform(trsf);
        const std::array<double, 2> q = {p.XYZ().Dot(u), p.XYZ().Dot(v)};
        node_q.push_back(q);
        nodes.push_back(lift(q));
    }
    std::vector<std::array<int, 3>> tris;
    double tri_area = 0;
    for (int i = 1; i <= tri->NbTriangles(); i++) {
        int a, b, c;
        tri->Triangle(i).Get(a, b, c);
        if (a < 1 || b < 1 || c < 1 || a > tri->NbNodes() || b > tri->NbNodes() || c > tri->NbNodes()) return false;
        tris.push_back({a - 1, b - 1, c - 1});
        tri_area += cross2(node_q[a - 1], node_q[b - 1], node_q[c - 1]) * 0.5;
    }
    // 投影面積須吻合（外框減孔）：不吻合代表孔環與外框相交或網格化失敗
    if (std::abs(std::abs(tri_area) - expect_area) > 0.02 * expect_area + 1e-9) return false;
    const bool flip = (tri_area > 0) != (outer_area > 0);
    const size_t before = out.size();
    for (const auto& t : tris) {
        if (flip) add_triangle(out, nodes[t[0]], nodes[t[2]], nodes[t[1]]);
        else add_triangle(out, nodes[t[0]], nodes[t[1]], nodes[t[2]]);
    }
    return out.size() > before;
}

TopoDS_Shape edge_tweak(const TopoDS_Shape& base, rust::Slice<const uint32_t> edges, rust::Slice<const double> points, const gp_Vec& delta) {
    if (edges.empty() && points.empty()) throw std::runtime_error("請先選擇要微調的邊或端點");
    TopTools_IndexedMapOfShape map;
    TopExp::MapShapes(base, TopAbs_EDGE, map);
    std::vector<TopoDS_Edge> movedEdges;
    for (const uint32_t i : edges) {
        if (i >= static_cast<uint32_t>(map.Extent())) throw std::runtime_error("找不到所選的邊");
        movedEdges.push_back(TopoDS::Edge(map(static_cast<int>(i) + 1)));
    }
    auto edge_moved = [&](const TopoDS_Shape& e) {
        for (const auto& m : movedEdges)
            if (m.IsSame(e)) return true;
        return false;
    };
    Pts movedPts;
    for (const auto& e : movedEdges)
        for (const auto& p : vertices_of(e))
            if (!has_point(movedPts, p)) movedPts.push_back(p);
    if (!points.empty()) {
        const Pts baseVerts = vertices_of(base);
        for (size_t i = 0; i + 2 < points.size(); i += 3) {
            const gp_Pnt req(points[i], points[i + 1], points[i + 2]);
            int best = -1;
            double bd = 1e-2;
            for (size_t k = 0; k < baseVerts.size(); k++) {
                const double d = req.Distance(baseVerts[k]);
                if (d < bd) { bd = d; best = static_cast<int>(k); }
            }
            if (best < 0) throw std::runtime_error("找不到所選的端點");
            if (!has_point(movedPts, baseVerts[best])) movedPts.push_back(baseVerts[best]);
        }
    }
    if (delta.Magnitude() < 1e-6) return base;
    if (movedPts.empty()) throw std::runtime_error("找不到所選的頂點");

    auto pt_moved = [&](const gp_Pnt& p) { return has_point(movedPts, p); };
    auto wire_moved = [&](const TopoDS_Shape& w) {
        for (TopExp_Explorer ee(w, TopAbs_EDGE); ee.More(); ee.Next())
            if (edge_moved(ee.Current())) return true;
        for (TopExp_Explorer ve(w, TopAbs_VERTEX); ve.More(); ve.Next())
            if (pt_moved(BRep_Tool::Pnt(TopoDS::Vertex(ve.Current())))) return true;
        return false;
    };

    std::vector<TopoDS_Shape> outFaces;
    bool polygon_hole = false;
    for (const auto& face : faces_of(base)) {
        bool anyMoved = false, allMoved = true, hasEdge = false;
        for (TopExp_Explorer ee(face, TopAbs_EDGE); ee.More(); ee.Next()) {
            const TopoDS_Edge e = TopoDS::Edge(ee.Current());
            if (BRep_Tool::Degenerated(e)) continue;
            hasEdge = true;
            bool whole = edge_moved(e);
            if (!whole) {
                whole = true;
                for (TopExp_Explorer vx(e, TopAbs_VERTEX); vx.More(); vx.Next()) {
                    if (pt_moved(BRep_Tool::Pnt(TopoDS::Vertex(vx.Current())))) anyMoved = true;
                    else whole = false;
                }
            } else {
                anyMoved = true;
            }
            if (!whole) allMoved = false;
        }
        if (!hasEdge || !anyMoved) { outFaces.push_back(face); continue; }
        if (allMoved) { outFaces.push_back(translated(face, delta)); continue; }

        BRepAdaptor_Surface ad(face, true);
        if (ad.GetType() != GeomAbs_Plane) {
            // 非平面（例如圓柱／圓錐側面）：一端固定圓邊、一端整條移動圓邊
            std::vector<TopoDS_Edge> fixedClosed, movedClosed;
            bool badEdge = false;
            for (TopExp_Explorer ce(face, TopAbs_EDGE); ce.More(); ce.Next()) {
                const TopoDS_Edge e = TopoDS::Edge(ce.Current());
                if (BRep_Tool::Degenerated(e) || BRep_Tool::IsClosed(e, face)) continue;
                if (!(chord_of(e) < 1e-4)) { badEdge = true; break; }
                if (edge_moved(e)) movedClosed.push_back(e);
                else {
                    bool em = false;
                    for (TopExp_Explorer vx(e, TopAbs_VERTEX); vx.More(); vx.Next())
                        if (pt_moved(BRep_Tool::Pnt(TopoDS::Vertex(vx.Current())))) { em = true; break; }
                    if (em) { badEdge = true; break; }
                    fixedClosed.push_back(e);
                }
            }
            if (!badEdge && fixedClosed.size() == 1 && movedClosed.size() == 1) {
                BRepBuilderAPI_MakeWire wf(fixedClosed[0]), wm(movedClosed[0]);
                if (wf.IsDone() && wm.IsDone()) {
                    BRepOffsetAPI_ThruSections ts(false, true, 1e-6);
                    ts.AddWire(wf.Wire());
                    ts.AddWire(TopoDS::Wire(translated(wm.Wire(), delta)));
                    ts.Build();
                    if (ts.IsDone()) {
                        const auto sides = faces_of(ts.Shape());
                        if (!sides.empty()) {
                            outFaces.insert(outFaces.end(), sides.begin(), sides.end());
                            continue;
                        }
                    }
                }
            }
            throw std::runtime_error("目前不支援直接微調此曲面相鄰的邊，請選取平面交線或圓柱端面圓邊");
        }

        const gp_XYZ origN = plane_normal(ad, face).XYZ();
        const TopoDS_Wire outerWire = BRepTools::OuterWire(face);
        std::vector<Loop> loops;
        for (TopExp_Explorer we(face, TopAbs_WIRE); we.More(); we.Next()) {
            const TopoDS_Wire w = TopoDS::Wire(we.Current());
            Pts orig, moved;
            for (BRepTools_WireExplorer ex(w, face); ex.More(); ex.Next()) {
                const TopoDS_Edge e = ex.Current();
                const bool line = is_line(e);
                int n = 2;
                if (!line) {
                    // 以弧長估取樣數（整圓弦長為 0，舊算法只取 12 點，
                    // 孔環多邊形與圓邊縫合不上）；段長約 0.4mm、上限 96，
                    // 弦高誤差壓在縫合備援容差內
                    const Pts probe = sample_edge(e, 25);
                    double len = 0;
                    for (size_t i = 1; i < probe.size(); i++) len += probe[i - 1].Distance(probe[i]);
                    n = static_cast<int>(std::max(12.0, std::min(96.0, std::ceil(std::max(len, chord_of(e)) / 0.4))));
                }
                const Pts seg = sample_edge(e, n);
                const bool whole = edge_moved(e);
                const gp_Vec zero(0, 0, 0);
                const gp_Vec s0 = whole || pt_moved(seg.front()) ? delta : zero;
                const gp_Vec s1 = whole || pt_moved(seg.back()) ? delta : zero;
                for (size_t i = 0; i < seg.size(); i++) {
                    const gp_Pnt& po = seg[i];
                    const double u = static_cast<double>(i) / (seg.size() - 1);
                    gp_Pnt pm = po;
                    if (line) {
                        if (whole || pt_moved(po)) pm.Translate(delta);
                    } else {
                        pm.Translate(s0 + (s1 - s0) * u);
                    }
                    if (orig.empty() || po.Distance(orig.back()) > 1e-7) {
                        orig.push_back(po);
                        moved.push_back(pm);
                    }
                }
            }
            while (orig.size() > 1 && orig.front().Distance(orig.back()) <= 1e-7) {
                orig.pop_back();
                moved.pop_back();
            }
            loops.push_back({w.IsSame(outerWire), wire_moved(w), w, orig, dedup_loop(moved)});
        }

        if (loops.empty()) continue;
        size_t o = 0;
        for (size_t i = 0; i < loops.size(); i++)
            if (loops[i].outer) { o = i; break; }
        Loop& outerLoop = loops[o];
        if (outerLoop.moved.size() < 3) continue;
        if (newell_normal(outerLoop.orig).Dot(origN) < 0) {
            std::reverse(outerLoop.orig.begin(), outerLoop.orig.end());
            const Pts reversed_pts(outerLoop.moved.rbegin(), outerLoop.moved.rend());
            outerLoop.moved = dedup_loop(reversed_pts);
        }
        const Pts& m = outerLoop.moved;
        if (m.size() < 3) continue;
        gp_XYZ newN = newell_normal(m);
        const double nLen = newN.Modulus();
        if (nLen < 1e-8) continue;
        newN.Divide(nLen);

        if (std::abs(newN.Dot(origN)) > 0.99 && newN.Dot(origN) < -0.5) throw std::runtime_error("拉動距離過大導致實體反轉或自交，請縮短距離");
        if (self_crossing(m, newN)) throw std::runtime_error("拉動距離過大導致面自交，請縮短距離");

        gp_XYZ centroid(0, 0, 0);
        for (const auto& p : m) centroid += p.XYZ();
        centroid.Divide(static_cast<double>(m.size()));
        double maxDev = 0;
        for (const auto& p : m) maxDev = std::max(maxDev, std::abs((p.XYZ() - centroid).Dot(newN)));
        bool holes = false;
        for (size_t i = 0; i < loops.size(); i++) {
            if (i == o) continue;
            holes = true;
            for (const auto& p : loops[i].touched ? loops[i].moved : loops[i].orig) maxDev = std::max(maxDev, std::abs((p.XYZ() - centroid).Dot(newN)));
        }

        if (maxDev <= 1e-3) {
            const TopoDS_Wire ow = poly3_wire(m);
            if (ow.IsNull()) continue;
            BRepBuilderAPI_MakeFace mk(ow, true);
            if (!mk.IsDone()) throw std::runtime_error("無法重建微調後的平面，請調整拉動距離或方向");
            for (size_t i = 0; i < loops.size(); i++) {
                if (i == o) continue;
                if (!loops[i].touched && std::abs(newN.Dot(origN)) > 0.999) {
                    mk.Add(loops[i].wire);
                } else {
                    const TopoDS_Wire hw = poly3_wire(loops[i].moved);
                    if (hw.IsNull()) throw std::runtime_error("孔洞輪廓無法維持封閉，請調整拉動方向");
                    polygon_hole = true;
                    mk.Add(hw);
                }
            }
            TopoDS_Face f = mk.Face();
            try {
                ShapeFix_Face fix(f);
                fix.Perform();
                f = fix.Face();
            } catch (const Standard_Failure&) {
            }
            if (area_of(f) > 1e-7) outFaces.push_back(f);
        } else if (holes) {
            // 帶孔面扭曲：投影三角化重建（見 add_twisted_face_with_holes），
            // 未選到的孔環維持原位、孔壁不變，孔仍貫通
            polygon_hole = true;
            if (!add_twisted_face_with_holes(outFaces, loops, o, newN))
                throw std::runtime_error("帶孔面扭曲後無法重建，請縮短拉動距離或分段微調");
        } else {
            if (m.size() == 4) {
                const double minA = std::min(triangle_area(m[0], m[1], m[2]), triangle_area(m[0], m[2], m[3]));
                const double minB = std::min(triangle_area(m[0], m[1], m[3]), triangle_area(m[1], m[2], m[3]));
                const bool useA = std::abs(minA - minB) > 1e-5 ? minA >= minB : m[0].Distance(m[2]) <= m[1].Distance(m[3]);
                if (useA) {
                    add_triangle(outFaces, m[0], m[1], m[2]);
                    add_triangle(outFaces, m[0], m[2], m[3]);
                } else {
                    add_triangle(outFaces, m[0], m[1], m[3]);
                    add_triangle(outFaces, m[1], m[2], m[3]);
                }
            } else {
                for (const auto& t : ear_clip(m, newN)) add_triangle(outFaces, m[t[0]], m[t[1]], m[t[2]]);
            }
        }
    }

    if (outFaces.size() < 2) throw std::runtime_error("微調後剩餘面數不足以構成實體，請縮短拉動距離");
    Bnd_Box box;
    BRepBndLib::Add(base, box, false);
    double diag = 10;
    if (!box.IsVoid()) {
        const double d = box.CornerMin().Distance(box.CornerMax());
        if (d > 0) diag = d;
    }
    TopoDS_Shape sewed;
    std::vector<double> sew_tols = {std::max(diag * 1e-5, 1e-4), 1e-3};
    // 孔環以細多邊形重建時，弦與原圓邊差一個弦高（取樣段長 0.4mm
    // 時約 0.01mm 內）；小容差縫不上才逐步放寬，只限這類面出現時
    if (polygon_hole) {
        sew_tols.push_back(5e-3);
        sew_tols.push_back(1.5e-2);
    }
    for (const double tol : sew_tols) {
        BRepBuilderAPI_Sewing sew(tol, true, true, true, false);
        for (const auto& f : outFaces) sew.Add(f);
        sew.Perform();
        if (sew.NbFreeEdges() == 0) { sewed = sew.SewedShape(); break; }
    }
    if (sewed.IsNull()) throw std::runtime_error("微調結果無法封閉成實體，請減少拉動距離或更換方向");
    std::vector<TopoDS_Shape> solids;
    for (TopExp_Explorer ex(sewed, TopAbs_SHELL); ex.More(); ex.Next()) {
        const TopoDS_Shape so = solid_from_shell(ex.Current());
        if (plain_volume(so) > 1e-6) solids.push_back(so);
    }
    if (solids.empty()) throw std::runtime_error("微調結果無效，請調整拉動距離或方向");
    const TopoDS_Shape res = compound_or_single(solids);
    if (!(plain_volume(res) > 1e-6) || count(res, TopAbs_SOLID) < 1) throw std::runtime_error("微調結果無效，請調整拉動距離或方向");
    return res;
}

} // namespace

std::unique_ptr<D123Shape> d123_edge_tweak(const D123Shape& base, rust::Slice<const uint32_t> edges, rust::Slice<const double> points, double dx, double dy, double dz) {
    return wrap(edge_tweak(base.shape, edges, points, gp_Vec(dx, dy, dz)));
}

// ==================== 拉伸文字（比照 V15 features.ts textExtrude） ====================

// 資料：群組數，每群＝迴圈數（第一個是外框），每個迴圈＝點數、x y…（畫面端已分類、去重）
std::unique_ptr<D123Shape> d123_text(rust::Slice<const double> data, double z, double height) {
    size_t at = 0;
    auto next = [&]() -> double {
        if (at >= data.size()) throw std::runtime_error("文字輪廓資料長度不足");
        return data[at++];
    };
    std::vector<TopoDS_Shape> solids;
    const int groups = static_cast<int>(next());
    for (int g = 0; g < groups; g++) {
        const int loops = static_cast<int>(next());
        std::vector<TopoDS_Wire> wires;
        for (int l = 0; l < loops; l++) {
            const int n = static_cast<int>(next());
            Pts pts;
            for (int i = 0; i < n; i++) {
                const double x = next(), y = next();
                pts.emplace_back(x, y, z);
            }
            TopoDS_Wire w;
            if (pts.size() >= 3) {
                BRepBuilderAPI_MakePolygon poly;
                for (const auto& p : pts) poly.Add(p);
                poly.Close();
                if (poly.IsDone()) w = poly.Wire();
            }
            wires.push_back(w);
        }
        if (wires.empty() || wires[0].IsNull()) continue;
        BRepBuilderAPI_MakeFace mf(wires[0], true);
        if (!mf.IsDone()) continue;
        for (size_t i = 1; i < wires.size(); i++)
            if (!wires[i].IsNull()) mf.Add(wires[i]);
        const TopoDS_Shape solid = BRepPrimAPI_MakePrism(mf.Face(), gp_Vec(0, 0, height), false, true).Shape();
        if (plain_volume(solid) > 1e-9) solids.push_back(solid);
    }
    if (solids.empty()) throw std::runtime_error("文字實體建立失敗");
    return wrap(compound_or_single(solids));
}

// ==================== 投影（比照 V15 features.ts projectFace） ====================

// 回傳：邊數，每條邊＝種類（0 直線、1 平行草圖面的圓、2 其他）、圓心 x y、半徑、是否整圓、13 個取樣點 x y
rust::Vec<double> d123_project(const D123Shape& s, uint32_t index, rust::Slice<const double> m) {
    const std::vector<TopoDS_Face> faces = faces_of(s.shape);
    if (index >= faces.size()) throw std::runtime_error("找不到所選的面");
    const D123Shape face{faces[index]};
    const std::unique_ptr<D123Shape> moved = d123_transform(face, m);
    TopTools_IndexedMapOfShape map;
    TopExp::MapShapes(moved->shape, TopAbs_EDGE, map);
    rust::Vec<double> out;
    out.push_back(0);
    double emitted = 0;
    for (int i = 1; i <= map.Extent(); i++) {
        const TopoDS_Edge edge = TopoDS::Edge(map(i));
        if (BRep_Tool::Degenerated(edge)) continue;
        try {
            BRepAdaptor_Curve c(edge);
            const double t0 = c.FirstParameter(), t1 = c.LastParameter();
            double kind = 2, cx = 0, cy = 0, r = 0, full = 0;
            if (c.GetType() == GeomAbs_Line) kind = 0;
            else if (c.GetType() == GeomAbs_Circle) {
                const gp_Circ circ = c.Circle();
                if (std::abs(std::abs(circ.Axis().Direction().Z()) - 1) < 1e-9) {
                    kind = 1;
                    cx = circ.Location().X();
                    cy = circ.Location().Y();
                    r = circ.Radius();
                    full = std::abs(t1 - t0 - M_PI * 2) < 1e-6 ? 1 : 0;
                }
            }
            for (const double v : {kind, cx, cy, r, full}) out.push_back(v);
            for (int k = 0; k < 13; k++) {
                const gp_Pnt p = c.Value(t0 + ((t1 - t0) * k) / 12);
                out.push_back(p.X());
                out.push_back(p.Y());
            }
            emitted++;
        } catch (const Standard_Failure&) {
        }
    }
    out[0] = emitted;
    return out;
}

// ==================== 網格物件 → 實體（比照 V15 kernel.ts meshToShape） ====================

namespace {

/** 流形三角網格 → 實體（每個連通塊一個）；不是流形（開放、非流形邊、方向不一致）回傳空形體 */
TopoDS_Shape manifold_solids(rust::Slice<const float> P, rust::Slice<const uint32_t> I) {
    const size_t nt = I.size() / 3;
    const uint64_t nv = P.size() / 3;
    auto key = [nv](uint32_t a, uint32_t b) { return a < b ? a * nv + b : b * nv + a; };
    std::unordered_map<uint64_t, int> seen; // 位元：1＝小→大 用過、2＝大→小 用過
    for (size_t t = 0; t < nt; t++)
        for (int k = 0; k < 3; k++) {
            const uint32_t a = I[t * 3 + k], b = I[t * 3 + (k + 1) % 3];
            const int bit = a < b ? 1 : 2;
            int& cur = seen[key(a, b)];
            if (cur & bit) return TopoDS_Shape();
            cur |= bit;
        }
    for (const auto& kv : seen)
        if (kv.second != 3) return TopoDS_Shape();

    std::vector<TopoDS_Vertex> verts(nv);
    for (size_t i = 0; i < nv; i++) verts[i] = BRepBuilderAPI_MakeVertex(gp_Pnt(P[i * 3], P[i * 3 + 1], P[i * 3 + 2])).Vertex();
    std::unordered_map<uint64_t, TopoDS_Edge> edges;
    auto edge_of = [&](uint32_t a, uint32_t b) -> TopoDS_Edge {
        const uint64_t e = key(a, b);
        auto it = edges.find(e);
        if (it == edges.end()) {
            BRepBuilderAPI_MakeEdge mk(verts[std::min(a, b)], verts[std::max(a, b)]);
            if (!mk.IsDone()) return TopoDS_Edge();
            it = edges.emplace(e, mk.Edge()).first;
        }
        return a < b ? it->second : TopoDS::Edge(it->second.Reversed());
    };
    std::vector<uint32_t> parent(nt);
    for (size_t t = 0; t < nt; t++) parent[t] = static_cast<uint32_t>(t);
    auto find = [&](uint32_t x) {
        while (parent[x] != x) { parent[x] = parent[parent[x]]; x = parent[x]; }
        return x;
    };
    std::unordered_map<uint64_t, uint32_t> owner;
    for (size_t t = 0; t < nt; t++)
        for (int k = 0; k < 3; k++) {
            const auto r = owner.emplace(key(I[t * 3 + k], I[t * 3 + (k + 1) % 3]), static_cast<uint32_t>(t));
            if (!r.second) {
                const uint32_t root = find(static_cast<uint32_t>(t));
                parent[root] = find(r.first->second);
            }
        }
    BRep_Builder bb;
    std::unordered_map<uint32_t, size_t> at; // 連通塊 → 殼（順序＝第一次出現）
    std::vector<TopoDS_Shell> shells;
    for (size_t t = 0; t < nt; t++) {
        const uint32_t a = I[t * 3], b = I[t * 3 + 1], c = I[t * 3 + 2];
        BRepBuilderAPI_MakeWire wm;
        const uint32_t pairs[3][2] = {{a, b}, {b, c}, {c, a}};
        for (const auto& pr : pairs) {
            const TopoDS_Edge ed = edge_of(pr[0], pr[1]);
            if (ed.IsNull()) return TopoDS_Shape();
            wm.Add(ed);
        }
        if (!wm.IsDone()) return TopoDS_Shape();
        BRepBuilderAPI_MakeFace fm(wm.Wire(), true);
        if (!fm.IsDone()) return TopoDS_Shape();
        const auto r = at.emplace(find(static_cast<uint32_t>(t)), shells.size());
        if (r.second) {
            TopoDS_Shell sh;
            bb.MakeShell(sh);
            shells.push_back(sh);
        }
        bb.Add(shells[r.first->second], fm.Face());
    }
    std::vector<TopoDS_Shape> solids;
    for (const auto& sh : shells) {
        if (count(sh, TopAbs_FACE) < 4) continue;
        const TopoDS_Shape so = solid_from_shell(sh);
        if (plain_volume(so) > 1e-9) solids.push_back(so);
    }
    return solids.empty() ? TopoDS_Shape() : compound_or_single(solids);
}

/** 縫合法（網格不是乾淨的流形時使用，慢但容錯） */
TopoDS_Shape sewn_solids(rust::Slice<const float> P, rust::Slice<const uint32_t> I) {
    Bnd_Box box;
    std::vector<gp_Pnt> pts;
    for (size_t i = 0; i + 2 < P.size(); i += 3) {
        pts.emplace_back(P[i], P[i + 1], P[i + 2]);
        box.Add(pts.back());
    }
    double diag = box.IsVoid() ? 1 : box.CornerMin().Distance(box.CornerMax());
    if (!(diag > 0)) diag = 1;
    BRepBuilderAPI_Sewing sew(std::max(diag * 1e-6, 1e-7), true, true, true, false);
    for (size_t t = 0; t + 2 < I.size(); t += 3) {
        BRepBuilderAPI_MakePolygon poly(pts[I[t]], pts[I[t + 1]], pts[I[t + 2]], true);
        if (!poly.IsDone()) continue;
        BRepBuilderAPI_MakeFace f(poly.Wire(), true);
        if (f.IsDone()) sew.Add(f.Face());
    }
    sew.Perform();
    std::vector<TopoDS_Shape> solids;
    for (TopExp_Explorer ex(sew.SewedShape(), TopAbs_SHELL); ex.More(); ex.Next()) {
        if (count(ex.Current(), TopAbs_FACE) < 4) continue;
        const TopoDS_Shape so = solid_from_shell(ex.Current());
        if (plain_volume(so) > 1e-9) solids.push_back(so);
    }
    if (solids.empty()) throw std::runtime_error("網格不封閉，無法轉成實體（請先在其他軟體修補破洞）");
    return compound_or_single(solids);
}

TopoDS_Shape unify_faces(const TopoDS_Shape& s) {
    try {
        ShapeUpgrade_UnifySameDomain u(s, true, true, false);
        u.Build();
        return u.Shape();
    } catch (const Standard_Failure&) {
        return s;
    }
}

} // namespace

// ==================== 網格轉實體：區域分割（平面／圓柱）後以共享邊界重建 ====================
// 流程：共面三角形合併成平面區域；平滑相接且擬合為圓柱的三角形群組還原成解析圓柱面（含圓弧／直線邊界）；
// 區域之間以「共享邊」連接。任何一步驗證失敗（體積、有效性）都回傳空形體，由呼叫端退回舊做法。

namespace {

constexpr double COS_PLANE = 0.99990;  // 0.8°
constexpr double COS_SMOOTH = 0.81915; // 35°
constexpr double COS_RADIAL = 0.96593; // 15°
constexpr double TWO_PI = 2 * M_PI;

struct Topo {
    size_t nv = 0, nt = 0;
    std::vector<gp_Pnt> p;
    std::vector<std::array<uint32_t, 3>> tri;
    std::vector<gp_XYZ> n;
    std::vector<double> area;
    std::vector<int64_t> twin; // 半邊（t*3+k：tri[t][k] → tri[t][(k+1)%3]）→ 對向半邊
};

bool build_topo(rust::Slice<const float> P, rust::Slice<const uint32_t> I, Topo& T) {
    T.nv = P.size() / 3;
    T.nt = I.size() / 3;
    if (T.nt < 4) return false;
    T.p.resize(T.nv);
    for (size_t i = 0; i < T.nv; i++) T.p[i] = gp_Pnt(P[i * 3], P[i * 3 + 1], P[i * 3 + 2]);
    T.tri.resize(T.nt);
    T.n.resize(T.nt);
    T.area.resize(T.nt);
    std::unordered_map<uint64_t, int64_t> he;
    he.reserve(T.nt * 4);
    for (size_t t = 0; t < T.nt; t++) {
        T.tri[t] = {I[t * 3], I[t * 3 + 1], I[t * 3 + 2]};
        const gp_Pnt &a = T.p[T.tri[t][0]], &b = T.p[T.tri[t][1]], &c = T.p[T.tri[t][2]];
        const gp_XYZ cr = gp_XYZ(b.XYZ() - a.XYZ()).Crossed(gp_XYZ(c.XYZ() - a.XYZ()));
        const double len = cr.Modulus();
        T.area[t] = len / 2;
        T.n[t] = len > 1e-14 ? cr / len : gp_XYZ(0, 0, 0);
        for (int k = 0; k < 3; k++) {
            const uint64_t ka = T.tri[t][k], kb = T.tri[t][(k + 1) % 3];
            if (ka == kb) return false;
            if (!he.emplace(ka * T.nv + kb, static_cast<int64_t>(t * 3 + k)).second) return false;
        }
    }
    T.twin.resize(T.nt * 3);
    for (size_t t = 0; t < T.nt; t++)
        for (int k = 0; k < 3; k++) {
            const uint64_t ka = T.tri[t][k], kb = T.tri[t][(k + 1) % 3];
            const auto it = he.find(kb * T.nv + ka);
            if (it == he.end()) return false;
            T.twin[t * 3 + k] = it->second;
        }
    return true;
}

struct Group {
    std::vector<uint32_t> tris;
    gp_XYZ n;
    gp_Pnt o;
    bool confirmed = false;
    int cyl = -1; // 屬於哪個圓柱候選（-1 ＝ 平面）
};

struct RevFit {
    int kind = 0; // 0 圓柱、1 圓錐、2 球、3 圓環
    gp_XYZ o, a, x;
    double R = 0, r = 0, semi = 0, span = 0, v0 = 0, v1 = 0;
    bool full = false, inward = false;
    std::unordered_map<uint32_t, int> mask; // 邊界頂點在矩形邊界上的位元：1＝u 起、2＝u 終、4＝v 起、8＝v 終
    std::vector<uint32_t> corners;
    double area = 0;
    std::vector<int> groups;
    bool alive = true;
};

double rev_rho(const RevFit& f, double v) {
    if (f.kind == 1) return f.R + v * std::sin(f.semi);
    if (f.kind == 2) return f.R * std::cos(v);
    if (f.kind == 3) return f.R + f.r * std::cos(v);
    return f.R;
}

double rev_height(const RevFit& f, double v) {
    if (f.kind == 1) return v * std::cos(f.semi);
    if (f.kind == 2) return f.R * std::sin(v);
    if (f.kind == 3) return f.r * std::sin(v);
    return v;
}

void eig3(double A[3][3], double w[3], double V[3][3]) {
    for (int i = 0; i < 3; i++)
        for (int j = 0; j < 3; j++) V[i][j] = i == j ? 1.0 : 0.0;
    for (int sweep = 0; sweep < 60; sweep++) {
        int p = 0, q = 1;
        double mx = std::abs(A[0][1]);
        if (std::abs(A[0][2]) > mx) { p = 0; q = 2; mx = std::abs(A[0][2]); }
        if (std::abs(A[1][2]) > mx) { p = 1; q = 2; mx = std::abs(A[1][2]); }
        if (mx < 1e-18) break;
        const double th = (A[q][q] - A[p][p]) / (2 * A[p][q]);
        const double t = (th >= 0 ? 1.0 : -1.0) / (std::abs(th) + std::sqrt(th * th + 1));
        const double c = 1 / std::sqrt(t * t + 1), s = t * c;
        for (int k = 0; k < 3; k++) {
            const double akp = A[k][p], akq = A[k][q];
            A[k][p] = c * akp - s * akq;
            A[k][q] = s * akp + c * akq;
        }
        for (int k = 0; k < 3; k++) {
            const double apk = A[p][k], aqk = A[q][k];
            A[p][k] = c * apk - s * aqk;
            A[q][k] = s * apk + c * aqk;
        }
        for (int k = 0; k < 3; k++) {
            const double vkp = V[k][p], vkq = V[k][q];
            V[k][p] = c * vkp - s * vkq;
            V[k][q] = s * vkp + c * vkq;
        }
    }
    for (int i = 0; i < 3; i++) w[i] = A[i][i];
}

double wrap_2pi(double a) {
    a = std::fmod(a, TWO_PI);
    return a < 0 ? a + TWO_PI : a;
}

double wrap_pi(double a) {
    a = wrap_2pi(a);
    return a > M_PI ? a - TWO_PI : a;
}

/** comp：候選三角形；inComp：comp 的成員標記。成功時填入 out（含邊界頂點的矩形位元與角點）。
 *  ovr 非空時是 Rust 端擬合好的 [原點 xyz, 軸向 xyz, 半徑]，直接採用不再自己擬合；其餘的驗證照舊 */
bool fit_cylinder(const Topo& T, const std::vector<uint32_t>& comp, const std::vector<char>& inComp, double diag, double tolV, RevFit& out, const double* ovr = nullptr) {
    double M[3][3] = {{0, 0, 0}, {0, 0, 0}, {0, 0, 0}};
    double asum = 0;
    for (const uint32_t t : comp) {
        const double nn[3] = {T.n[t].X(), T.n[t].Y(), T.n[t].Z()};
        for (int i = 0; i < 3; i++)
            for (int j = 0; j < 3; j++) M[i][j] += T.area[t] * nn[i] * nn[j];
        asum += T.area[t];
    }
    double w[3], V[3][3];
    eig3(M, w, V);
    int idx[3] = {0, 1, 2};
    std::sort(idx, idx + 3, [&](int x, int y) { return w[x] < w[y]; });
    const double l0 = w[idx[0]], l1 = w[idx[1]], l2 = w[idx[2]];
    if (!ovr && (l2 <= 0 || l0 > 0.03 * l1 || l1 < 0.004 * l2)) return false;
    gp_XYZ a = ovr ? gp_XYZ(ovr[3], ovr[4], ovr[5]) : gp_XYZ(V[0][idx[0]], V[1][idx[0]], V[2][idx[0]]);
    if (a.Modulus() < 1e-12) return false;
    a.Normalize();

    std::vector<uint32_t> vs;
    for (const uint32_t t : comp)
        for (int k = 0; k < 3; k++) vs.push_back(T.tri[t][k]);
    std::sort(vs.begin(), vs.end());
    vs.erase(std::unique(vs.begin(), vs.end()), vs.end());
    gp_XYZ m(0, 0, 0);
    for (const uint32_t v : vs) m += T.p[v].XYZ();
    m /= static_cast<double>(vs.size());
    const gp_XYZ ref = std::abs(a.X()) < 0.8 ? gp_XYZ(1, 0, 0) : gp_XYZ(0, 1, 0);
    gp_XYZ e1 = ref - a * ref.Dot(a);
    if (e1.Modulus() < 1e-12) return false;
    e1.Normalize();
    gp_XYZ e2 = a.Crossed(e1);
    e2.Normalize();

    double cx = 0, cy = 0, R = 0;
    if (ovr) {
        // 軸上離頂點平均最近的一點，換算成在 e1、e2 平面上相對 m 的圓心座標
        R = ovr[6];
        const gp_XYZ O(ovr[0], ovr[1], ovr[2]);
        const gp_XYZ onAxis = O + a * (m - O).Dot(a);
        cx = (onAxis - m).Dot(e1);
        cy = (onAxis - m).Dot(e2);
    } else {
        // Kåsa 最小平方圓擬合（z = x²+y² ≈ A x + B y + C）
        double Sx = 0, Sy = 0, Sxx = 0, Sxy = 0, Syy = 0, Sz = 0, Sxz = 0, Syz = 0;
        for (const uint32_t v : vs) {
            const gp_XYZ q = T.p[v].XYZ() - m;
            const double x = q.Dot(e1), y = q.Dot(e2), z = x * x + y * y;
            Sx += x; Sy += y; Sxx += x * x; Sxy += x * y; Syy += y * y; Sz += z; Sxz += x * z; Syz += y * z;
        }
        const double n = static_cast<double>(vs.size());
        const double det = Sxx * (Syy * n - Sy * Sy) - Sxy * (Sxy * n - Sy * Sx) + Sx * (Sxy * Sy - Syy * Sx);
        if (std::abs(det) < 1e-18) return false;
        auto solve = [&](double r0, double r1, double r2, int col) {
            double a00 = Sxx, a01 = Sxy, a02 = Sx, a10 = Sxy, a11 = Syy, a12 = Sy, a20 = Sx, a21 = Sy, a22 = n;
            if (col == 0) { a00 = r0; a10 = r1; a20 = r2; }
            if (col == 1) { a01 = r0; a11 = r1; a21 = r2; }
            if (col == 2) { a02 = r0; a12 = r1; a22 = r2; }
            return (a00 * (a11 * a22 - a12 * a21) - a01 * (a10 * a22 - a12 * a20) + a02 * (a10 * a21 - a11 * a20)) / det;
        };
        const double A = solve(Sxz, Syz, Sz, 0), B = solve(Sxz, Syz, Sz, 1), C = solve(Sxz, Syz, Sz, 2);
        cx = A / 2;
        cy = B / 2;
        const double R2 = C + cx * cx + cy * cy;
        if (!(R2 > 0)) return false;
        R = std::sqrt(R2);
    }
    if (!(R > 0.05) || R > 20 * diag) return false;
    const double radTol = std::max(0.05, 0.02 * R);
    for (const uint32_t v : vs) {
        const gp_XYZ q = T.p[v].XYZ() - m;
        const double err = std::abs(std::hypot(q.Dot(e1) - cx, q.Dot(e2) - cy) - R);
        if (err > radTol) return false;
    }
    const gp_XYZ o = m + e1 * cx + e2 * cy;

    double posA = 0, negA = 0;
    for (const uint32_t t : comp) {
        const gp_XYZ c = (T.p[T.tri[t][0]].XYZ() + T.p[T.tri[t][1]].XYZ() + T.p[T.tri[t][2]].XYZ()) / 3.0;
        gp_XYZ d = c - o;
        d -= a * d.Dot(a);
        const double len = d.Modulus();
        if (len < 1e-9) return false;
        const double dp = T.n[t].Dot(d / len);
        if (dp > COS_RADIAL) posA += T.area[t];
        else if (dp < -COS_RADIAL) negA += T.area[t];
    }
    if (std::max(posA, negA) < 0.95 * asum) return false;
    const bool inward = negA > posA;

    std::unordered_map<uint32_t, double> th;
    th.reserve(vs.size() * 2);
    std::vector<double> angles;
    for (const uint32_t v : vs) {
        const gp_XYZ q = T.p[v].XYZ() - o;
        const double ang = std::atan2(q.Dot(e2), q.Dot(e1));
        th[v] = ang;
        angles.push_back(ang);
    }
    double maxStep = 0;
    for (const uint32_t t : comp)
        for (int k = 0; k < 3; k++) maxStep = std::max(maxStep, std::abs(wrap_pi(th[T.tri[t][k]] - th[T.tri[t][(k + 1) % 3]])));
    std::sort(angles.begin(), angles.end());
    double bigGap = -1;
    size_t gapAt = 0;
    for (size_t i = 0; i < angles.size(); i++) {
        const double g = i + 1 < angles.size() ? angles[i + 1] - angles[i] : angles[0] + TWO_PI - angles[i];
        if (g > bigGap) { bigGap = g; gapAt = i; }
    }
    const bool full = bigGap <= maxStep * 1.05 + 1e-6;
    double theta0 = 0, span = TWO_PI;
    if (!full) {
        theta0 = angles[(gapAt + 1) % angles.size()];
        span = TWO_PI - bigGap;
        if (span < 0.26) return false;
    }
    const gp_XYZ xdir = e1 * std::cos(theta0) + e2 * std::sin(theta0);
    double v0 = 1e300, v1 = -1e300;
    for (const uint32_t v : vs) {
        const double vv = (T.p[v].XYZ() - o).Dot(a);
        v0 = std::min(v0, vv);
        v1 = std::max(v1, vv);
    }
    if (v1 - v0 < 1e-3) return false;
    const double analytic = R * span * (v1 - v0);
    if (std::abs(asum - analytic) / analytic > 0.05) return false;

    // 邊界必須落在矩形邊界上，且每條邊界邊的兩端共用同一條矩形邊界
    const double tolVEnd = std::max(tolV, 0.01 * R);
    const double tolU = std::max(tolVEnd / R + 1e-9, std::min(0.035, 0.25 * maxStep));
    auto maskOf = [&](uint32_t v) {
        const double u = wrap_2pi(th[v] - theta0);
        const double vv = (T.p[v].XYZ() - o).Dot(a);
        int mk = 0;
        if (!full) {
            if (u < tolU || u > TWO_PI - tolU) mk |= 1;
            if (std::abs(u - span) < tolU) mk |= 2;
        }
        if (std::abs(vv - v0) < tolVEnd) mk |= 4;
        if (std::abs(vv - v1) < tolVEnd) mk |= 8;
        return mk;
    };
    RevFit f;
    for (const uint32_t t : comp)
        for (int k = 0; k < 3; k++) {
            const int64_t tw = T.twin[t * 3 + k];
            if (inComp[tw / 3]) continue;
            const uint32_t ea = T.tri[t][k], eb = T.tri[t][(k + 1) % 3];
            const int ma = maskOf(ea), mb = maskOf(eb);
            if ((ma & mb) == 0) return false;
            f.mask[ea] = ma;
            f.mask[eb] = mb;
        }
    if (f.mask.empty()) return false;
    for (const auto& kv : f.mask)
        if ((kv.second & 3) && (kv.second & 12)) f.corners.push_back(kv.first);
    f.o = o; f.a = a; f.x = xdir; f.R = R; f.span = span; f.v0 = v0; f.v1 = v1; f.full = full; f.inward = inward; f.area = asum;
    out = std::move(f);
    return true;
}

bool fit_circle_2d(const std::vector<double>& xs, const std::vector<double>& ys, double& out_cx, double& out_cy, double& out_R) {
    const size_t nv = xs.size();
    if (nv < 3) return false;
    double Sx = 0, Sy = 0, Sxx = 0, Sxy = 0, Syy = 0, Sz = 0, Sxz = 0, Syz = 0;
    for (size_t i = 0; i < nv; i++) {
        const double x = xs[i], y = ys[i], z = x * x + y * y;
        Sx += x; Sy += y; Sxx += x * x; Sxy += x * y; Syy += y * y; Sz += z; Sxz += x * z; Syz += y * z;
    }
    const double n = static_cast<double>(nv);
    const double det = Sxx * (Syy * n - Sy * Sy) - Sxy * (Sxy * n - Sy * Sx) + Sx * (Sxy * Sy - Syy * Sx);
    if (std::abs(det) < 1e-18) return false;
    auto solve = [&](double r0, double r1, double r2, int col) {
        double a00 = Sxx, a01 = Sxy, a02 = Sx, a10 = Sxy, a11 = Syy, a12 = Sy, a20 = Sx, a21 = Sy, a22 = n;
        if (col == 0) { a00 = r0; a10 = r1; a20 = r2; }
        if (col == 1) { a01 = r0; a11 = r1; a21 = r2; }
        if (col == 2) { a02 = r0; a12 = r1; a22 = r2; }
        return (a00 * (a11 * a22 - a12 * a21) - a01 * (a10 * a22 - a12 * a20) + a02 * (a10 * a21 - a11 * a20)) / det;
    };
    const double A = solve(Sxz, Syz, Sz, 0), B = solve(Sxz, Syz, Sz, 1), C = solve(Sxz, Syz, Sz, 2);
    const double cx = A / 2, cy = B / 2, R2 = C + cx * cx + cy * cy;
    if (!(R2 > 0)) return false;
    out_cx = cx;
    out_cy = cy;
    out_R = std::sqrt(R2);
    return true;
}

bool fit_revolution(const Topo& T, const std::vector<uint32_t>& comp, const std::vector<char>& inComp, double diag, double tolV, RevFit& out) {
    // 1. 收集邊界邊並拆成封閉迴圈
    std::unordered_map<uint32_t, uint32_t> nextV;
    std::vector<uint32_t> bndOrder;
    for (const uint32_t t : comp) {
        for (int k = 0; k < 3; k++) {
            const int64_t tw = T.twin[t * 3 + k];
            if (inComp[tw / 3]) continue;
            const uint32_t ea = T.tri[t][k], eb = T.tri[t][(k + 1) % 3];
            if (!nextV.emplace(ea, eb).second) return false;
            bndOrder.push_back(ea);
        }
    }
    if (bndOrder.empty()) return false;
    std::unordered_map<uint32_t, char> usedV;
    std::vector<std::vector<uint32_t>> loops;
    for (const uint32_t start : bndOrder) {
        if (usedV[start]) continue;
        std::vector<uint32_t> lp;
        uint32_t cur = start;
        for (size_t guard = 0; guard <= bndOrder.size(); guard++) {
            if (usedV[cur]) return false;
            usedV[cur] = 1;
            lp.push_back(cur);
            const auto it = nextV.find(cur);
            if (it == nextV.end()) return false;
            cur = it->second;
            if (cur == start) break;
        }
        if (cur != start || lp.size() < 6) return false;
        loops.push_back(std::move(lp));
    }

    // 2. 每個迴圈擬合平面與圓，並確認全部同軸且為整圈
    struct CircleLoop { gp_XYZ center, normal; double radius; };
    std::vector<CircleLoop> circles;
    for (const auto& lp : loops) {
        gp_XYZ mean(0, 0, 0);
        for (const uint32_t v : lp) mean += T.p[v].XYZ();
        mean /= static_cast<double>(lp.size());
        double M[3][3] = {{0, 0, 0}, {0, 0, 0}, {0, 0, 0}};
        for (const uint32_t v : lp) {
            const gp_XYZ q = T.p[v].XYZ() - mean;
            const double qq[3] = {q.X(), q.Y(), q.Z()};
            for (int i = 0; i < 3; i++)
                for (int j = 0; j < 3; j++) M[i][j] += qq[i] * qq[j];
        }
        double w[3], V[3][3];
        eig3(M, w, V);
        int idx[3] = {0, 1, 2};
        std::sort(idx, idx + 3, [&](int x, int y) { return w[x] < w[y]; });
        gp_XYZ nrm(V[0][idx[0]], V[1][idx[0]], V[2][idx[0]]);
        if (nrm.Modulus() < 1e-12) return false;
        nrm.Normalize();
        for (const uint32_t v : lp) {
            if (std::abs((T.p[v].XYZ() - mean).Dot(nrm)) > tolV) return false;
        }
        const gp_XYZ ref = std::abs(nrm.X()) < 0.8 ? gp_XYZ(1, 0, 0) : gp_XYZ(0, 1, 0);
        gp_XYZ e1 = ref - nrm * ref.Dot(nrm);
        if (e1.Modulus() < 1e-12) return false;
        e1.Normalize();
        gp_XYZ e2 = nrm.Crossed(e1);
        e2.Normalize();
        std::vector<double> xs(lp.size()), ys(lp.size());
        for (size_t i = 0; i < lp.size(); i++) {
            const gp_XYZ q = T.p[lp[i]].XYZ() - mean;
            xs[i] = q.Dot(e1);
            ys[i] = q.Dot(e2);
        }
        double cx = 0, cy = 0, R_lp = 0;
        if (!fit_circle_2d(xs, ys, cx, cy, R_lp)) return false;
        if (!(R_lp > 0.05) || R_lp > 20 * diag) return false;
        const double radTol = std::max(tolV, 0.01 * R_lp);
        std::vector<double> angs(lp.size());
        for (size_t i = 0; i < lp.size(); i++) {
            if (std::abs(std::hypot(xs[i] - cx, ys[i] - cy) - R_lp) > radTol) return false;
            angs[i] = std::atan2(ys[i] - cy, xs[i] - cx);
        }
        double maxStep = 0;
        for (size_t i = 0; i < lp.size(); i++) {
            maxStep = std::max(maxStep, std::abs(wrap_pi(angs[i] - angs[(i + 1) % lp.size()])));
        }
        std::sort(angs.begin(), angs.end());
        double bigGap = -1;
        for (size_t i = 0; i < angs.size(); i++) {
            const double g = i + 1 < angs.size() ? angs[i + 1] - angs[i] : angs[0] + TWO_PI - angs[i];
            bigGap = std::max(bigGap, g);
        }
        if (bigGap > maxStep * 1.5 + 0.1) return false;
        circles.push_back({mean + e1 * cx + e2 * cy, nrm, R_lp});
    }

    gp_XYZ a = circles[0].normal;
    gp_XYZ o = circles[0].center;
    for (size_t i = 1; i < circles.size(); i++) {
        if (std::abs(circles[i].normal.Dot(a)) < 0.999) return false;
        gp_XYZ off = circles[i].center - o;
        off -= a * off.Dot(a);
        if (off.Modulus() > tolV) return false;
    }

    // 3. 轉成子午線座標並擬合直線 ρ = c0 + c1*z（若非直線則改擬合圓以辨識球或圓環）
    std::vector<uint32_t> vs;
    for (const uint32_t t : comp)
        for (int k = 0; k < 3; k++) vs.push_back(T.tri[t][k]);
    std::sort(vs.begin(), vs.end());
    vs.erase(std::unique(vs.begin(), vs.end()), vs.end());

    double zMin = 1e300, zMax = -1e300;
    for (const uint32_t v : vs) {
        const double zv = (T.p[v].XYZ() - o).Dot(a);
        zMin = std::min(zMin, zv);
        zMax = std::max(zMax, zv);
    }
    if (zMax - zMin < 1e-3) return false;
    o += a * zMin;
    const double zSpan = zMax - zMin;

    std::vector<double> zs(vs.size()), rhos(vs.size());
    double Sz = 0, Srho = 0, Szz = 0, Szrho = 0;
    for (size_t i = 0; i < vs.size(); i++) {
        const gp_XYZ q = T.p[vs[i]].XYZ() - o;
        const double zv = q.Dot(a);
        const double rv = (q - a * zv).Modulus();
        zs[i] = zv;
        rhos[i] = rv;
        Sz += zv;
        Srho += rv;
        Szz += zv * zv;
        Szrho += zv * rv;
    }
    const double n = static_cast<double>(vs.size());
    const double denom = n * Szz - Sz * Sz;
    if (std::abs(denom) < 1e-18) return false;
    const double c1 = (n * Szrho - Sz * Srho) / denom;
    double c0 = (Srho - c1 * Sz) / n;
    bool isLine = true;
    for (size_t i = 0; i < vs.size(); i++) {
        if (std::abs(rhos[i] - (c0 + c1 * zs[i])) > tolV) { isLine = false; break; }
    }

    const gp_XYZ ref = std::abs(a.X()) < 0.8 ? gp_XYZ(1, 0, 0) : gp_XYZ(0, 1, 0);
    gp_XYZ xdir = ref - a * ref.Dot(a);
    if (xdir.Modulus() < 1e-12) return false;
    xdir.Normalize();

    if (isLine) {
        if (std::abs(c1) < 1e-3) return false; // 幾乎平行軸線應由圓柱路徑處理
        const double semi = std::atan(c1);
        if (std::abs(semi) < 1e-4 || std::abs(semi) >= M_PI_2 - 1e-4) return false;
        if (c0 < -tolV) return false;
        double zLo = 0.0, zHi = zSpan;
        if (c0 < 0.0) {
            const double zShift = -c0 / c1;
            o += a * zShift;
            c0 = 0.0;
            zLo = std::max(0.0, -zShift);
            zHi = zSpan - zShift;
        }
        const double cosS = std::cos(semi);
        const double v0 = zLo / cosS;
        const double v1 = zHi / cosS;
        if (v1 - v0 < 1e-3) return false;

        double asum = 0, posA = 0, negA = 0;
        const double sinS = std::sin(semi);
        for (const uint32_t t : comp) {
            asum += T.area[t];
            const gp_XYZ c = (T.p[T.tri[t][0]].XYZ() + T.p[T.tri[t][1]].XYZ() + T.p[T.tri[t][2]].XYZ()) / 3.0;
            gp_XYZ d = c - o;
            d -= a * d.Dot(a);
            const double len = d.Modulus();
            if (len < 1e-9) continue;
            const gp_XYZ nCone = (d / len) * cosS - a * sinS;
            const double dp = T.n[t].Dot(nCone);
            if (dp > 0.90) posA += T.area[t];
            else if (dp < -0.90) negA += T.area[t];
        }
        if (std::max(posA, negA) < 0.95 * asum) return false;

        RevFit f;
        f.kind = 1;
        f.o = o;
        f.a = a;
        f.x = xdir;
        f.R = c0;
        f.semi = semi;
        f.span = TWO_PI;
        f.v0 = v0;
        f.v1 = v1;
        f.full = true;
        f.inward = negA > posA;
        f.area = asum;

        const double rho0 = std::max(0.0, rev_rho(f, v0));
        const double rho1 = std::max(0.0, rev_rho(f, v1));
        const double analytic = M_PI * (rho0 + rho1) * (v1 - v0);
        if (!(analytic > 1e-9) || std::abs(asum - analytic) / analytic > 0.05) return false;

        auto maskOf = [&](uint32_t v) {
            const double vv = (T.p[v].XYZ() - o).Dot(a) / cosS;
            const double tolVEnd = std::max(tolV, 0.01 * std::max(1.0, std::abs(rev_rho(f, vv))));
            int mk = 0;
            if (std::abs(vv - v0) * cosS < tolVEnd) mk |= 4;
            if (std::abs(vv - v1) * cosS < tolVEnd) mk |= 8;
            return mk;
        };
        for (const uint32_t t : comp)
            for (int k = 0; k < 3; k++) {
                const int64_t tw = T.twin[t * 3 + k];
                if (inComp[tw / 3]) continue;
                const uint32_t ea = T.tri[t][k], eb = T.tri[t][(k + 1) % 3];
                const int ma = maskOf(ea), mb = maskOf(eb);
                if ((ma & mb) == 0) return false;
                f.mask[ea] = ma;
                f.mask[eb] = mb;
            }
        if (f.mask.empty()) return false;
        out = std::move(f);
        return true;
    }

    // 4. 非直線子午線：擬合圓，依圓心 ρc 判別球（|ρc| ≤ tolV）或圓環（ρc > r）
    double zc = 0, rhoc = 0, rad = 0;
    if (!fit_circle_2d(zs, rhos, zc, rhoc, rad)) return false;
    if (!(rad > 0.05) || rad > 20 * diag) return false;
    for (size_t i = 0; i < vs.size(); i++) {
        if (std::abs(std::hypot(zs[i] - zc, rhos[i] - rhoc) - rad) > tolV) return false;
    }

    o += a * zc;
    RevFit f;
    f.o = o;
    f.a = a;
    f.x = xdir;
    f.span = TWO_PI;
    f.full = true;

    if (std::abs(rhoc) <= tolV) {
        // 球面（球冠或球帶）
        f.kind = 2;
        f.R = rad;
        if (circles.size() == 1) {
            const double vBnd = std::atan2((circles[0].center - o).Dot(a), circles[0].radius);
            double vSum = 0;
            for (const uint32_t v : vs) {
                const gp_XYZ q = T.p[v].XYZ() - o;
                const double zv = q.Dot(a);
                const double rv = (q - a * zv).Modulus();
                vSum += std::atan2(zv, rv);
            }
            const double vAvg = vSum / static_cast<double>(vs.size());
            if (vAvg >= vBnd) { f.v0 = vBnd; f.v1 = M_PI_2; }
            else { f.v0 = -M_PI_2; f.v1 = vBnd; }
        } else if (circles.size() == 2) {
            const double va = std::atan2((circles[0].center - o).Dot(a), circles[0].radius);
            const double vb = std::atan2((circles[1].center - o).Dot(a), circles[1].radius);
            f.v0 = std::min(va, vb);
            f.v1 = std::max(va, vb);
        } else {
            return false;
        }
        if (f.v1 - f.v0 < 1e-3) return false;

        double asum = 0, posA = 0, negA = 0;
        for (const uint32_t t : comp) {
            asum += T.area[t];
            const gp_XYZ c = (T.p[T.tri[t][0]].XYZ() + T.p[T.tri[t][1]].XYZ() + T.p[T.tri[t][2]].XYZ()) / 3.0;
            const gp_XYZ d = c - o;
            const double len = d.Modulus();
            if (len < 1e-9) continue;
            const double dp = T.n[t].Dot(d / len);
            if (dp > 0.90) posA += T.area[t];
            else if (dp < -0.90) negA += T.area[t];
        }
        if (std::max(posA, negA) < 0.95 * asum) return false;
        f.inward = negA > posA;
        f.area = asum;
        const double analytic = TWO_PI * f.R * f.R * (std::sin(f.v1) - std::sin(f.v0));
        if (!(analytic > 1e-9) || std::abs(asum - analytic) / analytic > 0.05) return false;

        auto maskOf = [&](uint32_t v) {
            const gp_XYZ q = T.p[v].XYZ() - o;
            const double zv = q.Dot(a);
            const double rv = (q - a * zv).Modulus();
            const double vv = std::atan2(zv, rv);
            const double tolAng = std::max(tolV / f.R, 0.01);
            int mk = 0;
            if (std::abs(vv - f.v0) < tolAng) mk |= 4;
            if (std::abs(vv - f.v1) < tolAng) mk |= 8;
            return mk;
        };
        for (const uint32_t t : comp)
            for (int k = 0; k < 3; k++) {
                const int64_t tw = T.twin[t * 3 + k];
                if (inComp[tw / 3]) continue;
                const uint32_t ea = T.tri[t][k], eb = T.tri[t][(k + 1) % 3];
                const int ma = maskOf(ea), mb = maskOf(eb);
                if ((ma & mb) == 0) return false;
                f.mask[ea] = ma;
                f.mask[eb] = mb;
            }
        if (f.mask.empty()) return false;
        out = std::move(f);
        return true;
    }

    if (rhoc > rad) {
        // 圓環面（跨過 ±π 時由 wrap_2pi 找出最大缺口並取連續區間）
        f.kind = 3;
        f.R = rhoc;
        f.r = rad;
        std::vector<double> vsAng;
        vsAng.reserve(vs.size());
        std::unordered_map<uint32_t, double> vMap;
        vMap.reserve(vs.size() * 2);
        for (const uint32_t v : vs) {
            const gp_XYZ q = T.p[v].XYZ() - o;
            const double zv = q.Dot(a);
            const double rv = (q - a * zv).Modulus();
            const double ang = wrap_2pi(std::atan2(zv, rv - rhoc));
            vMap[v] = ang;
            vsAng.push_back(ang);
        }
        double maxVStep = 0;
        for (const uint32_t t : comp)
            for (int k = 0; k < 3; k++) {
                maxVStep = std::max(maxVStep, std::abs(wrap_pi(vMap[T.tri[t][k]] - vMap[T.tri[t][(k + 1) % 3]])));
            }
        std::sort(vsAng.begin(), vsAng.end());
        double bigGap = -1;
        size_t gapAt = 0;
        for (size_t i = 0; i < vsAng.size(); i++) {
            const double g = i + 1 < vsAng.size() ? vsAng[i + 1] - vsAng[i] : vsAng[0] + TWO_PI - vsAng[i];
            if (g > bigGap) { bigGap = g; gapAt = i; }
        }
        if (bigGap <= maxVStep * 1.5 + 0.05) return false; // 只做帶同軸圓邊界的圓環帶
        f.v0 = vsAng[(gapAt + 1) % vsAng.size()];
        f.v1 = f.v0 + (TWO_PI - bigGap);
        if (f.v1 - f.v0 < 1e-3) return false;

        double asum = 0, posA = 0, negA = 0;
        for (const uint32_t t : comp) {
            asum += T.area[t];
            const gp_XYZ c = (T.p[T.tri[t][0]].XYZ() + T.p[T.tri[t][1]].XYZ() + T.p[T.tri[t][2]].XYZ()) / 3.0;
            const gp_XYZ q = c - o;
            const double zq = q.Dot(a);
            gp_XYZ radDir = q - a * zq;
            const double rl = radDir.Modulus();
            if (rl < 1e-9) continue;
            radDir /= rl;
            gp_XYZ nTor = q - radDir * f.R;
            const double nl = nTor.Modulus();
            if (nl < 1e-9) continue;
            nTor /= nl;
            const double dp = T.n[t].Dot(nTor);
            if (dp > 0.90) posA += T.area[t];
            else if (dp < -0.90) negA += T.area[t];
        }
        if (std::max(posA, negA) < 0.95 * asum) return false;
        f.inward = negA > posA;
        f.area = asum;
        const double analytic = TWO_PI * f.r * (f.R * (f.v1 - f.v0) + f.r * (std::sin(f.v1) - std::sin(f.v0)));
        if (!(analytic > 1e-9) || std::abs(asum - analytic) / analytic > 0.05) return false;

        auto maskOf = [&](uint32_t v) {
            const double ang = vMap[v];
            const double u = wrap_2pi(ang - f.v0);
            const double vSpan = f.v1 - f.v0;
            const double tolAng = std::max(tolV / f.r, 0.01);
            int mk = 0;
            if (u < tolAng || u > TWO_PI - tolAng) mk |= 4;
            if (std::abs(u - vSpan) < tolAng) mk |= 8;
            return mk;
        };
        for (const uint32_t t : comp)
            for (int k = 0; k < 3; k++) {
                const int64_t tw = T.twin[t * 3 + k];
                if (inComp[tw / 3]) continue;
                const uint32_t ea = T.tri[t][k], eb = T.tri[t][(k + 1) % 3];
                const int ma = maskOf(ea), mb = maskOf(eb);
                if ((ma & mb) == 0) return false;
                f.mask[ea] = ma;
                f.mask[eb] = mb;
            }
        if (f.mask.empty()) return false;
        out = std::move(f);
        return true;
    }

    return false;
}

struct MeshRegion {
    bool isCyl = false;
    int cyl = -1;
    std::vector<uint32_t> tris;
    gp_XYZ n;
};

struct Chain {
    uint32_t A = 0, B = 0;
    std::vector<uint32_t> vs;
    int left = -1, right = -1;
    bool pure = false;
    std::vector<TopoDS_Edge> edges;
};

struct Use {
    int chain;
    bool fwd;
    bool used = false;
};

TopoDS_Shape region_solid(rust::Slice<const float> P, rust::Slice<const uint32_t> I, bool useCyl, bool split, rust::Slice<const int32_t> hints, rust::Slice<const double> prims, uint32_t& outPlanes, uint32_t& outCyls, uint32_t& outOthers) {
    outPlanes = 0;
    outCyls = 0;
    outOthers = 0;
    Topo T;
    if (!build_topo(P, I, T)) return TopoDS_Shape();
    Bnd_Box box;
    for (const auto& q : T.p) box.Add(q);
    const double diag = box.IsVoid() ? 1.0 : std::max(box.CornerMin().Distance(box.CornerMax()), 1e-6);
    const double tolPlane = std::max(2e-3, 5e-4 * diag);
    const double tolV = std::max(0.01, 1e-4 * diag);
    const double tolLine = std::max(5e-3, 2e-4 * diag);

    // ---- 1. 共面群組 ----
    std::vector<uint32_t> order(T.nt);
    for (size_t i = 0; i < T.nt; i++) order[i] = static_cast<uint32_t>(i);
    std::sort(order.begin(), order.end(), [&](uint32_t x, uint32_t y) { return T.area[x] > T.area[y]; });
    std::vector<Group> groups;
    std::vector<int> groupOf(T.nt, -1);
    for (const uint32_t seed : order) {
        if (groupOf[seed] >= 0) continue;
        Group g;
        g.n = T.n[seed];
        g.o = T.p[T.tri[seed][0]];
        const int gid = static_cast<int>(groups.size());
        std::vector<uint32_t> stack{seed};
        groupOf[seed] = gid;
        while (!stack.empty()) {
            const uint32_t t = stack.back();
            stack.pop_back();
            g.tris.push_back(t);
            for (int k = 0; k < 3; k++) {
                const uint32_t t2 = static_cast<uint32_t>(T.twin[t * 3 + k] / 3);
                if (groupOf[t2] >= 0) continue;
                if (T.n[t2].Dot(g.n) < COS_PLANE) continue;
                bool onPlane = true;
                for (int j = 0; j < 3 && onPlane; j++) onPlane = std::abs((T.p[T.tri[t2][j]].XYZ() - g.o.XYZ()).Dot(g.n)) < tolPlane;
                if (!onPlane) continue;
                groupOf[t2] = gid;
                stack.push_back(t2);
            }
        }
        groups.push_back(std::move(g));
    }
    for (size_t gi = 0; gi < groups.size(); gi++) {
        auto& g = groups[gi];
        const int gid = static_cast<int>(gi);
        double totalLen = 0, smoothLen = 0;
        std::unordered_map<uint32_t, int> bndVerts;
        std::vector<int> smoothGroups;
        for (const uint32_t t : g.tris) {
            for (int k = 0; k < 3; k++) {
                const int64_t tw = T.twin[t * 3 + k];
                const uint32_t t2 = static_cast<uint32_t>(tw / 3);
                const int g2 = groupOf[t2];
                if (g2 == gid) continue;
                const uint32_t a = T.tri[t][k], b = T.tri[t][(k + 1) % 3];
                const double len = T.p[a].Distance(T.p[b]);
                totalLen += len;
                if (T.n[t].Dot(T.n[t2]) > COS_SMOOTH) {
                    smoothLen += len;
                    if (std::find(smoothGroups.begin(), smoothGroups.end(), g2) == smoothGroups.end())
                        smoothGroups.push_back(g2);
                }
                bndVerts[a] = 1;
                bndVerts[b] = 1;
            }
        }
        bool hasInterior = false;
        double maxPlaneErr = 0.0;
        std::vector<uint32_t> vs;
        for (const uint32_t t : g.tris)
            for (int k = 0; k < 3; k++) {
                const uint32_t v = T.tri[t][k];
                if (!bndVerts.count(v)) hasInterior = true;
                maxPlaneErr = std::max(maxPlaneErr, std::abs((T.p[v].XYZ() - g.o.XYZ()).Dot(g.n)));
                vs.push_back(v);
            }
        // 有平滑接面且無內部頂點的曲面上小塊若偏離嚴格共面，不可當成平面（避免誤吞曲面並導致 MakeFace 失敗）
        if ((!smoothGroups.empty() && !hasInterior && maxPlaneErr > 2e-4) || (smoothGroups.empty() && g.tris.size() > 1 && maxPlaneErr > 2e-4)) {
            g.confirmed = false;
            continue;
        }
        if (smoothLen <= 0.5 * totalLen || smoothGroups.size() < 2) {
            g.confirmed = true;
            continue;
        }
        if (g.tris.size() <= 2) {
            g.confirmed = false;
            continue;
        }
        if (hasInterior) { g.confirmed = true; continue; }
        const gp_XYZ ref = std::abs(g.n.X()) < 0.8 ? gp_XYZ(1, 0, 0) : gp_XYZ(0, 1, 0);
        gp_XYZ u = ref - g.n * ref.Dot(g.n);
        u.Normalize();
        const gp_XYZ v = g.n.Crossed(u);
        double u0 = 1e300, u1 = -1e300, v0 = 1e300, v1 = -1e300, area = 0;
        for (const uint32_t idx : vs) {
            const gp_XYZ d = T.p[idx].XYZ() - g.o.XYZ();
            const double du = d.Dot(u), dv = d.Dot(v);
            u0 = std::min(u0, du); u1 = std::max(u1, du);
            v0 = std::min(v0, dv); v1 = std::max(v1, dv);
        }
        for (const uint32_t t : g.tris) area += T.area[t];
        // 細長條的寬度約為 area / (0.5 * smoothLen)
        const double maxSpan = std::max(u1 - u0, v1 - v0);
        const double stripW = (2.0 * area) / std::max(smoothLen, 1e-9);
        g.confirmed = stripW > 0.25 * maxSpan;
    }

    // ---- 2. 曲面候選（平滑相接的整塊先擬合，同一張面才不會被偵測分區切碎；剩下的才照分區提示） ----
    std::vector<RevFit> cyls;
    if (useCyl) {
        std::vector<char> unconf(T.nt, 0), seen(T.nt, 0), inComp(T.nt, 0);
        for (size_t t = 0; t < T.nt; t++) unconf[t] = !groups[groupOf[t]].confirmed;
        auto try_add_cyl = [&](const std::vector<uint32_t>& comp, bool allowRev, const double* ovr = nullptr) -> bool {
            if (comp.size() < 4) return false;
            for (const uint32_t t : comp) inComp[t] = 1;
            RevFit f;
            // Rust 端的參數沒通過驗證時退回自己擬合，結果不會比沒有參數時差
            bool ok = ovr && fit_cylinder(T, comp, inComp, diag, tolV, f, ovr);
            if (!ok) ok = fit_cylinder(T, comp, inComp, diag, tolV, f);
            if (!ok && allowRev) ok = fit_revolution(T, comp, inComp, diag, tolV, f);
            bool whole = ok;
            std::vector<int> gs;
            if (ok) {
                for (const uint32_t t : comp) gs.push_back(groupOf[t]);
                std::sort(gs.begin(), gs.end());
                gs.erase(std::unique(gs.begin(), gs.end()), gs.end());
                // 群組必須完整落在這個候選裡
                for (const int g : gs) {
                    for (const uint32_t t : groups[g].tris) {
                        if (!inComp[t]) { whole = false; break; }
                    }
                    if (!whole) break;
                }
            }
            for (const uint32_t t : comp) inComp[t] = 0;
            if (!whole) return false;
            f.groups = std::move(gs);
            const int ci = static_cast<int>(cyls.size());
            for (const int g : f.groups) groups[g].cyl = ci;
            cyls.push_back(std::move(f));
            return true;
        };
        // 候選三角形的提示編號有九成以上相同、且那張曲面在 Rust 端是圓柱時，回傳它的 [原點, 軸向, 半徑]；
        // 提示編號就是 Rust 端曲面的索引，每張曲面 11 個數：種類（1＝圓柱）加 10 個參數
        auto override_for = [&](const std::vector<uint32_t>& comp) -> const double* {
            if (hints.empty() || prims.empty() || comp.empty()) return nullptr;
            std::map<int32_t, size_t> votes;
            for (const uint32_t t : comp)
                if (hints[t] >= 0) votes[hints[t]]++;
            int32_t best = -1;
            size_t bestN = 0;
            for (const auto& kv : votes)
                if (kv.second > bestN) { best = kv.first; bestN = kv.second; }
            if (best < 0 || bestN * 10 < comp.size() * 9) return nullptr;
            const size_t pi = static_cast<size_t>(best) * 11;
            if (pi + 11 > prims.size() || prims.data()[pi] != 1.0) return nullptr;
            return prims.data() + pi + 1;
        };
        auto fit_smooth_comps = [&]() {
            std::vector<char> visited = seen;
            for (size_t s = 0; s < T.nt; s++) {
                if (!unconf[s] || visited[s]) continue;
                std::vector<uint32_t> comp{static_cast<uint32_t>(s)};
                visited[s] = 1;
                for (size_t qi = 0; qi < comp.size(); qi++) {
                    const uint32_t t = comp[qi];
                    for (int k = 0; k < 3; k++) {
                        const uint32_t t2 = static_cast<uint32_t>(T.twin[t * 3 + k] / 3);
                        if (!unconf[t2] || visited[t2] || T.n[t].Dot(T.n[t2]) < COS_SMOOTH) continue;
                        visited[t2] = 1;
                        comp.push_back(t2);
                    }
                }
                if (try_add_cyl(comp, !hints.empty(), override_for(comp)))
                    for (const uint32_t t : comp) seen[t] = 1;
            }
        };
        fit_smooth_comps();
        if (!hints.empty()) {
            std::map<int32_t, std::vector<uint32_t>> hinted;
            for (size_t t = 0; t < T.nt; t++) {
                if (unconf[t] && !seen[t] && hints[t] >= 0) hinted[hints[t]].push_back(static_cast<uint32_t>(t));
            }
            for (auto& kv : hinted) {
                std::vector<uint32_t> expanded = kv.second;
                std::vector<char> inH(T.nt, 0);
                for (const uint32_t t : expanded) inH[t] = 1;
                // 補進沿平滑邊相接且未被其他提示標記的遺漏三角形
                for (size_t qi = 0; qi < expanded.size(); qi++) {
                    const uint32_t t = expanded[qi];
                    for (int k = 0; k < 3; k++) {
                        const uint32_t t2 = static_cast<uint32_t>(T.twin[t * 3 + k] / 3);
                        if (!unconf[t2] || seen[t2] || inH[t2] || hints[t2] >= 0 || T.n[t].Dot(T.n[t2]) < COS_SMOOTH) continue;
                        inH[t2] = 1;
                        expanded.push_back(t2);
                    }
                }
                if (try_add_cyl(expanded, true, override_for(expanded))) {
                    for (const uint32_t t : expanded) seen[t] = 1;
                }
            }
            // 分區認走一部分後，剩下的相接塊可能變成單一曲面
            fit_smooth_comps();
        }
    }

    // ---- 3~6. 區域、邊界鏈、共享邊與建面（單張曲面失敗時只捨棄該曲面重試） ----
    std::vector<MeshRegion> regions;
    std::vector<int> regionOf(T.nt, -1);
    std::vector<TopoDS_Shape> faces;
    uint32_t nPlanes = 0, nCyls = 0, nOthers = 0;
    const size_t maxAttempts = cyls.size() + 1;
    bool built = false;
    for (size_t attempt = 0; attempt < maxAttempts; attempt++) {
        // 拆分只為了讓曲面建得起來；沒有任何曲面可建就不必多出那些面
        if (split && std::none_of(cyls.begin(), cyls.end(), [](const RevFit& c) { return c.alive; })) return TopoDS_Shape();
        // ---- 3. 區域（圓柱彼此相鄰時，淘汰面積較小者） ----
        regions.clear();
        std::fill(regionOf.begin(), regionOf.end(), -1);
        for (int iter = 0; iter < 6; iter++) {
            regions.clear();
            std::fill(regionOf.begin(), regionOf.end(), -1);
            std::vector<int> cylRegion(cyls.size(), -1);
            for (size_t c = 0; c < cyls.size(); c++) {
                if (!cyls[c].alive) continue;
                cylRegion[c] = static_cast<int>(regions.size());
                MeshRegion r;
                r.isCyl = true;
                r.cyl = static_cast<int>(c);
                for (const int g : cyls[c].groups) r.tris.insert(r.tris.end(), groups[g].tris.begin(), groups[g].tris.end());
                regions.push_back(std::move(r));
            }
            for (size_t g = 0; g < groups.size(); g++) {
                if (groups[g].cyl >= 0 && cyls[groups[g].cyl].alive) continue;
                if (split && !groups[g].confirmed && groups[g].tris.size() > 1) {
                    // 曲面上的條帶頂點可能微幅扭曲而建不出平面，拆成單一三角形確保共面（面數倍增，只當備援）
                    for (const uint32_t t : groups[g].tris) {
                        MeshRegion r;
                        r.tris.push_back(t);
                        r.n = T.n[t];
                        regions.push_back(std::move(r));
                    }
                    continue;
                }
                MeshRegion r;
                r.tris = groups[g].tris;
                r.n = groups[g].n;
                regions.push_back(std::move(r));
            }
            for (size_t r = 0; r < regions.size(); r++)
                for (const uint32_t t : regions[r].tris) regionOf[t] = static_cast<int>(r);
            bool changed = false;
            for (size_t r = 0; r < regions.size(); r++) {
                if (!regions[r].isCyl) continue;
                for (const uint32_t t : regions[r].tris)
                    for (int k = 0; k < 3; k++) {
                        const int r2 = regionOf[T.twin[t * 3 + k] / 3];
                        if (r2 == static_cast<int>(r) || !regions[r2].isCyl) continue;
                        RevFit& a = cyls[regions[r].cyl];
                        RevFit& b = cyls[regions[r2].cyl];
                        if (!a.alive || !b.alive) continue;
                        // 兩張曲面若透過雙方都是 v 邊（同軸圓邊）相鄰，則兩張都保留
                        const uint32_t ea = T.tri[t][k], eb = T.tri[t][(k + 1) % 3];
                        auto isVEdge = [&](const RevFit& rf) {
                            auto ia = rf.mask.find(ea), ib = rf.mask.find(eb);
                            return ia != rf.mask.end() && ib != rf.mask.end() && ((ia->second & ib->second & 12) != 0);
                        };
                        if (isVEdge(a) && isVEdge(b)) continue;
                        (a.area < b.area ? a : b).alive = false;
                        changed = true;
                    }
            }
            if (!changed) break;
            if (iter == 5) return TopoDS_Shape();
        }

        // ---- 4. 節點與邊界鏈 ----
        const size_t nh = T.nt * 3;
        auto isBoundary = [&](size_t h) { return regionOf[h / 3] != regionOf[T.twin[h] / 3]; };
        std::vector<uint32_t> degree(T.nv, 0);
        std::vector<std::vector<uint32_t>> outB(T.nv);
        for (size_t h = 0; h < nh; h++) {
            if (!isBoundary(h)) continue;
            const uint32_t a = T.tri[h / 3][h % 3];
            degree[a]++;
            outB[a].push_back(static_cast<uint32_t>(h));
        }
        std::vector<char> isNode(T.nv, 0);
        for (size_t v = 0; v < T.nv; v++) isNode[v] = degree[v] > 0 && degree[v] != 2;
        for (const auto& c : cyls)
            if (c.alive)
                for (const uint32_t v : c.corners) isNode[v] = 1;
        auto hStart = [&](size_t h) { return T.tri[h / 3][h % 3]; };
        auto hEnd = [&](size_t h) { return T.tri[h / 3][(h % 3 + 1) % 3]; };
        std::vector<char> visited(nh, 0);
        std::vector<Chain> chains;
        auto trace = [&](size_t h0) -> bool {
            Chain c;
            c.left = regionOf[h0 / 3];
            c.right = regionOf[T.twin[h0] / 3];
            c.A = hStart(h0);
            c.vs.push_back(c.A);
            size_t h = h0;
            for (size_t guard = 0; guard <= nh; guard++) {
                visited[h] = 1;
                visited[T.twin[h]] = 1;
                const uint32_t e = hEnd(h);
                c.vs.push_back(e);
                if (isNode[e] || e == c.A) break;
                bool found = false;
                for (const uint32_t cand : outB[e])
                    if (regionOf[cand / 3] == c.left && !visited[cand]) { h = cand; found = true; break; }
                if (!found) return false;
            }
            c.B = c.vs.back();
            c.pure = !isNode[c.A];
            chains.push_back(std::move(c));
            return true;
        };
        for (size_t h = 0; h < nh; h++)
            if (isBoundary(h) && !visited[h] && isNode[hStart(h)] && !trace(h)) return TopoDS_Shape();
        for (size_t h = 0; h < nh; h++)
            if (isBoundary(h) && !visited[h] && !trace(h)) return TopoDS_Shape();

        // ---- 5. 共享邊 ----
        const double tolTopo = std::min(1e-4, diag * 1e-6);
        BRep_Builder bb;
        std::vector<TopoDS_Vertex> vtx(T.nv);
        auto V = [&](uint32_t v) -> TopoDS_Vertex& {
            if (vtx[v].IsNull()) {
                vtx[v] = BRepBuilderAPI_MakeVertex(T.p[v]).Vertex();
                if (useCyl) bb.UpdateVertex(vtx[v], tolTopo);
            }
            return vtx[v];
        };
        auto lineEdge = [&](uint32_t a, uint32_t b) {
            BRepBuilderAPI_MakeEdge me(V(a), V(b));
            if (!me.IsDone()) throw std::runtime_error("edge");
            TopoDS_Edge e = me.Edge();
            if (useCyl) bb.UpdateEdge(e, tolTopo);
            return e;
        };
        int badCyl = -1;
        for (auto& c : chains) {
            int cylIdx = -1;
            if (regions[c.left].isCyl) cylIdx = regions[c.left].cyl;
            else if (regions[c.right].isCyl) cylIdx = regions[c.right].cyl;
            if (cylIdx < 0) {
                const gp_XYZ pa = T.p[c.A].XYZ(), pb = T.p[c.B].XYZ();
                bool straight = c.A != c.B;
                if (straight) {
                    const gp_XYZ d = pb - pa;
                    const double len = d.Modulus();
                    if (len < 1e-9) straight = false;
                    for (size_t i = 1; straight && i + 1 < c.vs.size(); i++)
                        if (gp_XYZ(T.p[c.vs[i]].XYZ() - pa).Crossed(d).Modulus() / len > tolLine) straight = false;
                }
                if (straight) c.edges.push_back(lineEdge(c.A, c.B));
                else
                    for (size_t i = 0; i + 1 < c.vs.size(); i++) c.edges.push_back(lineEdge(c.vs[i], c.vs[i + 1]));
                continue;
            }
            const RevFit& cf = cyls[cylIdx];
            int m = 15;
            for (const uint32_t v : c.vs) {
                const auto it = cf.mask.find(v);
                if (it == cf.mask.end()) { m = -1; break; }
                m &= it->second;
            }
            if (m < 0) { badCyl = cylIdx; break; }
            if (m & 3) {
                if (c.A == c.B) { badCyl = cylIdx; break; }
                c.edges.push_back(lineEdge(c.A, c.B));
            } else if (m & 12) {
                const bool closed = c.vs.front() == c.vs.back();
                double zAvg = 0;
                for (const uint32_t v : c.vs) zAvg += (T.p[v].XYZ() - cf.o).Dot(cf.a);
                zAvg /= static_cast<double>(c.vs.size());
                double vEdge = zAvg;
                if (cf.kind != 0) {
                    if ((m & 12) == 4) vEdge = cf.v0;
                    else if ((m & 12) == 8) vEdge = cf.v1;
                    else vEdge = std::abs(zAvg - rev_height(cf, cf.v0)) <= std::abs(zAvg - rev_height(cf, cf.v1)) ? cf.v0 : cf.v1;
                }
                const gp_XYZ center = cf.o + cf.a * rev_height(cf, vEdge);
                const double edgeR = rev_rho(cf, vEdge);
                if (!(edgeR > 1e-6)) { badCyl = cylIdx; break; }
                if (closed) {
                    if (!cf.full) { badCyl = cylIdx; break; }
                    gp_XYZ xd = cf.x;
                    if (!c.pure) {
                        xd = T.p[c.A].XYZ() - center;
                        xd -= cf.a * xd.Dot(cf.a);
                        if (xd.Modulus() < 1e-9) { badCyl = cylIdx; break; }
                        xd.Normalize();
                    }
                    const gp_Circ circ(gp_Ax2(gp_Pnt(center), gp_Dir(cf.a), gp_Dir(xd)), edgeR);
                    BRepBuilderAPI_MakeEdge me(circ, 0.0, TWO_PI);
                    if (!me.IsDone()) { badCyl = cylIdx; break; }
                    TopoDS_Edge e = me.Edge();
                    bb.UpdateEdge(e, tolPlane);
                    c.edges.push_back(e);
                } else {
                    gp_XYZ mid = c.vs.size() > 2 ? T.p[c.vs[c.vs.size() / 2]].XYZ() : (T.p[c.A].XYZ() + T.p[c.B].XYZ()) / 2.0;
                    gp_XYZ d = mid - center;
                    d -= cf.a * d.Dot(cf.a);
                    if (d.Modulus() < 1e-9) { badCyl = cylIdx; break; }
                    d.Normalize();
                    const gp_Pnt midOnCircle(center + d * edgeR);
                    GC_MakeArcOfCircle arc(T.p[c.A], midOnCircle, T.p[c.B]);
                    if (!arc.IsDone()) { badCyl = cylIdx; break; }
                    BRepBuilderAPI_MakeEdge me(arc.Value(), V(c.A), V(c.B));
                    if (!me.IsDone()) { badCyl = cylIdx; break; }
                    TopoDS_Edge e = me.Edge();
                    bb.UpdateEdge(e, tolPlane);
                    c.edges.push_back(e);
                }
            } else {
                badCyl = cylIdx;
                break;
            }
        }
        if (badCyl >= 0) { cyls[badCyl].alive = false; continue; }

        // ---- 6. 各區域的面 ----
        std::vector<std::vector<Use>> uses(regions.size());
        for (size_t ci = 0; ci < chains.size(); ci++) {
            uses[chains[ci].left].push_back({static_cast<int>(ci), true});
            uses[chains[ci].right].push_back({static_cast<int>(ci), false});
        }
        faces.resize(regions.size());
        nPlanes = 0;
        nCyls = 0;
        nOthers = 0;
        for (size_t r = 0; r < regions.size(); r++) {
            const MeshRegion& R = regions[r];
            if (R.isCyl) {
                const RevFit& cf = cyls[R.cyl];
                occ::handle<Geom_Surface> surf;
                if (cf.kind == 1) {
                    surf = new Geom_ConicalSurface(gp_Ax3(gp_Pnt(cf.o), gp_Dir(cf.a), gp_Dir(cf.x)), cf.semi, cf.R);
                } else if (cf.kind == 2) {
                    surf = new Geom_SphericalSurface(gp_Ax3(gp_Pnt(cf.o), gp_Dir(cf.a), gp_Dir(cf.x)), cf.R);
                } else if (cf.kind == 3) {
                    surf = new Geom_ToroidalSurface(gp_Ax3(gp_Pnt(cf.o), gp_Dir(cf.a), gp_Dir(cf.x)), cf.R, cf.r);
                } else {
                    surf = new Geom_CylindricalSurface(gp_Ax3(gp_Pnt(cf.o), gp_Dir(cf.a), gp_Dir(cf.x)), cf.R);
                }
                BRepBuilderAPI_MakeFace mf(surf, 0.0, cf.span, cf.v0, cf.v1, 1e-6);
                if (!mf.IsDone()) { badCyl = R.cyl; break; }
                TopoDS_Shape f = mf.Face();
                if (cf.inward) f = f.Reversed();
                faces[r] = f;
                if (cf.kind == 0) nCyls++;
                else nOthers++;
                continue;
            }
            // 平面：把邊界鏈接成迴圈
            auto& us = uses[r];
            std::unordered_map<uint32_t, std::vector<size_t>> byStart;
            auto useStart = [&](const Use& u) { return u.fwd ? chains[u.chain].A : chains[u.chain].B; };
            auto useEnd = [&](const Use& u) { return u.fwd ? chains[u.chain].B : chains[u.chain].A; };
            for (size_t i = 0; i < us.size(); i++) byStart[useStart(us[i])].push_back(i);
            std::vector<std::vector<size_t>> loops;
            for (size_t i = 0; i < us.size(); i++) {
                if (us[i].used) continue;
                std::vector<size_t> loop;
                size_t cur = i;
                const uint32_t first = useStart(us[i]);
                for (size_t guard = 0; guard <= us.size(); guard++) {
                    us[cur].used = true;
                    loop.push_back(cur);
                    const uint32_t e = useEnd(us[cur]);
                    if (e == first) break;
                    bool found = false;
                    for (const size_t cand : byStart[e])
                        if (!us[cand].used) { cur = cand; found = true; break; }
                    if (!found) return TopoDS_Shape();
                }
                if (useEnd(us[loop.back()]) != first) return TopoDS_Shape();
                loops.push_back(std::move(loop));
            }
            if (loops.empty()) return TopoDS_Shape();
            // 外圈：對區域法向的有號面積最大者
            size_t outer = 0;
            double best = -1e300;
            for (size_t li = 0; li < loops.size(); li++) {
                std::vector<uint32_t> pts;
                for (const size_t ui : loops[li]) {
                    const Chain& ch = chains[us[ui].chain];
                    if (us[ui].fwd) for (size_t k = 0; k + 1 < ch.vs.size(); k++) pts.push_back(ch.vs[k]);
                    else for (size_t k = ch.vs.size() - 1; k > 0; k--) pts.push_back(ch.vs[k]);
                }
                gp_XYZ sum(0, 0, 0);
                for (size_t k = 0; k < pts.size(); k++) sum += T.p[pts[k]].XYZ().Crossed(T.p[pts[(k + 1) % pts.size()]].XYZ());
                const double sa = sum.Dot(R.n) / 2;
                if (sa > best) { best = sa; outer = li; }
            }
            std::vector<TopoDS_Wire> wires;
            for (const auto& loop : loops) {
                BRepBuilderAPI_MakeWire mw;
                for (const size_t ui : loop) {
                    const Chain& ch = chains[us[ui].chain];
                    if (us[ui].fwd) for (const auto& e : ch.edges) mw.Add(e);
                    else for (size_t k = ch.edges.size(); k > 0; k--) mw.Add(TopoDS::Edge(ch.edges[k - 1].Reversed()));
                }
                if (!mw.IsDone()) return TopoDS_Shape();
                wires.push_back(mw.Wire());
            }
            // 單一三角形一定共面；細長三角形讓 OCCT 找平面會失敗，直接給定平面
            const bool single = R.tris.size() == 1;
            std::unique_ptr<BRepBuilderAPI_MakeFace> mfp = single
                ? std::make_unique<BRepBuilderAPI_MakeFace>(gp_Pln(T.p[T.tri[R.tris[0]][0]], gp_Dir(R.n)), wires[outer], true)
                : std::make_unique<BRepBuilderAPI_MakeFace>(wires[outer], true);
            if (!mfp->IsDone() && !single) {
                // 邊界頂點來自曲面切線處的三角形，偏離平面約 1e-3 mm，OCCT 從邊界找平面會失敗；
                // 改用外圈頂點的最小平方平面當底面，偏差由後面的 sewing 容差吸收
                std::vector<uint32_t> ov;
                for (const size_t ui : loops[outer])
                    for (const uint32_t v : chains[us[ui].chain].vs) ov.push_back(v);
                gp_XYZ c(0, 0, 0);
                for (const uint32_t v : ov) c += T.p[v].XYZ();
                c /= static_cast<double>(ov.size());
                double M[3][3] = {{0, 0, 0}, {0, 0, 0}, {0, 0, 0}};
                for (const uint32_t v : ov) {
                    const gp_XYZ q = T.p[v].XYZ() - c;
                    const double qq[3] = {q.X(), q.Y(), q.Z()};
                    for (int i = 0; i < 3; i++)
                        for (int j = 0; j < 3; j++) M[i][j] += qq[i] * qq[j];
                }
                double w[3], V[3][3];
                eig3(M, w, V);
                int mi = 0;
                for (int i = 1; i < 3; i++)
                    if (w[i] < w[mi]) mi = i;
                gp_XYZ nrm(V[0][mi], V[1][mi], V[2][mi]);
                if (nrm.Modulus() > 1e-12) {
                    nrm.Normalize();
                    if (nrm.Dot(R.n) < 0) nrm.Reverse();
                    mfp = std::make_unique<BRepBuilderAPI_MakeFace>(gp_Pln(gp_Pnt(c.X(), c.Y(), c.Z()), gp_Dir(nrm)), wires[outer], true);
                }
            }
            BRepBuilderAPI_MakeFace& mf = *mfp;
            if (!mf.IsDone()) return TopoDS_Shape();
            for (size_t li = 0; li < wires.size(); li++)
                if (li != outer) mf.Add(wires[li]);
            TopoDS_Face f = mf.Face();
            if (R.tris.size() > 1) {
                try {
                    ShapeFix_Face fix(f);
                    fix.Perform();
                    f = fix.Face();
                } catch (const Standard_Failure&) {
                }
            }
            BRepAdaptor_Surface ad(f, true);
            if (ad.GetType() != GeomAbs_Plane) return TopoDS_Shape();
            if (plane_normal(ad, f).Dot(gp_Vec(R.n)) < 0) f = TopoDS::Face(f.Reversed());
            faces[r] = f;
            if (R.tris.size() >= 2) nPlanes++;
        }
        if (badCyl >= 0) { cyls[badCyl].alive = false; continue; }

        built = true;
        break;
    }
    if (!built) return TopoDS_Shape();

    // ---- 7. 殼與實體 ----
    BRep_Builder bb;
    std::vector<int> comp(T.nt, -1);
    int ncomp = 0;
    for (size_t s = 0; s < T.nt; s++) {
        if (comp[s] >= 0) continue;
        std::vector<uint32_t> stack{static_cast<uint32_t>(s)};
        comp[s] = ncomp;
        while (!stack.empty()) {
            const uint32_t t = stack.back();
            stack.pop_back();
            for (int k = 0; k < 3; k++) {
                const uint32_t t2 = static_cast<uint32_t>(T.twin[t * 3 + k] / 3);
                if (comp[t2] >= 0) continue;
                comp[t2] = ncomp;
                stack.push_back(t2);
            }
        }
        ncomp++;
    }
    std::vector<std::vector<size_t>> compRegions(ncomp);
    for (size_t r = 0; r < regions.size(); r++) compRegions[comp[regions[r].tris[0]]].push_back(r);
    const bool needSew = !cyls.empty() && std::any_of(cyls.begin(), cyls.end(), [](const RevFit& c) { return c.alive; });
    std::vector<TopoDS_Shape> solids;
    for (const auto& rs : compRegions) {
        TopoDS_Shape shell;
        if (needSew) {
            bool sewn = false;
            for (const double tol : {std::max(diag * 1e-4, 5e-3), 0.02, 0.05}) {
                BRepBuilderAPI_Sewing sew(tol, true, true, true, false);
                for (const size_t r : rs) sew.Add(faces[r]);
                sew.Perform();
                if (sew.NbFreeEdges() != 0) continue;
                shell = sew.SewedShape();
                sewn = true;
                break;
            }
            if (!sewn) return TopoDS_Shape();
            for (TopExp_Explorer ex(shell, TopAbs_SHELL); ex.More(); ex.Next()) {
                const TopoDS_Shape so = solid_from_shell(ex.Current());
                if (count(so, TopAbs_SOLID) >= 1 && plain_volume(so) > 1e-9) solids.push_back(so);
            }
        } else {
            TopoDS_Shell sh;
            bb.MakeShell(sh);
            for (const size_t r : rs) bb.Add(sh, TopoDS::Face(faces[r]));
            const TopoDS_Shape so = solid_from_shell(sh);
            if (count(so, TopAbs_SOLID) >= 1 && plain_volume(so) > 1e-9) solids.push_back(so);
        }
    }
    if (solids.empty()) return TopoDS_Shape();
    const TopoDS_Shape res = compound_or_single(solids);
    if (count(res, TopAbs_SOLID) < 1) return TopoDS_Shape();

    // ---- 8. 守門員：體積與有效性 ----
    double meshVol = 0;
    for (size_t t = 0; t < T.nt; t++) {
        const gp_XYZ &a = T.p[T.tri[t][0]].XYZ(), &b = T.p[T.tri[t][1]].XYZ(), &c = T.p[T.tri[t][2]].XYZ();
        meshVol += a.Dot(b.Crossed(c)) / 6;
    }
    meshVol = std::abs(meshVol);
    const double resVol = std::abs(plain_volume(res));
    const double volTol = needSew ? 0.025 : 2e-3;
    if (!(meshVol > 1e-9) || std::abs(resVol - meshVol) / meshVol > volTol) return TopoDS_Shape();
    if (regions.size() <= 3000 && !BRepCheck_Analyzer(res).IsValid()) return TopoDS_Shape();
    outPlanes = nPlanes;
    outCyls = nCyls;
    outOthers = nOthers;
    return res;
}

TopoDS_Shape region_solid_safe(rust::Slice<const float> P, rust::Slice<const uint32_t> I, bool useCyl, bool split, rust::Slice<const int32_t> hints, rust::Slice<const double> prims, uint32_t& planes, uint32_t& cyls, uint32_t& others) {
    try {
        return region_solid(P, I, useCyl, split, hints, prims, planes, cyls, others);
    } catch (const std::exception&) {
    }
    return TopoDS_Shape();
}

} // namespace

// positions＝焊接後頂點；indices＝原始三角形；filled＝補過小洞的三角形（畫面端 fillSmallHoles）
// mode：0＝保留所有三角面；1＝合併共面三角形；2＝再把平滑相接的曲面還原成解析曲面，任何一步驗證失敗自動退回前一種
// prims：Rust 端擬合好的曲面參數，每張 11 個數（種類加 10 個參數），索引對應 hints 的編號；空陣列＝全部在這裡擬合
std::unique_ptr<D123Shape> d123_mesh_solid_hinted(rust::Slice<const float> positions, rust::Slice<const uint32_t> indices, rust::Slice<const uint32_t> filled, uint32_t mode, rust::Slice<const int32_t> hints, rust::Slice<const double> prims, uint32_t& out_planes, uint32_t& out_cylinders, uint32_t& out_others) {
    out_planes = 0;
    out_cylinders = 0;
    out_others = 0;
    const size_t nv = positions.size() / 3;
    for (const auto& list : {indices, filled})
        for (const uint32_t i : list)
            if (i >= nv) throw std::runtime_error("網格資料不正確");
    if (!hints.empty() && hints.size() != filled.size() / 3)
        throw std::runtime_error("網格資料不正確");
    if (mode >= 1) {
        const rust::Slice<const int32_t> noHints;
        const rust::Slice<const double> noPrims;
        struct Attempt { bool cyl; bool split; rust::Slice<const int32_t> h; rust::Slice<const double> p; };
        std::vector<Attempt> attempts;
        if (mode >= 2) {
            if (!hints.empty()) {
                attempts.push_back({true, false, hints, prims});
                attempts.push_back({true, true, hints, prims});
            }
            attempts.push_back({true, false, noHints, noPrims});
            attempts.push_back({true, true, noHints, noPrims});
        }
        attempts.push_back({false, false, noHints, noPrims});
        for (const auto& a : attempts) {
            uint32_t pl = 0, cy = 0, oth = 0;
            const TopoDS_Shape s = region_solid_safe(positions, filled, a.cyl, a.split, a.h, a.p, pl, cy, oth);
            if (!s.IsNull()) {
                out_planes = pl;
                out_cylinders = cy;
                out_others = oth;
                return wrap(s);
            }
        }
    }
    TopoDS_Shape s = manifold_solids(positions, filled);
    if (s.IsNull()) s = sewn_solids(positions, indices);
    return wrap(mode >= 1 ? unify_faces(s) : s);
}

std::unique_ptr<D123Shape> d123_mesh_solid(rust::Slice<const float> positions, rust::Slice<const uint32_t> indices, rust::Slice<const uint32_t> filled, uint32_t mode, uint32_t& out_planes, uint32_t& out_cylinders) {
    uint32_t others = 0;
    return d123_mesh_solid_hinted(positions, indices, filled, mode, rust::Slice<const int32_t>{}, rust::Slice<const double>{}, out_planes, out_cylinders, others);
}

// ==================== 曲面辨識重建（比照 V15 src/geom/meshRebuild.ts） ====================

namespace {

struct Recipe {
    rust::Slice<const double> d;
    size_t at = 0;
    double next() {
        if (at >= d.size()) throw std::runtime_error("重建資料長度不足");
        return d[at++];
    }
    gp_Pnt pnt() {
        const double x = next(), y = next(), z = next();
        return gp_Pnt(x, y, z);
    }
};

/** 圓弧；共線退回直線，圓弧建立失敗退回兩段直線 */
void arc_or_line(std::vector<TopoDS_Edge>& out, const gp_Pnt& a, const gp_Pnt& mid, const gp_Pnt& b) {
    const gp_Vec u(a, b), v(a, mid);
    const double chord = u.Magnitude();
    if (chord < 1e-7) return;
    if (u.Crossed(v).Magnitude() / chord < 1e-3) {
        out.push_back(BRepBuilderAPI_MakeEdge(a, b).Edge());
        return;
    }
    try {
        GC_MakeArcOfCircle mk(a, mid, b);
        if (mk.IsDone()) {
            const occ::handle<Geom_Curve> curve(mk.Value().get());
            BRepBuilderAPI_MakeEdge ed(curve);
            if (ed.IsDone()) { out.push_back(ed.Edge()); return; }
        }
    } catch (const Standard_Failure&) {
    }
    out.push_back(BRepBuilderAPI_MakeEdge(a, mid).Edge());
    out.push_back(BRepBuilderAPI_MakeEdge(mid, b).Edge());
}

TopoDS_Wire wire_of(const std::vector<TopoDS_Edge>& edges) {
    BRepBuilderAPI_MakeWire mw;
    for (const auto& e : edges) mw.Add(e);
    if (!mw.IsDone()) throw std::runtime_error("輪廓封閉線建立失敗");
    return mw.Wire();
}

// 邊清單：數量，每條＝0 直線 a b｜1 圓弧 a mid b｜2 圓 中心 法向 半徑
TopoDS_Wire read_wire(Recipe& r) {
    const int n = static_cast<int>(r.next());
    std::vector<TopoDS_Edge> edges;
    for (int i = 0; i < n; i++) {
        const int kind = static_cast<int>(r.next());
        if (kind == 0) {
            const gp_Pnt a = r.pnt(), b = r.pnt();
            edges.push_back(BRepBuilderAPI_MakeEdge(a, b).Edge());
        } else if (kind == 1) {
            const gp_Pnt a = r.pnt(), mid = r.pnt(), b = r.pnt();
            arc_or_line(edges, a, mid, b);
        } else {
            const gp_Pnt c = r.pnt(), nrm = r.pnt();
            const double radius = r.next();
            BRepBuilderAPI_MakeEdge ed(gp_Circ(gp_Ax2(c, gp_Dir(nrm.XYZ())), radius));
            if (!ed.IsDone()) throw std::runtime_error("圓形邊建立失敗");
            edges.push_back(ed.Edge());
        }
    }
    return wire_of(edges);
}

TopoDS_Face required_face(const TopoDS_Wire& w) {
    BRepBuilderAPI_MakeFace mk(w, true);
    if (!mk.IsDone()) throw std::runtime_error("重建斷面建立失敗");
    return mk.Face();
}

const gp_Ax1 Z_AXIS(gp_Pnt(0, 0, 0), gp_Dir(0, 0, 1));

TopoDS_Shape revolved(const TopoDS_Face& face) {
    TopoDS_Shape s = BRepPrimAPI_MakeRevol(face, Z_AXIS, true).Shape();
    if (plain_volume(s) < 0) s = BRepPrimAPI_MakeRevol(TopoDS::Face(face.Reversed()), Z_AXIS, true).Shape();
    return s;
}

TopoDS_Shape extruded(const TopoDS_Face& face, double height) {
    TopoDS_Shape s = BRepPrimAPI_MakePrism(face, gp_Vec(0, 0, height), false, true).Shape();
    if (plain_volume(s) < 0) s = BRepPrimAPI_MakePrism(TopoDS::Face(face.Reversed()), gp_Vec(0, 0, height), false, true).Shape();
    return s;
}

TopoDS_Shape turned_z(const TopoDS_Shape& s, double degrees) {
    gp_Trsf t;
    t.SetRotation(Z_AXIS, degrees * M_PI / 180);
    return BRepBuilderAPI_Transform(s, t, true).Shape();
}

TopoDS_Shape hex_prism(double radius, double z, double height, double angle) {
    gp_Pnt pts[6];
    for (int k = 0; k < 6; k++) {
        const double a = angle + (k * M_PI) / 3;
        pts[k] = gp_Pnt(radius * std::cos(a), radius * std::sin(a), z);
    }
    BRepBuilderAPI_MakeWire mw;
    for (int k = 0; k < 6; k++) mw.Add(BRepBuilderAPI_MakeEdge(pts[k], pts[(k + 1) % 6]).Edge());
    return prism_of(mw.Wire(), gp_Vec(0, 0, height));
}

TopoDS_Shape unify_if_same(const TopoDS_Shape& s) {
    try {
        const double v0 = plain_volume(s);
        const uint32_t n0 = count(s, TopAbs_SOLID);
        ShapeUpgrade_UnifySameDomain u(s, true, true, false);
        u.Build();
        const TopoDS_Shape out = u.Shape();
        if (count(out, TopAbs_SOLID) == n0 && std::abs(plain_volume(out) - v0) <= 1e-5 * std::max(1.0, std::abs(v0))) return out;
    } catch (const Standard_Failure&) {
    }
    return s;
}

/** 軸向開槽：寬、底面高度、總高、半長、旋轉角度（度） */
TopoDS_Shape cut_slot(const TopoDS_Shape& s, Recipe& r) {
    const double width = r.next(), z = r.next(), height = r.next(), half = r.next(), degrees = r.next();
    const TopoDS_Shape box = BRepPrimAPI_MakeBox(gp_Pnt(-half, -width * 0.5, z), 2 * half, width, height).Shape();
    return BRepAlgoAPI_Cut(s, turned_z(box, degrees)).Shape();
}

// 若旋轉輪廓為無切槽的近軸半圓（整顆球），直接建立標準球體，避免離散圓弧圓心微偏軸線導致自交破面
bool try_rebuild_sphere(Recipe& r, TopoDS_Shape& out) {
    const size_t saved = r.at;
    const int n = static_cast<int>(r.next());
    if (n < 2) { r.at = saved; return false; }

    int arc_count = 0;
    double z_min = 1e30, z_max = -1e30, x_max = 0.0, axis_span = 0.0;
    std::vector<gp_Pnt> arc_pts;
    bool ok = true;

    auto track = [&](const gp_Pnt& p) {
        z_min = std::min(z_min, p.Z());
        z_max = std::max(z_max, p.Z());
        x_max = std::max(x_max, p.X());
    };

    for (int i = 0; i < n && ok; i++) {
        const int kind = static_cast<int>(r.next());
        if (kind == 0) {
            const gp_Pnt a = r.pnt(), b = r.pnt();
            track(a);
            track(b);
            if (std::abs(a.X()) > 1e-3 || std::abs(b.X()) > 1e-3 || std::abs(a.Y()) > 1e-6 || std::abs(b.Y()) > 1e-6) {
                ok = false;
            } else {
                axis_span = std::max(axis_span, std::abs(a.Z() - b.Z()));
            }
        } else if (kind == 1) {
            const gp_Pnt a = r.pnt(), mid = r.pnt(), b = r.pnt();
            track(a); track(mid); track(b);
            arc_pts.push_back(a);
            arc_pts.push_back(mid);
            arc_pts.push_back(b);
            arc_count++;
        } else {
            ok = false;
        }
    }
    const bool has_slot = ok && (r.next() != 0);
    r.at = saved;
    if (!ok || has_slot || arc_count == 0) return false;

    const double radius = 0.5 * (z_max - z_min);
    const double zc = 0.5 * (z_min + z_max);
    const double tol = 0.03 * radius + 0.05;
    if (!(radius > 1e-4) || axis_span < 1.8 * radius || std::abs(x_max - radius) > tol) return false;
    for (const auto& p : arc_pts) {
        if (p.X() < -1e-4) return false;
        const double d = std::hypot(p.X(), p.Z() - zc);
        if (std::abs(d - radius) > tol) return false;
    }
    out = moved_z(BRepPrimAPI_MakeSphere(radius).Shape(), zc);
    return true;
}

TopoDS_Shape rebuild_revolve(Recipe& r) {
    TopoDS_Shape sphere;
    if (try_rebuild_sphere(r, sphere)) return sphere;
    TopoDS_Shape s = revolved(required_face(read_wire(r)));
    if (r.next() != 0) s = cut_slot(s, r);
    return unify_if_same(s);
}

TopoDS_Shape rebuild_extrude(Recipe& r) {
    const TopoDS_Wire outer = read_wire(r);
    const double height = r.next();
    TopoDS_Shape s = extruded(BRepBuilderAPI_MakeFace(outer, true).Face(), height);
    const int holes = static_cast<int>(r.next());
    for (int i = 0; i < holes; i++) {
        const TopoDS_Shape prism = extruded(BRepBuilderAPI_MakeFace(read_wire(r), true).Face(), height + 0.2);
        s = BRepAlgoAPI_Cut(s, prism).Shape();
    }
    return unify_if_same(s);
}

TopoDS_Shape rebuild_helical(Recipe& r) {
    TopoDS_Shape body = revolved(BRepBuilderAPI_MakeFace(read_wire(r), true).Face());
    if (r.next() != 0) { // 六角頭
        const double radius = r.next(), z = r.next(), height = r.next(), angle = r.next();
        const D123Shape a{body}, b{hex_prism(radius, z, height, angle)};
        body = d123_bool(0, a, b)->shape;
    }
    const int drive = static_cast<int>(r.next());
    if (drive == 1) body = cut_slot(body, r);
    else if (drive == 2) {
        const double radius = r.next(), z = r.next(), height = r.next();
        body = BRepAlgoAPI_Cut(body, hex_prism(radius, z, height, 0)).Shape();
    } else if (drive == 3) {
        const double radius = r.next(), z = r.next(), height = r.next();
        body = BRepAlgoAPI_Cut(body, moved_z(BRepPrimAPI_MakeCylinder(radius, height).Shape(), z)).Shape();
    }
    // 變半徑螺旋線 B-Spline 與凹弧牙型 Frenet 掃掠
    const double depth = r.next(), drMid = r.next(), crestHalf = r.next(), rootHalf = r.next(), midHalf = r.next(), pitch = r.next();
    const int n = static_cast<int>(r.next());
    if (n < 2 || n > 100000) throw std::runtime_error("螺旋路徑資料不正確");
    TColgp_Array1OfPnt poles(1, n);
    for (int i = 1; i <= n; i++) poles.SetValue(i, r.pnt());
    GeomAPI_PointsToBSpline spline(poles, 3, 8, GeomAbs_C2, 1e-3);
    if (!spline.IsDone()) throw std::runtime_error("螺旋路徑 B-Spline 建立失敗");
    const occ::handle<Geom_BSplineCurve> curve = spline.Curve();
    const occ::handle<Geom_Curve> spine_curve(curve.get());
    const TopoDS_Wire spine = BRepBuilderAPI_MakeWire(BRepBuilderAPI_MakeEdge(spine_curve).Edge()).Wire();

    const gp_Pnt p0 = curve->Value(curve->FirstParameter());
    const double r0 = std::hypot(p0.X(), p0.Y()), th0 = std::atan2(p0.Y(), p0.X()), z0 = p0.Z();
    auto rad = [&](double rr, double zz) { return gp_Pnt(rr * std::cos(th0), rr * std::sin(th0), zz); };
    std::vector<TopoDS_Edge> tooth;
    if (crestHalf > 0.03 * pitch) {
        arc_or_line(tooth, rad(r0 - depth, z0 - rootHalf), rad(r0 - drMid, z0 - midHalf), rad(r0, z0 - crestHalf));
        tooth.push_back(BRepBuilderAPI_MakeEdge(rad(r0, z0 - crestHalf), rad(r0, z0 + crestHalf)).Edge());
        arc_or_line(tooth, rad(r0, z0 + crestHalf), rad(r0 - drMid, z0 + midHalf), rad(r0 - depth, z0 + rootHalf));
    } else {
        arc_or_line(tooth, rad(r0 - depth, z0 - rootHalf), rad(r0 - drMid, z0 - midHalf), rad(r0, z0));
        arc_or_line(tooth, rad(r0, z0), rad(r0 - drMid, z0 + midHalf), rad(r0 - depth, z0 + rootHalf));
    }
    tooth.push_back(BRepBuilderAPI_MakeEdge(rad(r0 - depth, z0 + rootHalf), rad(r0 - depth, z0 - rootHalf)).Edge());
    const TopoDS_Wire toothWire = wire_of(tooth);

    BRepOffsetAPI_MakePipeShell pipe(spine);
    pipe.SetMode(true); // Frenet
    pipe.Add(toothWire, false, false);
    pipe.Build();
    if (!pipe.IsDone()) throw std::runtime_error("螺旋牙紋掃掠失敗");
    pipe.MakeSolid();
    BRepAlgoAPI_Fuse fuse(body, pipe.Shape());
    if (!fuse.IsDone()) throw std::runtime_error("螺旋牙紋布林合併失敗");
    TopoDS_Shape res = fuse.Shape();
    if (r.next() != 0) { // 平尾：裁掉超出總長的牙紋
        const double half = r.next(), length = r.next();
        const TopoDS_Shape box = BRepPrimAPI_MakeBox(gp_Pnt(-half, -half, 0), 2 * half, 2 * half, length).Shape();
        BRepAlgoAPI_Common common(res, box);
        if (common.IsDone()) res = common.Shape();
    }
    return res;
}

} // namespace

// kind：0 旋轉體、1 螺旋扣件、2 擠出輪廓。資料由畫面端 src/geom/meshPlan.ts 產生
std::unique_ptr<D123Shape> d123_rebuild(uint32_t kind, rust::Slice<const double> data) {
    Recipe r{data};
    if (kind == 0) return wrap(rebuild_revolve(r));
    if (kind == 1) return wrap(rebuild_helical(r));
    if (kind == 2) return wrap(rebuild_extrude(r));
    throw std::runtime_error("未知的重建類型");
}

// poles：每片 4×4×3（i、j、xyz）。第 0 列收斂成一點，退化邊交給 MakeFace 建。
// 錯誤只丟英文代碼，使用者訊息由 engine 轉換。
std::unique_ptr<D123Shape> d123_bezier_solid(rust::Slice<const double> poles, double sew_tol, uint32_t& out_faces) {
    if (poles.size() == 0 || poles.size() % 48 != 0 || !(sew_tol > 0)) throw std::runtime_error("bezier:bad_input");
    BRepBuilderAPI_Sewing sew(sew_tol);
    for (size_t at = 0; at < poles.size(); at += 48) {
        TColgp_Array2OfPnt arr(1, 4, 1, 4);
        for (int i = 0; i < 4; i++)
            for (int j = 0; j < 4; j++) {
                const size_t k = at + (i * 4 + j) * 3;
                arr.SetValue(i + 1, j + 1, gp_Pnt(poles[k], poles[k + 1], poles[k + 2]));
            }
        Handle(Geom_BezierSurface) surf = new Geom_BezierSurface(arr);
        BRepBuilderAPI_MakeFace mk(surf, Precision::Confusion());
        if (!mk.IsDone()) throw std::runtime_error("bezier:invalid");
        sew.Add(mk.Face());
    }
    sew.Perform();
    const TopoDS_Shape sewn = sew.SewedShape();
    if (sewn.IsNull()) throw std::runtime_error("bezier:sew");
    TopoDS_Shell shell;
    int shells = 0;
    for (TopExp_Explorer ex(sewn, TopAbs_SHELL); ex.More(); ex.Next(), shells++) shell = TopoDS::Shell(ex.Current());
    // 沒被縫進 shell 的散面也算縫合失敗
    uint32_t total = 0, inside = 0;
    for (TopExp_Explorer ex(sewn, TopAbs_FACE); ex.More(); ex.Next()) total++;
    if (shells == 1)
        for (TopExp_Explorer ex(shell, TopAbs_FACE); ex.More(); ex.Next()) inside++;
    if (shells != 1 || inside != total) throw std::runtime_error("bezier:sew");
    if (!BRep_Tool::IsClosed(shell)) throw std::runtime_error("bezier:open");
    ShapeFix_Solid fix(BRepBuilderAPI_MakeSolid(shell).Solid());
    fix.Perform();
    const TopoDS_Shape solid = fix.Solid();
    if (solid.IsNull() || !BRepCheck_Analyzer(solid).IsValid()) throw std::runtime_error("bezier:invalid");
    out_faces = inside;
    return wrap(solid);
}

namespace {

bool asm_is_overridden(const Interface_Graph& graph, const Handle(StepVisual_StyledItem)& style, bool root) {
    if (root) return false;
    Interface_EntityIterator it = graph.Sharings(style);
    for (it.Start(); it.More(); it.Next()) {
        Handle(StepVisual_OverRidingStyledItem) over = Handle(StepVisual_OverRidingStyledItem)::DownCast(it.Value());
        if (over.IsNull()) continue;
        Interface_EntityIterator it2 = graph.Sharings(over);
        for (it2.Start(); it2.More(); it2.Next()) {
            const Handle(Standard_Transient)& item = it2.Value();
            if (!item.IsNull() && item->IsKind(STANDARD_TYPE(StepShape_ShapeRepresentation))) return true;
        }
    }
    return false;
}

void asm_paint(const STEPConstruct_Styles& styles, const Handle(StepVisual_StyledItem)& style,
               std::vector<std::pair<TopoDS_Shape, Quantity_Color>>& painted) {
    if (style.IsNull()) return;
    Handle(StepVisual_OverRidingStyledItem) over = Handle(StepVisual_OverRidingStyledItem)::DownCast(style);
    if (!over.IsNull()) asm_paint(styles, over->OverRiddenStyle(), painted);
    Handle(StepVisual_Colour) surf, bound, curve;
    STEPConstruct_RenderingProperties props;
    bool component = false;
    styles.GetColors(style, surf, bound, curve, props, component);
    Quantity_Color color;
    Handle(StepVisual_ColourRgb) rgb = Handle(StepVisual_ColourRgb)::DownCast(surf);
    if (!rgb.IsNull()) {
        color.SetValues(rgb->Red(), rgb->Green(), rgb->Blue(), Quantity_TOC_RGB);
    } else {
        if (!surf.IsNull()) STEPConstruct_Styles::DecodeColor(surf, color);
        else if (props.IsDefined()) color = props.GetRGBAColor().GetRGB();
        else return;
        double r, g, b;
        color.Values(r, g, b, Quantity_TOC_sRGB);
        color.SetValues(r, g, b, Quantity_TOC_RGB);
    }
    const Handle(Transfer_TransientProcess)& tp = styles.TransientProcess();
    int index = tp->MapIndex(style->ItemAP242().Value());
    if (index <= 0) return;
    TopoDS_Shape shape = TransferBRep::ShapeResult(tp->MapItem(index));
    if (!shape.IsNull()) painted.emplace_back(shape, color);
}

void trsf_to_col_major(const gp_Trsf& tr, std::array<double, 16>& m) {
    for (int c = 0; c < 4; c++) {
        for (int r = 0; r < 3; r++) {
            m[c * 4 + r] = tr.Value(r + 1, c + 1);
        }
    }
    m[3] = 0.0; m[7] = 0.0; m[11] = 0.0; m[15] = 1.0;
}

void add_proto_instance(
    const TopoDS_Shape& solid,
    const std::unordered_map<uint64_t, std::array<float, 3>>& colorMap,
    std::unordered_map<uint64_t, uint32_t>& protoIdx,
    D123Assembly& out)
{
    TopoDS_Shape proto = solid.Located(TopLoc_Location());
    uint64_t key = reinterpret_cast<uint64_t>(proto.TShape().get()) ^ (static_cast<uint64_t>(proto.Orientation()) << 61);
    uint32_t pid = 0;
    auto it = protoIdx.find(key);
    if (it != protoIdx.end()) {
        pid = it->second;
    } else {
        pid = static_cast<uint32_t>(out.protos.size());
        protoIdx.emplace(key, pid);
        out.protos.push_back(proto);
    }
    D123AssemblyRawInstance inst{};
    inst.proto_id = pid;
    trsf_to_col_major(solid.Location().Transformation(), inst.matrix);
    inst.has_color = false;
    auto cit = colorMap.find(reinterpret_cast<uint64_t>(proto.TShape().get()));
    if (cit != colorMap.end()) {
        inst.has_color = true;
        inst.r = cit->second[0];
        inst.g = cit->second[1];
        inst.b = cit->second[2];
    } else {
        // 若實體本身未設色，檢查配下所有面是否共用同一顏色
        bool found = false, same = true;
        std::array<float, 3> common{};
        for (TopExp_Explorer fx(proto, TopAbs_FACE); fx.More(); fx.Next()) {
            auto fit = colorMap.find(reinterpret_cast<uint64_t>(fx.Current().TShape().get()));
            if (fit == colorMap.end()) continue;
            if (!found) { common = fit->second; found = true; }
            else if (std::abs(common[0] - fit->second[0]) > 1e-4f || std::abs(common[1] - fit->second[1]) > 1e-4f || std::abs(common[2] - fit->second[2]) > 1e-4f) {
                same = false; break;
            }
        }
        if (found && same) {
            inst.has_color = true;
            inst.r = common[0];
            inst.g = common[1];
            inst.b = common[2];
        }
    }
    out.instances.push_back(inst);
}

void walk_step_shape(
    const TopoDS_Shape& s,
    const std::unordered_map<uint64_t, std::array<float, 3>>& colorMap,
    std::unordered_map<uint64_t, uint32_t>& protoIdx,
    std::unordered_set<const TopoDS_TShape*>& inSolidFaces,
    D123Assembly& out)
{
    if (s.IsNull()) return;
    if (s.ShapeType() == TopAbs_SOLID) {
        for (TopExp_Explorer fx(s, TopAbs_FACE); fx.More(); fx.Next()) {
            inSolidFaces.insert(fx.Current().TShape().get());
        }
        add_proto_instance(s, colorMap, protoIdx, out);
        return;
    }
    for (TopoDS_Iterator it(s, true, true); it.More(); it.Next()) {
        walk_step_shape(it.Value(), colorMap, protoIdx, inSolidFaces, out);
    }
}

} // namespace

std::unique_ptr<D123Assembly> d123_read_step_assembly(rust::Slice<const uint8_t> data) {
    STEPControl_Reader step_reader;
    Interface_Static::SetCVal("read.step.product.mode", "ON");
    Interface_Static::SetIVal("read.precision.mode", 0);
    std::string raw(reinterpret_cast<const char*>(data.data()), data.size());
    std::istringstream is(raw);
    if (step_reader.ReadStream("stream", is) != IFSelect_RetDone) {
        throw std::runtime_error("STEPControl_Reader could not read the stream");
    }
    step_reader.TransferRoots(Message_ProgressRange());

    std::vector<std::pair<TopoDS_Shape, Quantity_Color>> painted;
    STEPConstruct_Styles styles(step_reader.WS());
    if (styles.LoadStyles()) {
        const Interface_Graph& graph = styles.Graph();
        for (int i = 1; i <= styles.NbRootStyles(); i++) {
            if (!asm_is_overridden(graph, styles.RootStyle(i), true)) asm_paint(styles, styles.RootStyle(i), painted);
        }
        for (int i = 1; i <= styles.NbStyles(); i++) {
            if (!asm_is_overridden(graph, styles.Style(i), false)) asm_paint(styles, styles.Style(i), painted);
        }
    }
    std::unordered_map<uint64_t, std::array<float, 3>> colorMap;
    std::unordered_map<uint64_t, std::array<float, 3>> inherited;
    for (const auto& [shape, color] : painted) {
        std::array<float, 3> rgb = {(float)color.Red(), (float)color.Green(), (float)color.Blue()};
        TopAbs_ShapeEnum t = shape.ShapeType();
        if (t == TopAbs_FACE || t == TopAbs_SOLID) {
            colorMap[reinterpret_cast<uint64_t>(shape.TShape().get())] = rgb;
        } else {
            for (TopExp_Explorer ex(shape, TopAbs_SOLID); ex.More(); ex.Next()) {
                inherited[reinterpret_cast<uint64_t>(ex.Current().TShape().get())] = rgb;
            }
        }
    }
    colorMap.insert(inherited.begin(), inherited.end());

    auto out = std::make_unique<D123Assembly>();
    std::unordered_map<uint64_t, uint32_t> protoIdx;
    std::unordered_set<const TopoDS_TShape*> inSolidFaces;

    BRep_Builder bb;
    TopoDS_Compound rootComp;
    bb.MakeCompound(rootComp);
    for (int i = 1; i <= step_reader.NbShapes(); i++) {
        const TopoDS_Shape sh = step_reader.Shape(i);
        bb.Add(rootComp, sh);
        walk_step_shape(sh, colorMap, protoIdx, inSolidFaces, *out);
    }

    // 處理未包在 Solid 內的孤立面／殼（比照 ffi.cpp try_sew_orphan_faces）
    BRepBuilderAPI_Sewing sewer(Precision::Confusion());
    bool hasOrphans = false;
    std::vector<TopoDS_Shape> orphanFaces;
    for (TopExp_Explorer fx(rootComp, TopAbs_FACE); fx.More(); fx.Next()) {
        if (inSolidFaces.count(fx.Current().TShape().get()) == 0) {
            sewer.Add(fx.Current());
            orphanFaces.push_back(fx.Current());
            hasOrphans = true;
        }
    }
    if (hasOrphans) {
        sewer.Perform();
        const TopoDS_Shape sewn = sewer.SewedShape();
        for (const auto& old_face : orphanFaces) {
            uint64_t old_id = reinterpret_cast<uint64_t>(old_face.TShape().get());
            auto it = colorMap.find(old_id);
            if (it != colorMap.end() && sewer.IsModified(old_face)) {
                uint64_t new_id = reinterpret_cast<uint64_t>(sewer.Modified(old_face).TShape().get());
                colorMap[new_id] = it->second;
            }
        }
        for (TopExp_Explorer sx(sewn, TopAbs_SHELL); sx.More(); sx.Next()) {
            BRepBuilderAPI_MakeSolid mk(TopoDS::Shell(sx.Current()));
            if (mk.IsDone()) add_proto_instance(mk.Solid(), colorMap, protoIdx, *out);
        }
    }
    if (out->protos.empty()) {
        throw std::runtime_error("STEP 檔裡沒有可用的實體幾何");
    }
    return out;
}

uint32_t d123_assembly_proto_count(const D123Assembly& a) {
    return static_cast<uint32_t>(a.protos.size());
}

std::unique_ptr<D123Shape> d123_assembly_proto(const D123Assembly& a, uint32_t idx) {
    if (idx >= a.protos.size()) throw std::runtime_error("原型編號超出範圍");
    return wrap(a.protos[idx]);
}

rust::Vec<D123AssemblyInstance> d123_assembly_instances(const D123Assembly& a) {
    rust::Vec<D123AssemblyInstance> out;
    out.reserve(a.instances.size());
    for (const auto& it : a.instances) {
        D123AssemblyInstance row{};
        row.proto_id = it.proto_id;
        row.matrix = it.matrix;
        row.has_color = it.has_color;
        row.r = it.r;
        row.g = it.g;
        row.b = it.b;
        out.push_back(row);
    }
    return out;
}

} // namespace cadrum
