use crate::args::{NewArgs, RunArgs, ScheduleArgs};
use crate::{Api, Code, Paths};
use serde_json::json;

#[test]
fn schedule_reports_quantities_filters_and_exports_csv() {
    let dir = crate::test_dir("schedule");
    let mut api = Api::new(Paths::rooted(&dir).unwrap());
    api.create(&NewArgs { file: "house.d123".into(), force: true }).unwrap();
    api.run(&RunArgs {
        file: "house.d123".into(),
        ops: vec![
            json!({"op": "add_storey", "name": "1F", "height": 3000}),
            json!({"op": "add_wall", "points": [[0, 0], [4000, 0]], "thickness": 200, "height": 3000, "as": "w"}),
            json!({"op": "set_tag", "tag": "結構", "ids": ["$w"]}),
            json!({"op": "add_opening", "wall": "$w", "kind": "door", "along": 1000}),
            json!({"op": "add_prim", "kind": "box", "params": {"w": 500, "d": 400, "h": 300}}),
        ],
        out: None,
        in_place: true,
        dry_run: false,
        force: true,
    })
    .unwrap();

    let all = api
        .schedule(&ScheduleArgs { file: "house.d123".into(), by_storey: true, unit: Some("m".into()), out: Some("out.csv".into()), force: true, tag: None })
        .unwrap();
    assert_eq!(all["unit"], "m");
    assert_eq!(all["group_by_storey"], true);
    assert_eq!(all["totals"]["count"], 3);
    let expected_wall_area = 4000.0 * 3000.0 - 900.0 * 2100.0;
    assert!((all["totals"]["wall_area_mm2"].as_f64().unwrap() - expected_wall_area).abs() < 1e-6);
    let csv = std::fs::read(dir.join("out.csv")).unwrap();
    assert!(csv.starts_with(&[0xEF, 0xBB, 0xBF]));

    let tagged = api
        .schedule(&ScheduleArgs { file: "house.d123".into(), tag: Some("結構".into()), ..Default::default() })
        .unwrap();
    assert_eq!(tagged["totals"]["count"], 1);

    let untagged = api
        .schedule(&ScheduleArgs { file: "house.d123".into(), tag: Some(String::new()), ..Default::default() })
        .unwrap();
    assert_eq!(untagged["totals"]["count"], 2);

    let bad_tag = api.schedule(&ScheduleArgs { file: "house.d123".into(), tag: Some("nope".into()), ..Default::default() }).unwrap_err();
    assert_eq!(bad_tag.code, Code::NotFound);
    let bad_unit = api.schedule(&ScheduleArgs { file: "house.d123".into(), unit: Some("yd".into()), ..Default::default() }).unwrap_err();
    assert_eq!(bad_unit.code, Code::Usage);
}
