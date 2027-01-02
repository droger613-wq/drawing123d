//! 底層（`session`、`doc`、`geom`、`engine`、`cadrum`）回傳的訊息是中文，這裡在顯示前換成目前語系。
//! 網格轉實體與自由曲面的訊息在 `mesh_msg.rs`、`nurbs_msg.rs`，匯入、網格造型與物理的在 `detail_msg.rs`，多個場景與出入口的在 `scene_msg.rs`，其餘都收在這裡。
//! 新增訊息只要在兩張表各加一列，並在兩個語系檔補上同一個 key。
use crate::{build_msg, detail_msg, scene_msg};
use i18n::I18n;

/// 整句固定的訊息：(中文原文, 翻譯 key)。zh-TW 的翻譯值必須和原文逐字相同（測試守門）。
const EXACT: &[(&str, &str)] = &[
    // 幾何結果把關（kernel-api/verify.rs）
    ("運算結果不是實體或體積為 0（模型保持原狀）", "err.core_engine.result_not_solid"),
    // I18N-05：名稱片段（出現在下面各句的變數裡）
    ("方塊", "tool.prim_box.label"),
    ("球體", "tool.prim_sphere.label"),
    ("圓柱", "tool.prim_cylinder.label"),
    ("圓錐", "tool.prim_cone.label"),
    ("圓環", "tool.prim_torus.label"),
    ("楔形", "tool.prim_wedge.label"),
    ("角柱", "tool.prim_prism.label"),
    ("角錐", "tool.prim_pyramid.label"),
    ("半球", "tool.prim_hemisphere.label"),
    ("螺紋", "tool.prim_thread.label"),
    ("矩形面", "tool.face_rect.label"),
    ("圓形面", "tool.face_circle.label"),
    ("橢圓面", "tool.face_ellipse.label"),
    ("多邊形面", "tool.face_polygon.label"),
    ("聯集", "panel.feature.bool_union"),
    ("差集", "panel.feature.bool_cut"),
    ("交集", "panel.feature.bool_common"),
    ("新建實體", "panel.feature.bool_new"),
    ("X 軸：靠左對齊", "panel.arrange.hint_x_min"),
    ("X 軸：置中對齊", "panel.arrange.hint_x_center"),
    ("X 軸：靠右對齊", "panel.arrange.hint_x_max"),
    ("Y 軸：靠前對齊", "panel.arrange.hint_y_min"),
    ("Y 軸：置中對齊", "panel.arrange.hint_y_center"),
    ("Y 軸：靠後對齊", "panel.arrange.hint_y_max"),
    ("Z 軸：靠下對齊（底部）", "panel.arrange.hint_z_min"),
    ("Z 軸：置中對齊", "panel.arrange.hint_z_center"),
    ("Z 軸：靠上對齊（頂部）", "panel.arrange.hint_z_max"),
    // I18N-05：開新檔、放置形體、匯入檔案後的狀態列
    ("已開新空白工作區", "msg.core_session.new_doc"),
    ("檔案中沒有可匯入的實體", "err.core_session.no_solid_in_file"),
    ("已建立 2D 草圖", "msg.core_session.sketch_created"),
    ("找不到要更新的草圖", "err.core_session.sketch_missing"),
    ("自動約束的容差必須大於 0", "err.core_session.auto_tolerance"),
    ("草圖沒有可以加約束的直線、圓弧或圓", "err.core_session.auto_nothing"),
    ("草圖的圖元太多，無法自動約束", "err.core_session.auto_too_many"),
    ("找不到可以自動加上的約束", "err.core_session.auto_none_found"),
    ("自動約束解不開，草圖沒有改動", "err.core_session.auto_failed"),
    ("已更新草圖內容", "msg.core_session.sketch_updated"),
    ("線條已把這個面分成幾塊", "msg.core_session.face_divided"),
    ("已更新區塊顏色", "msg.core_session.region_filled"),
    ("已更新單面材質", "msg.core_session.face_painted"),
    ("已把線段擠出成面", "msg.core_session.lines_extruded"),
    ("找不到要擠出的線段", "err.core_session.extrude_lines_missing"),
    ("只有實體的面能單獨上色", "err.core_session.face_paint_solid"),
    ("這張草圖不在實體的面上", "err.core_session.not_on_face"),
    ("已啟用約束", "msg.core_session.constraint_enabled"),
    ("已停用約束", "msg.core_session.constraint_disabled"),
    ("找不到要設定約束的草圖", "err.core_session.constraint_sketch_missing"),
    ("啟用這個約束後求解不收斂，已還原", "err.core_session.constraint_enable_no_converge"),
    ("已拉伸邊長", "msg.core_session.edge_stretched"),
    ("已移動草圖端點", "msg.core_session.sketch_point_moved"),
    ("邊長必須大於 0", "err.core_session.edge_length_positive"),
    ("找不到要拉伸的線段", "err.core_session.edge_missing"),
    ("邊長拉伸後求解不收斂，已還原", "err.core_session.edge_stretch_no_converge"),
    ("找不到要拉伸邊長的草圖", "err.core_session.edge_sketch_missing"),
    ("找不到要移動的草圖端點", "err.core_session.point_missing"),
    ("移動端點後求解不收斂，已還原", "err.core_session.point_move_no_converge"),
    ("找不到要移動端點的草圖", "err.core_session.point_sketch_missing"),
    ("端點座標必須為有限數值", "err.core_session.point_coord_finite"),
    ("檔案中沒有可匯入的 2D 幾何", "err.core_session.no_2d_in_file"),
    ("請先選取 2D 面", "err.core_session.need_face2d"),
    ("已轉為可編輯草圖", "msg.core_session.to_sketch"),
    // I18N-05：複製貼上、移動、旋轉、縮放、改尺寸
    ("請先選取要複製的物體", "err.core_session.need_copy"),
    ("剪貼簿是空的，請先複製", "err.core_session.clipboard_empty"),
    ("請先選取物體", "err.core_session.need_selection"),
    ("已移動選取物體", "msg.core_session.moved"),
    ("旋轉角度必須為有限數值", "err.core_session.angle_finite"),
    ("縮放倍率必須大於 0", "err.core_session.scale_positive"),
    ("已縮放選取物體", "msg.core_session.scaled"),
    ("尺寸必須大於 0", "err.core_session.size_positive"),
    ("尺寸沒有改變", "msg.core_session.size_same"),
    ("找不到要修改尺寸的物體", "err.core_session.resize_missing"),
    ("已修改尺寸", "msg.core_session.resized"),
    ("已修改草圖尺寸", "msg.core_session.sketch_resized"),
    ("找不到要修改尺寸的草圖", "err.core_session.sketch_resize_missing"),
    ("非等比縮放不支援圓弧（會變成橢圓弧）：請等比縮放，或先刪除圓弧", "err.core_session.sketch_scale_arc"),
    ("非等比縮放不支援半徑約束（圓會變成橢圓）：請等比縮放，或先刪除半徑約束", "err.core_session.sketch_scale_radius"),
    ("非等比縮放會破壞相切約束：請等比縮放，或先停用／刪除該約束", "err.core_session.sketch_scale_tangent"),
    ("非等比縮放會破壞垂直約束：請等比縮放，或先停用／刪除該約束", "err.core_session.sketch_scale_perpendicular"),
    ("非等比縮放會破壞相等約束：請等比縮放，或先停用／刪除該約束", "err.core_session.sketch_scale_equal"),
    ("變換參數不正確（縮放不可為 0）", "err.core_session.bad_transform"),
    ("找不到要更新變換的物體", "err.core_session.transform_missing"),
    ("已更新變換屬性", "msg.core_session.transform_updated"),
    // I18N-05：對齊、貼齊、形體參數、顏色、材質
    ("對齊需要選取至少兩個實體或群組", "err.core_session.align_need_two"),
    ("找不到要對齊的物體", "err.core_session.align_missing"),
    ("物體外框數值不正確", "err.core_session.bad_bbox"),
    ("在此方向已經對齊", "err.core_session.already_aligned"),
    ("貼齊的面資料不正確", "err.core_session.snap_bad_face"),
    ("找不到要貼齊的物體", "err.core_session.snap_missing"),
    ("已貼齊", "msg.core_session.snapped"),
    ("已更新形體尺寸參數", "msg.core_session.params_updated"),
    ("色碼格式不正確（例如 #3fa34d）", "err.core_session.bad_color"),
    ("已套用材質設定", "msg.core_session.material_applied"),
    // I18N-05：顯示／隱藏、改名、刪除、複製、陣列、群組、布林
    ("已隱藏選取物體", "msg.core_session.hidden"),
    ("已顯示選取物體", "msg.core_session.shown"),
    ("名稱不可空白或找不到該物體", "err.core_session.bad_name"),
    ("已重新命名", "msg.core_session.renamed"),
    ("沒有選取可刪除的物體", "err.core_session.nothing_to_delete"),
    ("已刪除選取物體", "msg.core_session.deleted"),
    ("請先選取要陣列的物體", "err.core_session.need_pattern"),
    ("數量至少要 2 才會產生複本", "err.core_session.pattern_count"),
    ("已建立鏡射複本", "msg.core_session.mirrored"),
    ("請選取至少兩個物體再群組", "err.core_session.group_need_two"),
    ("已建立群組", "msg.core_session.grouped"),
    ("所選物件不是群組", "err.core_session.not_group"),
    ("已解除群組", "msg.core_session.ungrouped"),
    // I18N-06：名稱片段
    ("距離標註", "tool.dim.label"),
    ("直徑標註", "msg.core_feature.label_diameter"),
    ("半徑標註", "tool.radius.label"),
    ("角度標註", "tool.angle.label"),
    ("文字註解", "tool.note.label"),
    ("標註", "msg.core_feature.label_annotation"),
    ("輔助線", "tool.construct.label"),
    ("方向", "msg.core_feature.label_direction"),
    ("第二方向", "msg.core_feature.label_direction2"),
    ("旋轉軸", "msg.core_feature.label_axis"),
    ("鏡面法向", "msg.core_feature.label_mirror_normal"),
    // I18N-06：擠出、旋轉成形、拉伸文字、推拉面
    ("網格物件無法直接套用 B-rep 特徵，請先用「修改」→「網格轉實體」", "err.core_feature.mesh_no_feature"),
    ("找不到可編輯的實體物件", "err.core_feature.no_editable"),
    ("組裝實例／零件不能直接套用此特徵，請先納入零件庫，再到零件庫編輯零件幾何（全部零件一起更新）", "err.core_feature.instance_no_feature"),
    ("草圖的主體是組裝實例／零件，不能直接套用布林特徵：打螺孔請改用命名螺紋孔規格，改形狀請到零件庫編輯零件幾何", "err.core_feature.instance_host_no_boolean"),
    ("更新實體特徵失敗", "err.core_feature.update_failed"),
    ("擠出距離不可為 0", "err.core_feature.extrude_zero"),
    ("拔模角度必須介於 -89° 到 89° 之間", "err.core_feature.draft_range"),
    ("無法計算草圖座標", "err.core_feature.sketch_coords"),
    ("找不到指定的草圖", "err.core_feature.sketch_not_found"),
    ("草圖內沒有可擠出的圖元", "err.core_feature.nothing_to_extrude"),
    ("旋轉角度不可為 0", "err.core_feature.revolve_zero"),
    ("旋轉軸方向向量不可為零", "err.core_feature.axis_zero"),
    ("草圖內沒有可旋轉的圖元", "err.core_feature.nothing_to_revolve"),
    ("拉伸距離不可為 0", "err.core_feature.text_zero"),
    ("沒有可拉伸的文字輪廓", "err.core_feature.no_text_outline"),
    ("推拉距離不可為 0", "err.core_feature.pushpull_zero"),
    ("網格物件無法直接推拉面，請先用「修改」→「網格轉實體」", "err.core_feature.mesh_no_pushpull"),
    ("無法計算實體座標", "err.core_feature.solid_coords"),
    ("找不到可推拉的實體物件", "err.core_feature.no_pushpull_solid"),
    ("群組中的物體請先解除群組再進行推拉面", "err.core_feature.pushpull_grouped"),
    // I18N-06：圓角、倒角、薄殼、微調邊緣
    ("請先選取要圓角的邊", "err.core_feature.need_fillet_edges"),
    ("圓角半徑必須大於 0", "err.core_feature.fillet_positive"),
    ("圓角完成", "msg.core_feature.filleted"),
    ("請先選取要倒角的邊", "err.core_feature.need_chamfer_edges"),
    ("倒角距離必須大於 0", "err.core_feature.chamfer_positive"),
    ("倒角完成", "msg.core_feature.chamfered"),
    ("薄殼厚度必須大於 0", "err.core_feature.shell_positive"),
    ("抽殼完成", "msg.core_feature.shelled"),
    ("請先選取要微調的邊或端點", "err.core_feature.need_tweak"),
    ("微調位移必須為有限數值", "err.core_feature.tweak_finite"),
    ("微調邊緣完成", "msg.core_feature.tweaked"),
    // I18N-06：標註、復原、重做
    ("找不到這個標註", "err.core_feature.annot_missing"),
    ("已刪除標註", "msg.core_feature.annot_deleted"),
    ("目前沒有標註", "err.core_feature.no_annot"),
    ("已清除全部標註", "msg.core_feature.annot_cleared"),
    ("目前沒有輔助線", "err.core_feature.no_construct"),
    ("已清除全部輔助線", "msg.core_feature.construct_cleared"),
    ("沒有可復原的操作", "err.core_feature.no_undo"),
    ("已復原", "msg.core_feature.undone"),
    ("沒有可重做的操作", "err.core_feature.no_redo"),
    ("已重做", "msg.core_feature.redone"),
    ("兩個標註點重合，無法標註距離", "err.core_doc.dim_same_point"),
    ("兩邊方向重疊，無法標註角度", "err.core_doc.angle_same_dir"),
    ("請先輸入註解文字", "err.core_doc.note_empty"),
    ("標註數值不正確", "err.core_doc.annot_bad_value"),
    // I18N-06：開啟／儲存專案、布林、陣列、改基本形體尺寸
    ("找不到對應的基本形體實體", "err.core_doc.prim_missing"),
    ("此物體不是可調參數的基本形體", "err.core_doc.not_parametric"),
    ("請至少選取兩個物體", "err.core_doc.bool_need_two"),
    ("找不到目標物體", "err.core_doc.bool_no_target"),
    ("草圖不能直接合併", "err.core_doc.bool_sketch"),
    ("找不到選取的物體", "err.core_doc.bool_missing"),
    ("選取的物體中有隱藏或空的群組", "err.core_doc.bool_hidden"),
    ("檔案格式不正確（不是 Drawing123D 專案檔）", "err.core_doc.bad_project"),
    ("這個專案檔是較新版本建立的，無法開啟", "err.core_doc.newer_project"),
    ("矩形陣列需要一或兩個方向", "err.core_doc.rect_dirs"),
    ("陣列參數數值不正確", "err.core_doc.bad_pattern"),
    ("間距不可為 0", "err.core_doc.spacing_zero"),
    ("總角度不可為 0", "err.core_doc.total_angle_zero"),
    ("路徑太短，無法排列", "err.core_doc.path_short"),
    ("鏡射平面數值不正確", "err.core_doc.bad_mirror"),
    // I18N-07：名稱片段（尺寸欄位名）
    ("長", "panel.param.rect_length"),
    ("寬", "panel.param.rect_width"),
    ("高", "err.core_geom.label_h"),
    ("深", "err.core_geom.label_depth"),
    ("半徑", "panel.param.radius"),
    ("X 半徑", "panel.param.radius_x"),
    ("Y 半徑", "panel.param.radius_y"),
    ("邊數", "panel.param.sides"),
    ("環半徑", "panel.param.torus_radius"),
    ("管半徑", "panel.param.tube_radius"),
    // I18N-07：放置基本形體／平面或改尺寸時數值不合理
    ("圓柱的半徑與高度必須大於 0", "err.core_geom.cylinder"),
    ("圓錐半徑不可小於 0 且高度必須大於 0", "err.core_geom.cone"),
    ("圓錐的底半徑與頂半徑不可同時為 0", "err.core_geom.cone_zero"),
    ("圓環半徑必須大於 0", "err.core_geom.torus"),
    ("圓環的管半徑必須小於環半徑", "err.core_geom.torus_tube"),
    ("邊數必須介於 3 到 64", "err.core_geom.sides_range"),
    ("半徑與高度必須大於 0", "err.core_geom.radius_height"),
    ("螺紋參數不正確（請檢查外徑、螺距、高度與間隙）", "err.core_geom.thread"),
    // I18N-07：草圖修剪、延伸、圓角、偏移
    ("找不到要修剪的線", "err.core_geom.trim_missing"),
    ("橢圓與雲形線只能在無交點時整條刪除；請改用直線、圓或圓弧", "err.core_geom.trim_curve"),
    ("延伸目前只支援直線", "err.core_geom.extend_line_only"),
    ("延伸方向上沒有可以接到的線", "err.core_geom.extend_nothing"),
    ("請點在兩條直線相接的角上", "err.core_geom.fillet_corner"),
    ("這兩條線是直線相連，不需要圓角", "err.core_geom.fillet_straight"),
    ("偏移距離必須大於 0", "err.core_geom.offset_positive"),
    ("找不到要偏移的線", "err.core_geom.offset_missing"),
    ("偏移距離比半徑還大", "err.core_geom.offset_radius"),
    ("橢圓與雲形線目前無法偏移", "err.core_geom.offset_curve"),
    // I18N-07：3D 文字
    ("文字高度必須大於 0", "err.core_geom.text_height"),
    ("無法解析字型檔", "err.core_geom.font_parse"),
    ("文字沒有可擠出的封閉輪廓", "err.core_geom.text_no_loop"),
    // I18N-07：匯入 STL、SVG／DXF、.123dx
    ("不是有效的 STL 檔案（長度與格式都不符）", "err.core_geom.stl_invalid"),
    ("ASCII STL 的頂點數不是 3 的倍數", "err.core_geom.stl_ascii"),
    ("檔案中沒有有效的 2D 座標", "err.core_geom.no_valid_2d"),
    ("不支援的 2D 檔案格式（僅支援 .svg 與 .dxf）", "err.core_geom.unsupported_2d"),
    ("這個 .123dx 裡沒有找到實體幾何（可能是只含網格或草圖的舊版檔案）", "err.core_geom.dx_no_solid"),
    ("不是有效的 .123dx（找不到 ZIP 目錄）", "err.core_geom.dx_not_zip"),
    ("ZIP 目錄損毀", "err.core_geom.dx_zip_broken"),
    ("檔案解壓後過大", "err.core_geom.dx_too_big"),
    // I18N-07：建立自由曲面（掃掠）
    ("斷面平面的法向量無效", "err.core_geom.profile_normal"),
    ("路徑沒有接觸到斷面所在的面", "err.core_geom.path_no_touch"),
    // I18N-08：名稱片段
    ("圓角半徑", "panel.feature.radius"),
    ("倒角距離", "panel.feature.chamfer_dist"),
    // I18N-08：匯出 STEP／STL／2D 完成或失敗
    ("目前視角沒有可投影的線段", "err.core_engine.no_projection"),
    ("沒有可匯出的物體", "err.core_engine.nothing_to_export"),
    // I18N-08：布林運算、形體計算失敗
    ("拉伸高度過小", "err.core_engine.height_small"),
    ("沒有運算元", "err.core_engine.no_operand"),
    ("裝配體零件編號超出範圍", "err.core_engine.part_index"),
    ("無法計算外框", "err.core_engine.no_bbox"),
    ("形體參數不正確", "err.core_engine.bad_shape"),
    ("螺紋參數不正確", "err.core_engine.bad_thread"),
    ("運算結果是空的（物體之間沒有重疊或已被完全減去）", "err.core_engine.mesh_bool_empty"),
    ("運算結果沒有三角面", "err.core_engine.mesh_no_tris"),
    ("輸入網格不是封閉水密體，無法進行快速網格運算（可先檢查破洞或轉成實體）", "err.core_engine.not_watertight"),
    ("未知的布林運算", "err.core_engine.unknown_bool"),
    ("網格存在無法自動閉合的破洞或非流形邊界，無法完成水密修復", "err.core_engine.cannot_repair"),
    // I18N-08：網格轉實體（有機模型）
    ("建立平滑實體時發生內部錯誤", "err.core_engine.smooth_internal"),
    ("平滑曲面的資料不正確", "err.core_engine.bezier_data"),
    ("平滑曲面無法縫合成單一外殼", "err.core_engine.bezier_sew"),
    ("平滑曲面縫合後仍有開口", "err.core_engine.bezier_open"),
    ("平滑曲面建出的實體不合法", "err.core_engine.bezier_invalid"),
    // I18N-08：放置螺紋、擠出、拔模、旋轉成形
    ("螺紋建立失敗", "err.core_bridge.thread_build"),
    ("斷面建立失敗", "err.core_bridge.section_build"),
    ("螺紋合併失敗", "err.core_bridge.thread_fuse"),
    ("螺紋裁切失敗", "err.core_bridge.thread_trim"),
    ("草圖曲線建立失敗", "err.core_bridge.curve_build"),
    ("草圖資料長度不足", "err.core_bridge.sketch_short"),
    ("草圖圓弧建立失敗", "err.core_bridge.arc_build"),
    ("未知的草圖曲線", "err.core_bridge.unknown_curve"),
    ("草圖中沒有封閉的輪廓", "err.core_bridge.no_loop"),
    ("找不到所選的草圖區域", "err.core_bridge.region_missing"),
    ("拔模角度太大：輪廓縮到消失了，請減小角度或距離", "err.core_bridge.draft_too_big"),
    ("拔模擠出失敗", "err.core_bridge.draft_failed"),
    ("旋轉軸資料不正確", "err.core_bridge.axis_data"),
    ("旋轉成形失敗：旋轉軸可能穿過輪廓", "err.core_bridge.revolve_failed"),
    // I18N-08：推拉面、圓角、倒角、薄殼
    ("找不到所選的面", "err.core_bridge.face_missing"),
    ("只能按壓／拉伸平面", "err.core_bridge.plane_only"),
    ("找不到所選的邊", "err.core_bridge.edge_missing"),
    // I18N-08：微調邊緣
    ("請先選擇要微調的邊或端點", "err.core_bridge.tweak_need"),
    ("找不到所選的端點", "err.core_bridge.endpoint_missing"),
    ("找不到所選的頂點", "err.core_bridge.vertex_missing"),
    ("目前不支援直接微調此曲面相鄰的邊，請選取平面交線或圓柱端面圓邊", "err.core_bridge.tweak_unsupported"),
    ("拉動距離過大導致實體反轉或自交，請縮短距離", "err.core_bridge.tweak_flip"),
    ("拉動距離過大導致面自交，請縮短距離", "err.core_bridge.tweak_cross"),
    ("無法重建微調後的平面，請調整拉動距離或方向", "err.core_bridge.tweak_plane"),
    ("孔洞輪廓無法維持封閉，請調整拉動方向", "err.core_bridge.tweak_hole"),
    ("帶孔面扭曲後無法重建，請縮短拉動距離或分段微調", "err.core_bridge.tweak_twist"),
    ("微調後剩餘面數不足以構成實體，請縮短拉動距離", "err.core_bridge.tweak_few_faces"),
    ("微調結果無法封閉成實體，請減少拉動距離或更換方向", "err.core_bridge.tweak_open"),
    ("微調結果無效，請調整拉動距離或方向", "err.core_bridge.tweak_invalid"),
    // I18N-08：3D 文字、匯入 STEP、顯示網格
    ("文字輪廓資料長度不足", "err.core_bridge.text_short"),
    ("文字實體建立失敗", "err.core_bridge.text_solid"),
    ("STEP 檔裡沒有可用的實體幾何", "err.core_bridge.step_no_solid"),
    ("原型編號超出範圍", "err.core_bridge.proto_range"),
    ("網格化失敗", "err.core_bridge.mesh_failed"),
    // V0.19：組裝匯入／重新匯入／實例隱藏（session 新增訊息）
    ("已隱藏組裝實例", "msg.core_session.assembly_instance_hidden"),
    ("已顯示組裝實例", "msg.core_session.assembly_instance_shown"),
    ("STEP 檔中沒有可匯入的組裝實例", "err.core_session.assembly_no_instances"),
    ("STEP 組裝的原型編號不正確，無法匯入", "err.core_session.assembly_bad_proto"),
    ("STEP 組裝的實例擺放矩陣不正確，無法匯入", "err.core_session.assembly_bad_matrix"),
    ("找不到要重新匯入的組裝", "err.core_session.assembly_reimport_missing"),
    ("找不到要隱藏或顯示的組裝實例", "err.core_session.assembly_instance_missing"),
    // V0.19 階段 2：零件庫（session 新增訊息；帶變數的在 PATTERNS）
    ("這個零件已在零件庫中", "err.core_session.part_already"),
    ("已在零件庫中", "err.core_session.part_already_short"),
    ("找不到零件庫中的這個零件", "err.core_session.part_missing"),
    ("找不到要納入零件庫的組裝", "err.core_session.part_assembly_missing"),
    ("找不到要納入零件庫的零件原型", "err.core_session.part_proto_missing"),
    ("找不到要重新匯入的零件原型", "err.core_session.part_reimport_proto_missing"),
    ("零件名稱不可空白", "err.core_session.part_name_blank"),
    ("只能把單一實體納入零件庫，群組請先解除群組或選取群組內的實體", "err.core_session.part_solid_group"),
    ("只能把單一實體納入零件庫", "err.core_session.part_solid_only"),
    ("找不到要納入零件庫的實體", "err.core_session.part_solid_missing"),
    ("實體幾何轉換失敗，無法納入零件庫", "err.core_session.part_solid_convert_failed"),
    ("這個實體包含多個分離的實體，無法納入零件庫；請先分開成單一實體", "err.core_session.part_solid_multi"),
    ("這個實體包含多個分離的實體，無法存成單一零件；請先合併成單一實體", "err.core_session.part_solid_multi_save"),
    ("正在編輯零件，請先完成或取消零件編輯", "err.core_session.part_edit_busy"),
    ("編輯零件期間不能刪除孔規格或共用孔定義（原文件可能還有孔引用），請完成或取消編輯後再刪", "err.core_session.part_edit_delete_def"),
    ("編輯場景有多個實體，孔無法存回零件；請先合併成單一實體", "err.core_session.part_edit_holes_multi"),
    ("目前不在零件編輯中", "err.core_session.part_edit_none"),
    ("編輯結果包含多個分離的實體，無法存回零件庫；請先合併成單一實體", "err.core_session.part_edit_multi"),
    ("零件幾何轉換失敗，無法存回零件庫", "err.core_session.part_edit_convert_failed"),
    // V0.19 階段 3：爆炸圖（session 新增訊息；帶百分比的在 PATTERNS）
    ("已歸位（爆炸 0%）", "msg.core_session.explode_reset_done"),
    ("已更新爆炸方向與距離", "msg.core_session.explode_override_set"),
    ("已恢復預設爆炸方向與距離", "msg.core_session.explode_override_cleared"),
    ("爆炸百分比必須為有限數值", "err.core_session.explode_bad_percent"),
    ("爆炸方向或距離不正確", "err.core_session.explode_bad_override"),
    ("找不到要設定爆炸方向的實例", "err.core_session.explode_missing"),
    ("爆炸狀態下不能對齊或面貼附，請先歸位（爆炸 0%）再擺放", "err.core_session.explode_blocked"),
    // 0.32.0：動畫段落與錄製（帶名稱、數量的在 PATTERNS）
    ("已移動零件", "msg.core_session.instance_moved"),
    ("動畫順序沒有變更", "msg.core_session.anim_order_unchanged"),
    ("已調整動畫順序", "msg.core_session.anim_reordered"),
    ("這段動畫沒有帶動任何物件", "msg.core_session.anim_no_targets"),
    ("零件擺放矩陣無效", "err.core_session.instance_matrix_bad"),
    ("找不到組裝實例", "err.core_session.instance_missing"),
    ("時間必須為有限數值", "err.core_session.anim_time_bad"),
    // 互動節點
    ("節點沒有變更", "msg.core_session.interact_unchanged"),
    ("互動程式沒有變更", "msg.core_session.logic_unchanged"),
    ("鏡頭沒有變更", "msg.core_session.camera_unchanged"),
    ("已更新鏡頭", "msg.core_session.camera_updated"),
    ("鏡頭的位置或視角不正確", "err.core_session.camera_view"),
    ("錄下的鏡頭移動不正確", "err.core_session.camera_path"),
    ("鏡頭名稱不可空白", "err.core_session.camera_name"),
    ("鏡頭的編號重複", "err.core_session.camera_duplicate"),
    ("找不到開場鏡頭", "err.core_session.camera_start"),
    ("已更新互動程式", "msg.core_session.logic_updated"),
    ("積木接得太長或包太多層", "err.core_session.logic_deep"),
    ("積木資料的格式不正確", "err.core_session.logic_format"),
    ("已增加節點", "msg.core_session.interact_added"),
    ("已更新節點", "msg.core_session.interact_updated"),
    ("已刪除節點", "msg.core_session.interact_deleted"),
    ("已把拖好的位置設為目前位置", "msg.core_session.interact_applied"),
    ("物件已經在這個位置", "msg.core_session.interact_same_pose"),
    ("找不到這個節點", "err.core_session.interact_missing"),
    ("找不到要加節點的物件", "err.core_session.interact_target_missing"),
    ("找不到要接上的物件", "err.core_session.interact_attach_missing"),
    ("不能接在會跟著自己動的物件上", "err.core_session.interact_attach_loop"),
    ("節點不能接在自己身上", "err.core_session.interact_attach_self"),
    ("一個物件只能有一個節點", "err.core_session.interact_duplicate"),
    ("節點的位置或方向不正確", "err.core_session.interact_bad_frame"),
    ("自由度的範圍必須是有限數值", "err.core_session.interact_range_finite"),
    ("自由度的最小值不能大於最大值", "err.core_session.interact_range_order"),
    ("自由度的範圍要包含目前的位置", "err.core_session.interact_range_value"),
    ("找不到路徑所在的物件", "err.core_session.interact_track_source"),
    ("路徑或面的資料不正確", "err.core_session.interact_track_bad"),
    ("這個面太細，請改選較簡單的面", "err.core_session.interact_track_heavy"),
    ("自由度的值必須是有限數值", "err.core_session.interact_value_finite"),
    // V0.20 階段 4：挖孔與共用孔規格（session/doc 新增訊息；帶變數的在 PATTERNS）
    ("已刪除孔", "msg.core_session.hole_deleted"),
    // 真螺紋牙型：退回底孔／牙數上限提示（doc thread_notice，session 串接）
    ("螺距未知，牙型未切削，僅切底孔（編輯規格補上螺距即可切真牙型）", "msg.core_session.thread_no_pitch"),
    ("底孔徑與公稱徑／螺距不合，牙型未切削，僅切底孔", "msg.core_session.thread_bad_params"),
    ("牙數超過上限，牙型只切前段，其餘為底孔", "msg.core_session.thread_turn_cap"),
    ("孔規格名稱不可空白", "err.core_session.hole_spec_name_blank"),
    ("孔徑必須大於 0", "err.core_session.hole_diameter_positive"),
    ("螺紋規格不可空白", "err.core_session.hole_thread_blank"),
    ("螺紋規格太長", "err.core_session.hole_thread_too_long"),
    ("螺距必須大於 0", "err.core_session.hole_pitch_positive"),
    ("孔深必須大於 0", "err.core_session.hole_depth_positive"),
    ("牙型圈數上限必須大於 0", "err.core_session.hole_max_turns_positive"),
    ("沉孔直徑必須大於孔徑", "err.core_session.hole_countersink_diameter"),
    ("沉孔深度必須大於 0", "err.core_session.hole_countersink_depth_positive"),
    ("沉孔深度必須小於孔深", "err.core_session.hole_countersink_depth_lt"),
    ("找不到孔規格", "err.core_session.hole_spec_missing"),
    ("找不到要打孔的實體或零件", "err.core_session.hole_instance_missing"),
    ("孔的位置、方向或深度不正確", "err.core_session.hole_bad_position"),
    ("找不到這顆孔", "err.core_session.hole_missing"),
    ("批次更換前後規格相同", "err.core_session.hole_replace_same"),
    ("沒有可批次更換的孔", "err.core_session.hole_replace_none"),
    // V0.21 共用孔（草圖外型）
    ("共用孔名稱不可空白", "err.core_session.shared_name_blank"),
    ("共用孔的位置、方向或深度不正確", "err.core_session.shared_bad_position"),
    ("共用孔草圖外型不正確", "err.core_session.shared_bad_profile"),
    ("共用孔草圖沒有圖元，無法挖洞", "err.core_session.shared_empty_profile"),
    ("找不到共用孔", "err.core_session.shared_missing"),
    ("找不到要挖共用孔的實體或零件", "err.core_session.shared_host_missing"),
    ("找不到要擷取共用孔的實體", "err.core_session.shared_capture_solid_missing"),
    ("找不到要擷取共用孔的草圖", "err.core_session.shared_capture_sketch_missing"),
    ("請選取一張草圖，或選取已用草圖擠出差集挖孔的實體", "err.core_session.shared_capture_need_target"),
    ("請選取已用草圖擠出差集挖孔的一般實體", "err.core_session.shared_capture_need_solid"),
    ("這個孔不是草圖擠出差集挖的（例如布林差集實體），擷取不到草圖外型；請選取挖孔用的草圖擷取外型", "err.core_session.shared_capture_not_sketch_cut"),
    ("這個實體最近一次操作不是草圖擠出差集，擷取不到孔外型；請先用草圖擠出差集挖孔，或選取草圖擷取外型", "err.core_session.shared_capture_not_cut"),
    ("這個差集擠出的方向不是往實體內挖（距離須為負），無法擷取；請改選草圖擷取外型", "err.core_session.shared_capture_bad_dir"),
    ("這張草圖沒有圖元，無法擷取共用孔外型", "err.core_session.shared_capture_empty_sketch"),
    ("這是草圖：請用草圖擷取共用孔外型", "err.core_session.shared_capture_is_sketch"),
    ("找不到這個共用孔已挖洞", "err.core_session.shared_use_missing"),
    ("已刪除共用孔已挖洞", "msg.core_session.shared_use_deleted"),
    ("正在編輯共用孔草圖，請先完成或取消編輯", "err.core_session.shared_edit_busy"),
    ("目前不在共用孔草圖編輯中", "err.core_session.shared_edit_none"),
    ("編輯場景裡找不到共用孔草圖，無法存回；請取消編輯", "err.core_session.shared_edit_sketch_missing"),
    ("（原孔已連結，改草圖一起重挖）", "msg.core_session.shared_captured_linked"),
    // [EXACT 結尾]
];

