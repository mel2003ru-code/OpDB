use opdb_core::alpha_cli::run;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);
struct TestDir(PathBuf);
impl TestDir {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "opdb-release-cli-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir(&root).expect("create isolated test path");
        Self(root)
    }
    fn db(&self) -> String { self.0.join("db").to_string_lossy().to_string() }
}
impl Drop for TestDir { fn drop(&mut self) { fs::remove_dir_all(&self.0).ok(); } }

fn call(db: &str, verb: &str, extra: &[&str]) -> Result<String, String> {
    let mut args = vec![verb.to_owned(), db.to_owned()];
    args.extend(extra.iter().map(|s| s.to_string()));
    let mut output = Vec::new();
    run(&args, &mut output)?;
    String::from_utf8(output).map_err(|e| e.to_string())
}

#[test]
fn binary_keys_empty_values_reopen_delete_and_prefix_scan() {
    let dir = TestDir::new();
    let db = dir.db();
    assert_eq!(call(&db, "init", &[]).unwrap(), "OK\n");
    assert_eq!(call(&db, "put", &["", ""]).unwrap(), "OK\n");
    assert_eq!(call(&db, "put", &["00ff", "beef"]).unwrap(), "OK\n");
    assert_eq!(call(&db, "put", &["00aa", "00"]).unwrap(), "OK\n");
    assert_eq!(call(&db, "get", &["00ff"]).unwrap(), "VALUE beef\n");
    assert_eq!(call(&db, "get", &["00"]).unwrap(), "NOT_FOUND\n");
    assert_eq!(call(&db, "scan", &["00"]).unwrap(), "ENTRY 00aa 00\nENTRY 00ff beef\nEND\n");
    assert_eq!(call(&db, "delete", &["00ff"]).unwrap(), "OK\n");
    assert_eq!(call(&db, "get", &["00ff"]).unwrap(), "NOT_FOUND\n");
    assert_eq!(call(&db, "scan", &[""]).unwrap(), "ENTRY  \nENTRY 00aa 00\nEND\n");
}

#[test]
fn reject_invalid_hex_and_commands_before_creating_database() {
    let dir = TestDir::new();
    let db = dir.db();
    assert!(call(&db, "put", &["a", "00"]).is_err());
    assert!(call(&db, "get", &["zz"]).is_err());
    assert!(call(&db, "unknown", &[]).is_err());
    assert!(!PathBuf::from(&db).exists());
}

#[test]
fn deterministic_trace_matches_independent_btreemap_after_reopen() {
    let dir = TestDir::new();
    let db = dir.db();
    let mut model = BTreeMap::new();
    let mut seed = 0x7ed2_d9a5_3311_922du64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for index in 0..96 {
        let byte = (next() % 17) as u8;
        let key = format!("{byte:02x}");
        if index % 4 == 0 {
            call(&db, "delete", &[&key]).unwrap();
            model.remove(&byte);
        } else {
            let value = format!("{:04x}", (next() % 65536) as u16);
            call(&db, "put", &[&key, &value]).unwrap();
            model.insert(byte, value);
        }
        if index % 12 == 0 {
            let actual = call(&db, "scan", &[""]).unwrap();
            let expected: String = model.iter()
                .map(|(key, value)| format!("ENTRY {key:02x} {value}\n"))
                .collect::<String>() + "END\n";
            assert_eq!(actual, expected);
        }
    }
}
