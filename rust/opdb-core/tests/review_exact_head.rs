//! Independently authored exact-head negative and edge-input CLI review.
use opdb_core::alpha_cli::run;
use std::fs;

fn call(path: &str, action: &str, extra: &[&str]) -> Result<String, String> {
    let mut args = vec![action.to_owned(), path.to_owned()];
    args.extend(extra.iter().map(|x| x.to_string()));
    let mut out = Vec::new();
    run(&args, &mut out)?;
    String::from_utf8(out).map_err(|e| e.to_string())
}

#[test]
fn independent_case_insensitive_hex_and_prefix_after_reopen() {
    let tmp = std::env::temp_dir().join(format!(
        "opdb-release-independent-{}-{:?}", std::process::id(), std::thread::current().id()));
    fs::create_dir_all(&tmp).unwrap();
    let db = tmp.join("db").to_string_lossy().to_string();
    assert_eq!(call(&db, "put", &["Ff00", "aBcD"]).unwrap(), "OK\n");
    assert_eq!(call(&db, "put", &["FF01", ""]).unwrap(), "OK\n");
    assert_eq!(call(&db, "scan", &["FF"]).unwrap(), "ENTRY ff00 abcd\nENTRY ff01 \nEND\n");
    assert_eq!(call(&db, "delete", &["FF00"]).unwrap(), "OK\n");
    assert_eq!(call(&db, "get", &["ff00"]).unwrap(), "NOT_FOUND\n");
    assert_eq!(call(&db, "get", &["ff01"]).unwrap(), "VALUE \n");
    assert!(call(&db, "put", &["ff01", "x"]).is_err());
    assert_eq!(call(&db, "get", &["ff01"]).unwrap(), "VALUE \n");
    fs::remove_dir_all(&tmp).unwrap();
}