/// 帶變數的訊息：陣列裡是固定文字，片段之間依序是 `{a}`、`{b}`、`{c}`、`{d}`。
/// 同時符合好幾列時取固定文字最長的那一列，所以列的先後順序不影響結果。
const PATTERNS: &[(&[&str], &str)] = &[
    (&["運算結果有 ", " 個壞面（模型保持原狀）"], "err.core_engine.result_bad_faces"),
    // I18N-05：開新檔、放置形體、匯入檔案後的狀態列
    (&["已放置", ""], "msg.core_session.placed"),
    (&["已建立 2D 草圖，自動加上 ", " 條約束"], "msg.core_session.sketch_created_auto"),
    (&["已自動加上 ", " 條約束"], "msg.core_session.auto_constrained"),
    (&["已匯入網格「", "」。這是網格不是實體：要布林運算或匯出 STEP，請按「修改」→「網格轉實體」"], "msg.core_session.mesh_imported"),
    (&["已匯入 STEP「", "」"], "msg.core_session.step_imported"),
    (&["已匯入裝配體「", "」（", " 個實例，共用 ", " 個原型）"], "msg.core_session.assembly_imported"),
    (&["已匯入組裝「", "」（", " 個實例，共用 ", " 個原型）"], "msg.core_session.assembly_node_imported"),
    (&["已重新匯入組裝「", "」（", " 個實例，共用 ", " 個原型）"], "msg.core_session.assembly_reimported"),
    (&["已匯入「", "」（", " 個零件", "；面層級的顏色與擺放資訊尚未解析）"], "msg.core_session.parts_imported"),
    (&["，已套用 ", " 個零件的顏色"], "msg.core_session.parts_colored"),
    // I18N-05：複製貼上、移動、旋轉、縮放、改尺寸
    (&["已貼上 ", " 個物體"], "msg.core_session.pasted"),
    (&["已旋轉 ", "°"], "msg.core_session.rotated"),
    // I18N-05：對齊、貼齊、形體參數、顏色、材質
    (&["已對齊：", ""], "msg.core_session.aligned"),
    (&["已變更顏色為 ", ""], "msg.core_session.color_changed"),
    // I18N-05：顯示／隱藏、改名、刪除、複製、陣列、群組、布林
    (&["已顯示 ", " 個隱藏物體"], "msg.core_session.shown_count"),
    (&["已複製 ", " 個物體"], "msg.core_session.copied"),
    (&["已建立 ", " 個複本"], "msg.core_session.copies_made"),
    (&["已匯入「", "」"], "msg.core_session.imported_name"),
    (&["已建立", ""], "msg.core_session.created"),
    (&["", "完成"], "msg.core_session.op_done"),
    // I18N-06：擠出、旋轉成形、拉伸文字、推拉面
    (&["沒有可以", "的實體：請把草圖放在實體的面上，或改用「新建實體」"], "err.core_feature.no_host"),
    (&["擠出完成（", "）"], "msg.core_feature.extruded"),
    (&["擠出完成（", "，共 ", " 個實體）"], "msg.core_feature.extruded_through"),
    (&["旋轉成形完成（", "）"], "msg.core_feature.revolved"),
    (&["拉伸文字完成（", "）"], "msg.core_feature.text_done"),
    (&["推拉面完成（", "）"], "msg.core_feature.pushpulled"),
    // I18N-06：標註、復原、重做
    (&["已新增", ""], "msg.core_feature.annot_added"),
    // I18N-06：開啟／儲存專案、布林、陣列、改基本形體尺寸
    (&["專案檔序列化失敗：", ""], "err.core_doc.serialize_failed"),
    (&["複本太多（上限 ", " 個）"], "err.core_doc.too_many_copies"),
    (&["", "長度不可為零"], "err.core_doc.zero_length"),
    // I18N-07：放置基本形體／平面或改尺寸時數值不合理
    (&["參數「", "」必須為有限數值"], "err.core_geom.param_finite"),
    (&["尺寸「", "」必須大於 0"], "err.core_geom.dim_positive"),
    (&["「", "」必須大於 0"], "err.core_geom.face_positive"),
    (&["「", "」必須是 3 到 64 的整數"], "err.core_geom.face_sides"),
    // I18N-07：草圖修剪、延伸、圓角、偏移
    (&["圓角半徑太大：需要每條邊至少 ", " mm 長"], "err.core_geom.fillet_too_big"),
    // I18N-07：3D 文字
    (&["目前的字型沒有「", "」這個字，請改選其他字型"], "err.core_geom.glyph_missing"),
    // I18N-07：匯入 STL、SVG／DXF、.123dx
    (&["全部為封閉輪廓（共 ", " 個），自動匯入為「面」"], "msg.core_geom.all_closed"),
    (&["含 ", " 條開放線段與 ", " 個封閉輪廓，自動匯入為「草圖」"], "msg.core_geom.mixed"),
    (&["含 ", " 條開放線段，自動匯入為「草圖」"], "msg.core_geom.all_open"),
    (&["", " 第 ", " 個零件：", ""], "err.core_geom.dx_part"),
    (&["無法轉換：", ""], "err.core_geom.dx_convert"),
    (&["ZIP 解壓失敗：", ""], "err.core_geom.dx_unzip"),
    (&["不支援的壓縮方式 ", ""], "err.core_geom.dx_method"),
    // I18N-08：匯出 STEP／STL／2D 完成或失敗
    (&["已匯出目前視圖為 2D ", "（", "×", " mm）：", ""], "msg.core_engine.exported_2d"),
    (&["已匯出 STEP：", ""], "msg.core_engine.exported_step"),
    (&["已匯出 STL：", ""], "msg.core_engine.exported_stl"),
    (&["已匯出 GLB：", ""], "msg.core_engine.exported_glb"),
    (&["已匯出 HTML：", ""], "msg.core_engine.exported_html"),
    (&["已匯出 Bevy：", ""], "msg.core_engine.exported_bevy"),
    (&["寫入 ", " 失敗：", ""], "err.core_engine.write_2d"),
    // I18N-08：布林運算、形體計算失敗
    (&["網格運算失敗（", "）"], "err.core_engine.mesh_bool_failed"),
    (&["幾何核心發生內部錯誤：", ""], "err.core_engine.worker_panic"),
    // I18N-08：網格轉實體（有機模型）
    (&["平滑曲面有 ", " 個面無法網格化"], "err.core_engine.smooth_bad_faces"),
    (&["平滑曲面讀回後有 ", " 個實體"], "err.core_engine.smooth_solids"),
    (&["平滑曲面的體積和原網格差 ", "%"], "err.core_engine.smooth_volume"),
    (&["建立平滑實體失敗：", ""], "err.core_engine.bezier_failed"),
    // I18N-08：推拉面、圓角、倒角、薄殼
    (&["", " ", " mm 太大：比相鄰的邊或面還寬，無法建立。請改小一點（模型保持原狀）"], "err.core_bridge.too_big_wide"),
    (&["", " ", " mm 太大，無法建立（模型保持原狀）"], "err.core_bridge.too_big"),
    (&["薄殼厚度 ", " mm 無法建立：可能比物體最薄處還厚（模型保持原狀）"], "err.core_bridge.shell_too_thick"),
    // V0.19 階段 2：零件庫（session 新增訊息）
    (&["已將「", "」納入零件庫（連結 ", " 個零件）"], "msg.core_session.part_added"),
    (&["已將零件改名為「", "」"], "msg.core_session.part_renamed"),
    (&["已設定零件「", "」的預設顏色為 ", ""], "msg.core_session.part_color_set"),
    (&["已清除零件「", "」的預設顏色"], "msg.core_session.part_color_cleared"),
    (&["已刪除零件「", "」"], "msg.core_session.part_deleted"),
    // 0.29.0 自訂材質
    (&["已刪除自訂材質「", "」"], "msg.core_session.custom_material_deleted"),
    (&["仍有 ", " 個物體使用自訂材質「", "」，無法刪除"], "err.core_session.custom_material_in_use"),
    (&["找不到這個自訂材質"], "err.core_session.custom_material_not_found"),
    (&["已加入「", "」零件"], "msg.core_session.instance_added"),
    (&["已重新匯入零件「", "」（全部連結的零件已更新）"], "msg.core_session.part_reimported"),
    (&["正在編輯零件「", "」：改完按「完成編輯」存回零件庫，全部零件一起更新"], "msg.core_session.part_edit_begin"),
    (&["已更新零件「", "」（", " 個零件一起更新）"], "msg.core_session.part_edit_saved"),
    (&["已取消編輯零件「", "」，保留原零件"], "msg.core_session.part_edit_cancelled"),
    (&["仍有 ", " 個零件使用這個零件，無法刪除"], "err.core_session.part_in_use"),
    // V0.19 階段 3：爆炸圖
    (&["爆炸圖 ", "%"], "msg.core_session.explode_set"),
    // V0.20 階段 4：挖孔與共用孔規格
    (&["已新增孔規格「", "」"], "msg.core_session.hole_spec_added"),
    (&["已更新孔規格「", "」（", " 顆孔一起更新）"], "msg.core_session.hole_spec_updated"),
    (&["已刪除孔規格「", "」"], "msg.core_session.hole_spec_deleted"),
    (&["已打孔（", "）"], "msg.core_session.hole_drilled"),
    (&["這顆孔已是「", "」"], "msg.core_session.hole_already_spec"),
    (&["已將這顆孔改為「", "」"], "msg.core_session.hole_spec_changed"),
    (&["已將 ", " 顆孔由「", "」改為「", "」"], "msg.core_session.hole_spec_replaced"),
    (&["仍有 ", " 顆孔使用這個規格，無法刪除；請先批次改指到其他規格"], "err.core_session.hole_spec_in_use"),
    // V0.21 共用孔（草圖外型）
    (&["已將「", "」納入零件庫共用孔", ""], "msg.core_session.shared_captured"),
    (&["已將共用孔改名為「", "」"], "msg.core_session.shared_renamed"),
    (&["已刪除共用孔「", "」"], "msg.core_session.shared_deleted"),
    (&["已挖共用孔「", "」"], "msg.core_session.shared_cut"),
    (&["已更新共用孔「", "」（", " 個已挖洞一起重挖）"], "msg.core_session.shared_updated"),
    (&["正在編輯共用孔「", "」草圖：改完按「完成編輯」存回零件庫，全部已挖洞一起重挖"], "msg.core_session.shared_edit_begin"),
    (&["已取消編輯共用孔「", "」草圖，保留原外型"], "msg.core_session.shared_edit_cancelled"),
    (&["仍有 ", " 個已挖洞使用這個共用孔，無法刪除；請先刪除那些洞"], "err.core_session.shared_in_use"),
    // 0.32.0：動畫段落
    (&["動畫「", "」沒有變更"], "msg.core_session.anim_unchanged"),
    (&["已更新動畫「", "」"], "msg.core_session.anim_updated"),
    (&["已新增動畫「", "」"], "msg.core_session.anim_added"),
    (&["已刪除動畫「", "」"], "msg.core_session.anim_deleted"),
    (&["找不到動畫段落 ", ""], "err.core_session.anim_clip_missing"),
    (&["已把 ", " 個物件設為動畫在 ", " 秒的位置"], "msg.core_session.anim_pose_applied"),
    (&["已把 ", " 個物件設為動畫在 ", " 秒的位置（", " 個含斜切，已近似）"], "msg.core_session.anim_pose_applied_approx"),
    (&["已把拖好的位置設為目前位置（", " 個物件含斜切，已近似）"], "msg.core_session.interact_applied_approx"),
    // [PATTERNS 結尾]
];

