use super::*;

#[test]
fn doors_and_windows_fill_their_hole() {
    let mut door = Opening::new(OpeningKind::Door, 150.0);
    assert_eq!(door.parts().len(), 3, "框、門片、把手");
    door.w = 1500.0;
    assert_eq!(door.parts().len(), 5, "寬的是雙開");
    let window = Opening::new(OpeningKind::Window, 150.0);
    let parts = window.parts();
    assert_eq!(parts.iter().filter(|p| p.glass).count(), 1);
    let Geom::Extrude { profile, dist, .. } = &parts[0].geom else { panic!("窗框是擠出的") };
    assert_eq!((profile.entities.len(), *dist), (12, 170.0), "外框加兩個開口");
}

#[test]
fn small_or_broken_sizes_are_refused() {
    let door = Opening::new(OpeningKind::Door, 150.0);
    assert!(door.check().is_ok());
    for bad in [Opening { w: 100.0, ..door.clone() }, Opening { h: f64::NAN, ..door.clone() }, Opening { depth: 0.0, ..door.clone() }] {
        assert!(bad.check().is_err());
    }
    let moved = Opening { spot: Spot { seg: 2, along: 5.0, sill: 0.0 }, turn: true, ..door.clone() };
    assert!(door.same_shape(&moved), "只換位置不用重做零件");
}
