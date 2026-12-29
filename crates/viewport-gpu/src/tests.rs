//! 環境光與 shader 的測試。

mod env_tests {
    use crate::*;

    #[test]
    fn env_window_brighter_than_opposite_and_ground() {
        let key = KEY_LIGHT_DIR.normalize();
        for env in RenderEnvironment::ALL {
            let win = env_radiance(key, env).length();
            assert!(win > env_radiance(-key, env).length() * 1.5, "{env:?}");
        }
        assert!(
            env_radiance(Vec3::Z, RenderEnvironment::Studio).length()
                > env_radiance(Vec3::NEG_Z, RenderEnvironment::Studio).length()
        );
    }

    #[test]
    fn env_presets_differ() {
        // 戶外天頂比室內藍、室內比工作室暖（R/B 比）
        let out = env_radiance(Vec3::Z, RenderEnvironment::Outdoor);
        let ind = env_radiance(Vec3::new(0.0, 1.0, 0.2), RenderEnvironment::Indoor);
        assert!(out.z > out.x);
        assert!(ind.x > ind.z);
        let studio = env_radiance(Vec3::Z, RenderEnvironment::Studio);
        assert!((studio - out).length() > 0.1);
    }

    #[test]
    fn env_prefilter_blurs_peak_with_roughness() {
        let key = KEY_LIGHT_DIR.normalize();
        let sharp = env_prefilter(key, 0.0, RenderEnvironment::Studio).length();
        let rough = env_prefilter(key, 1.0, RenderEnvironment::Studio).length();
        assert!(
            rough < sharp,
            "rough {rough} should blur below sharp {sharp}"
        );
        assert!(rough > 0.1);
    }

    #[test]
    fn env_mip_data_sizes_and_encoding() {
        for env in RenderEnvironment::ALL {
            for mip in 0..ENV_MIPS {
                let size = (ENV_SIZE >> mip).max(1);
                assert_eq!(env_mip_data(mip, env).len(), (size * size * 6 * 4) as usize);
            }
        }
        let data = env_mip_data(0, RenderEnvironment::Studio);
        assert!(data.iter().step_by(4).any(|&r| r > 200));
    }

    #[test]
    fn light_view_proj_contains_scene() {
        let center = Vec3::new(100.0, 100.0, 25.0);
        let vp = light_view_proj(center, 80.0);
        for p in [
            center,
            center + Vec3::new(50.0, 0.0, 0.0),
            center + Vec3::new(0.0, -50.0, -25.0),
            center + Vec3::new(-40.0, 40.0, 25.0),
        ] {
            let clip = vp * p.extend(1.0);
            let ndc = clip.truncate() / clip.w;
            assert!(ndc.x.abs() <= 1.0 && ndc.y.abs() <= 1.0, "{p} -> {ndc}");
            assert!((0.0..=1.0).contains(&ndc.z), "{p} -> {ndc}");
        }
        // 朝光源移動深度變小（更靠近陰影相機）
        let toward = center + KEY_LIGHT_DIR.normalize() * 20.0;
        let d0 = (vp * center.extend(1.0)).z;
        let d1 = (vp * toward.extend(1.0)).z;
        assert!(d1 < d0);
    }

    #[test]
    fn shader_bind_groups_within_web_downlevel_limit() {
        // Web（WebGPU downlevel / WebGL2）max_bind_groups 只有 4；
        // shader 出現 @group(4) 會讓 WASM 版啟動 validation 失敗、
        // 卡在載入畫面（0.3.0 階段 C 材質貼圖曾踩到）。
        let shader = include_str!("shader.wgsl");
        for line in shader.lines() {
            let line = line.trim();
            if let Some(rest) = line.strip_prefix("@group(") {
                let group: u32 = rest
                    .split(')')
                    .next()
                    .and_then(|n| n.parse().ok())
                    .expect("group index");
                assert!(group < 4, "shader bind group {group} exceeds web limit 4");
            }
        }
    }

    #[test]
    fn shader_no_texture_sample_after_discard_in_fs_mesh() {
        // textureSample（隱含衍生量）只能在 uniform control flow 呼叫；
        // fs_mesh 的 alpha cutoff discard 若排在 sample_mat 之前，
        // Tint/naga uniformity 驗證會讓 shader module invalid，
        // WASM 啟動 panic 卡在載入畫面（0.3.1 實測，雲端＋手機皆然）。
        let shader = include_str!("shader.wgsl");
        let fs_mesh = shader
            .split("fn fs_mesh")
            .nth(1)
            .expect("fs_mesh exists")
            .split("\n// ---------- 3.")
            .next()
            .expect("fs_mesh body");
        let last_sample = fs_mesh.rfind("sample_mat(").expect("sample_mat calls");
        if let Some(discard) = fs_mesh.find("discard;") {
            assert!(
                discard > last_sample,
                "discard must come after all sample_mat calls in fs_mesh"
            );
        }
    }