fn has_cjk(s: &str) -> bool {
    s.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))
}

fn cjk_count(s: &str) -> usize {
    s.chars().filter(|c| ('\u{4e00}'..='\u{9fff}').contains(c)).count()
}

/// 顯示底層訊息前呼叫這個：套用三張對照表。
/// 先試本表的整句對照：nurbs/mesh 是子字串替換，先跑會把整句切碎
/// （例如「共用孔草圖沒有圖元，無法挖洞」裡的「草圖沒有圖元」被先換掉，
/// EXACT 就對不上）。本表翻不乾淨時才走 nurbs/mesh 後備路徑，
/// 兩邊取殘留中文較少的那個（變數是使用者自填中文名時兩邊相同，保留本表結果）。
pub(crate) fn localize_all(i18n: &I18n, text: &str) -> String {
    if i18n.current_lang() == "zh-TW" {
        return text.to_owned();
    }
    text.split('\n')
        .map(|line| {
            let core = localize_line(i18n, line);
            if !has_cjk(&core) {
                return core;
            }
            let fallback = localize(i18n, &crate::mesh_msg::localize(i18n, &crate::nurbs_msg::localize(i18n, line)));
            if cjk_count(&fallback) < cjk_count(&core) { fallback } else { core }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn localize(i18n: &I18n, text: &str) -> String {
    if i18n.current_lang() == "zh-TW" {
        return text.to_owned();
    }
    text.split('\n').map(|l| localize_line(i18n, l)).collect::<Vec<_>>().join("\n")
}

fn localize_line(i18n: &I18n, line: &str) -> String {
    if let Some(done) = whole(i18n, line) {
        return done;
    }
    // 多個原因用全形分號串在一起
    if line.contains('；') {
        return line.split('；').map(|p| localize_line(i18n, p)).collect::<Vec<_>>().join("; ");
    }
    // 「某操作失敗: 原因」只需要翻原因那一段
    for sep in [": ", "："] {
        if let Some((head, tail)) = line.split_once(sep) {
            let done = localize_line(i18n, tail);
            if done != tail {
                return format!("{head}: {done}");
            }
        }
    }
    line.to_owned()
}

/// 整段文字剛好是表裡的一句時回傳翻譯。
fn whole(i18n: &I18n, text: &str) -> Option<String> {
    if let Some((_, key)) = EXACT.iter().chain(detail_msg::EXACT).chain(scene_msg::EXACT).chain(build_msg::EXACT).find(|(zh, _)| *zh == text) {
        return Some(i18n.t(key).to_owned());
    }
    let (key, values) = PATTERNS
        .iter()
        .chain(detail_msg::PATTERNS)
        .chain(scene_msg::PATTERNS)
        .filter_map(|(parts, key)| captures(text, parts).map(|v| (parts, key, v)))
        // 變數裡含「；」或換行，代表樣板吃進了好幾句；這種情況交給上層逐句處理
        .filter(|(_, _, v)| v.iter().all(|s| !s.contains('；') && !s.contains('\n')))
        .max_by_key(|(parts, _, _)| parts.iter().map(|p| p.len()).sum::<usize>())
        .map(|(_, key, v)| (key, v))?;
    // 變數本身也可能是中文（例如形體名稱），一併翻譯
    let values: Vec<String> = values.iter().map(|v| localize_line(i18n, v)).collect();
    let args: Vec<(&str, &str)> = ["a", "b", "c", "d"].into_iter().zip(values.iter().map(String::as_str)).collect();
    Some(i18n.t_args(key, &args))
}

fn captures<'a>(text: &'a str, parts: &[&str]) -> Option<Vec<&'a str>> {
    let mut rest = text.strip_prefix(parts[0])?;
    let mut out = Vec::new();
    for (i, part) in parts.iter().enumerate().skip(1) {
        let at = if i + 1 == parts.len() { rest.strip_suffix(part)?.len() } else { rest.find(part)? };
        out.push(&rest[..at]);
        rest = &rest[at + part.len()..];
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 中文原文的出處。底層改了字，下面的測試就會指出哪一列要跟著改。
    const SOURCES: &[&str] = &[
        include_str!("../../../crates/session/src/lib.rs"),
        include_str!("../../../crates/session/src/command.rs"),
        include_str!("../../../crates/session/src/edit_state.rs"),
        include_str!("../../../crates/session/src/exec/mod.rs"),
        include_str!("../../../crates/session/src/exec/helpers.rs"),
        include_str!("../../../crates/session/src/exec/interact.rs"),
        include_str!("../../../crates/session/src/exec/scenes.rs"),
        include_str!("../../../crates/doc/src/scenes.rs"),
        include_str!("../../../crates/doc/src/places.rs"),
        include_str!("../../../crates/doc/src/guide.rs"),
        include_str!("../../../crates/doc/src/props.rs"),
        include_str!("../../../crates/doc/src/mark.rs"),
        include_str!("../../../crates/doc/src/storey.rs"),
        include_str!("../../../crates/session/src/exec/storeys.rs"),
        include_str!("../../../crates/doc/src/section_view.rs"),
        include_str!("../../../crates/session/src/exec/sections.rs"),
        include_str!("../../../crates/doc/src/sheet.rs"),
        include_str!("../../../crates/session/src/exec/sheets.rs"),
        include_str!("../../../crates/session/src/exec/marks.rs"),
        include_str!("../../../crates/doc/src/open.rs"),
        include_str!("../../../crates/session/src/exec/open.rs"),
        include_str!("../../../crates/doc/src/figure.rs"),
        include_str!("../../../crates/doc/src/figure/build.rs"),
        include_str!("../../../crates/doc/src/figure/act.rs"),
        include_str!("../../../crates/geom/src/figure/act.rs"),
        include_str!("../../../crates/geom/src/figure.rs"),
        include_str!("../../../crates/geom/src/build.rs"),
        include_str!("../../../crates/geom/src/build/wall.rs"),
        include_str!("../../../crates/geom/src/build/stairs.rs"),
        include_str!("../../../crates/geom/src/build/roof.rs"),
        include_str!("../../../crates/geom/src/build/trace.rs"),
        include_str!("../../../crates/geom/src/build/opening.rs"),
        include_str!("../../../crates/doc/src/build.rs"),
        include_str!("../../../crates/session/src/exec/build.rs"),
        include_str!("../../../crates/geom/src/figure/preset.rs"),
        include_str!("../../../crates/geom/src/glb/figure.rs"),
        include_str!("../../../crates/geom/src/glb/import.rs"),
        include_str!("../../../crates/session/src/exec/figure.rs"),
        include_str!("../../../crates/geom/src/guide.rs"),
        include_str!("../../../crates/geom/src/guide_sound.rs"),
        include_str!("../../../crates/geom/src/interact/places.rs"),
        include_str!("../../../crates/doc/src/scenes/links.rs"),
        include_str!("../../../crates/doc/src/interact.rs"),
        include_str!("../../../crates/doc/src/logic.rs"),
        include_str!("../../../crates/geom/src/interact/model.rs"),
        include_str!("../../../crates/geom/src/interact/camera.rs"),
        include_str!("../../../crates/geom/src/interact/camera_path.rs"),
        include_str!("../../../crates/geom/src/interact/pose.rs"),
        include_str!("../../../crates/session/src/exec/io.rs"),
        include_str!("../../../crates/session/src/exec/assembly.rs"),
        include_str!("../../../crates/session/src/exec/library.rs"),
        include_str!("../../../crates/session/src/exec/holes.rs"),
        include_str!("../../../crates/session/src/exec/modeling.rs"),
        include_str!("../../../crates/session/src/exec/sketch.rs"),
        include_str!("../../../crates/session/src/exec/face_sketch.rs"),
        include_str!("../../../crates/session/src/exec/extrude_lines.rs"),
        include_str!("../../../crates/geom/src/nurbs/lines.rs"),
        include_str!("../../../crates/session/src/exec/feature.rs"),
        include_str!("../../../crates/doc/src/lib.rs"),
        include_str!("../../../crates/doc/src/node.rs"),
        include_str!("../../../crates/doc/src/edit.rs"),
        include_str!("../../../crates/doc/src/library.rs"),
        include_str!("../../../crates/doc/src/holes.rs"),
        include_str!("../../../crates/doc/src/thread.rs"),
        include_str!("../../../crates/doc/src/hole_ops.rs"),
        include_str!("../../../crates/doc/src/flatten.rs"),
        include_str!("../../../crates/doc/src/serde_io.rs"),
        include_str!("../../../crates/doc/src/annot.rs"),
        include_str!("../../../crates/doc/src/pattern.rs"),
        include_str!("../../../crates/geom/src/lib.rs"),
        include_str!("../../../crates/geom/src/prim.rs"),
        include_str!("../../../crates/geom/src/mesh_data.rs"),
        include_str!("../../../crates/geom/src/align.rs"),
        include_str!("../../../crates/geom/src/sketch.rs"),
        include_str!("../../../crates/geom/src/sketch/edit.rs"),
        include_str!("../../../crates/geom/src/sketch/mesh_chain.rs"),
        include_str!("../../../crates/geom/src/sketch_auto.rs"),
        include_str!("../../../crates/geom/src/sketch_constraints.rs"),
        include_str!("../../../crates/geom/src/sketch_constraints/project.rs"),
        include_str!("../../../crates/geom/src/sketch_constraints/scale.rs"),
        include_str!("../../../crates/geom/src/face_prim.rs"),
        include_str!("../../../crates/geom/src/interact/track.rs"),
        include_str!("../../../crates/geom/src/interact/track_setup.rs"),
        include_str!("../../../crates/geom/src/text.rs"),
        include_str!("../../../crates/geom/src/stl.rs"),
        include_str!("../../../crates/geom/src/import2d.rs"),
        include_str!("../../../crates/geom/src/nurbs.rs"),
        include_str!("../../../crates/geom/src/dx123/read.rs"),
        include_str!("../../../crates/geom/src/dx123/zip.rs"),
        include_str!("../../../crates/engine/src/direct.rs"),
        include_str!("../../../crates/engine/src/direct/build.rs"),
        include_str!("../../../crates/engine/src/direct/tap_thread.rs"),
        include_str!("../../../crates/engine/src/direct/kernel.rs"),
        include_str!("../../../crates/engine/src/direct/tasks.rs"),
        include_str!("../../../crates/engine/src/direct/worker.rs"),
        include_str!("../../../crates/engine/src/direct/export_tasks.rs"),
        include_str!("../../../crates/engine/src/direct/direct_tests.rs"),
        include_str!("../../../crates/engine/src/worker_guard.rs"),
        include_str!("../../../crates/engine/src/lib.rs"),
        include_str!("../../../crates/kernel-api/src/verify.rs"),
        include_str!("../../../crates/engine/src/mesh_bool.rs"),
        include_str!("../../../crates/engine/src/mesh_convert.rs"),
        include_str!("../../../crates/engine/src/bezier_solid.rs"),
        include_str!("../../../crates/cadrum/src/d123.cpp"),
        include_str!("../../../crates/cadrum/src/occt/d123.rs"),
    ];

    /// 把固定片段接回完整句子；`values` 依序填在片段之間。
    fn join(parts: &[&str], values: [&str; 4]) -> String {
        let mut s = parts[0].to_owned();
        for (i, part) in parts.iter().enumerate().skip(1) {
            s.push_str(values[i - 1]);
            s.push_str(part);
        }
        s
    }

    fn samples() -> Vec<String> {
        let exact = EXACT.iter().chain(scene_msg::EXACT).chain(build_msg::EXACT).map(|(zh, _)| (*zh).to_owned());
        let patterns = PATTERNS.iter().chain(scene_msg::PATTERNS).map(|(parts, _)| join(parts, ["1", "2", "3", "4"]));
        exact.chain(patterns).collect()
    }

    #[test]
    fn zh_tw_values_match_the_source_text() {
        let zh = I18n::new("zh-TW");
        for (text, key) in EXACT.iter().chain(scene_msg::EXACT).chain(build_msg::EXACT) {
            assert_eq!(zh.t(key), *text, "{key}");
        }
        for (parts, key) in PATTERNS.iter().chain(scene_msg::PATTERNS) {
            assert_eq!(zh.t(key), join(parts, ["{a}", "{b}", "{c}", "{d}"]), "{key}");
        }
    }

    #[test]
    fn source_text_still_exists_in_lower_layers() {
        let exact = EXACT.iter().chain(scene_msg::EXACT).chain(build_msg::EXACT).map(|(zh, _)| *zh);
        let parts = PATTERNS.iter().chain(scene_msg::PATTERNS).flat_map(|(p, _)| p.iter().copied());
        for text in exact.chain(parts) {
            assert!(SOURCES.iter().any(|s| s.contains(text)), "底層找不到這段文字：{text}");
        }
    }

    #[test]
    fn english_has_no_cjk() {
        let en = I18n::new("en");
        for text in samples() {
            let out = localize_all(&en, &text);
            assert!(!has_cjk(&out), "{text} -> {out}");
        }
    }

    #[test]
    fn zh_tw_is_unchanged() {
        let zh = I18n::new("zh-TW");
        for text in samples() {
            assert_eq!(localize_all(&zh, &text), text);
        }
    }

    #[test]
    fn wrapped_joined_and_nested_messages_are_translated() {
        let en = I18n::new("en");
        // 共用孔兩句含 nurbs 表的片段「草圖沒有圖元」，整句對照必須優先於子字串替換；
        // 「放樣失敗：…」則是 nurbs 片段串接，走後備路徑。
        for text in ["Import failed: 檔案中沒有可匯入的實體", "已建立群組；已解除群組", "已放置方塊", "已建立群組\n已解除群組", "共用孔草圖沒有圖元，無法挖洞", "這張草圖沒有圖元，無法擷取共用孔外型", "放樣失敗：草圖沒有圖元", "已建立自由曲面"] {
            let out = localize_all(&en, text);
            assert!(!has_cjk(&out), "{text} -> {out}");
        }
    }
}
