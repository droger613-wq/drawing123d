#[test]
fn dump_lock() {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../Cargo.lock")).unwrap();
    panic!("LOCK-BEGIN\n{text}LOCK-END");
}