    #[test]
    fn shader_no_texture_load_on_depth() {
        // depth texture 取樣三連坑（WASM 啟動即失敗）：textureLoad
        // （texelFetch）GLSL 不支援（0.3.2）、textureSampleLevel 對
        // depth 是 naga invalid type（0.3.3）。陰影只能
        // textureSampleCompareLevel＋sampler_comparison；SSAO 深度改
        // 編碼進 G-buffer 顏色通道，不再綁定 depth texture 取樣。
        let shader = include_str!("shader.wgsl");
        for line in shader.lines() {
            let code = line.split("//").next().unwrap_or("");
            assert!(
                !code.contains("textureLoad("),
                "textureLoad not supported on depth in GLSL: {line}"
            );
            assert!(
                !code.contains("textureSampleLevel(tex")
                    && !code.contains("g_depth_tex"),
                "depth texture must only be sampled via compare: {line}"
            );
        }
        assert!(shader.contains("textureSampleCompareLevel("));
        assert!(shader.contains("sampler_comparison"));
    }

    #[test]
    fn shader_no_duplicate_builtin_position_in_fragment() {
        // fragment 輸入 struct 已含 @builtin(position) 時，函式參數
        // 再加一處會 Built-in Position present more than once，
        // WASM 啟動 validation 失敗（fs_gbuffer 曾踩到：GBufOut.clip
        // ＋參數 frag_pos）。要用深度就讀 struct 裡那個欄位。
        let shader = include_str!("shader.wgsl");
        // 收集含 @builtin(position) 的 struct 名稱
        let mut pos_structs: Vec<&str> = Vec::new();
        for chunk in shader.split("struct ").skip(1) {
            let name = chunk.split_whitespace().next().unwrap_or("");
            let body = chunk.split("};").next().unwrap_or("");
            if body.contains("@builtin(position)") {
                pos_structs.push(name);
            }
        }
        assert!(!pos_structs.is_empty());
        for line in shader.lines() {
            let line = line.trim();
            if !line.starts_with("fn fs_") {
                continue;
            }
            let sig = line.split("->").next().unwrap_or(line);
            let takes_pos_struct = pos_structs
                .iter()
                .any(|name| sig.contains(&format!(": {name}")));
            if takes_pos_struct {
                assert!(
                    !sig.contains("@builtin(position)"),
                    "duplicate @builtin(position) in fragment signature: {line}"
                );
            }
        }
    }
}

mod buffer_limit_tests {
    use crate::prepare::split_counts;
    use crate::resources::{grown_capacity, max_elements};

    const LIMIT: u64 = 256 * 1024 * 1024;

    #[test]
    fn two_highlights_of_a_large_scan_stay_within_the_limit() {
        // 143.8 萬三角形的掃描檔，選取與懸停各一層：實際約 230 MB，
        // 進位到 2 的次方會變成 448 MB 而超過上限。
        let elem = std::mem::size_of::<crate::FlatVertex>();
        assert_eq!(elem, 28);
        let len: usize = 1_438_181 * 3 * 2;
        assert!((len.next_power_of_two() * elem) as u64 > LIMIT);
        let max = max_elements(elem, LIMIT);
        assert!(len <= max, "資料本身放得下，不應截斷");
        let cap = grown_capacity(len, max);
        assert!(cap >= len);
        assert!((cap * elem) as u64 <= LIMIT);
    }

    #[test]
    fn capacity_still_doubles_for_small_data() {
        assert_eq!(grown_capacity(300, max_elements(28, LIMIT)), 512);
    }

    #[test]
    fn truncation_keeps_whole_triangles() {
        let max = max_elements(28, LIMIT);
        assert_eq!(max % 3, 0);
        assert!((max * 28) as u64 <= LIMIT);
    }

    #[test]
    fn counts_shrink_with_a_truncated_upload() {
        assert_eq!(split_counts(10, 4, 6), (4, 6));
        assert_eq!(split_counts(7, 4, 6), (4, 3));
        assert_eq!(split_counts(3, 4, 6), (3, 0));
    }
}

/// 語法錯誤或保留字會讓所有平台一啟動就當機（0.40.6），編譯期看不出來，所以在這裡實際解析。
#[test]
fn shader_passes_naga_parse_and_validation() {
    let src = include_str!("shader.wgsl");
    let module = naga::front::wgsl::parse_str(src).unwrap_or_else(|e| panic!("{}", e.emit_to_string(src)));
    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::default())
        .validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(src)));
}

#[test]
fn marked_meshes_and_their_mask_share_the_same_depth_lift() {
    let shader = include_str!("shader.wgsl");
    for entry in ["fn vs_mesh(", "fn vs_mask("] {
        let body = &shader[shader.find(entry).expect(entry)..];
        let body = &body[..body.find("\n}").expect("body end")];
        assert!(body.contains("lift_marked("), "{entry}");
    }
}
