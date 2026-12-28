//! Experimental one-command-at-a-time CLI over LSM, not a stable database API.
use crate::lsm::{db::Db, SyncPolicy};
use std::io::Write;

fn from_hex(s: &str) -> Result<Vec<u8>, String> {
    fn digit(x: u8) -> Option<u8> {
        match x {
            b'0'..=b'9' => Some(x - b'0'),
            b'a'..=b'f' => Some(x - b'a' + 10),
            b'A'..=b'F' => Some(x - b'A' + 10),
            _ => None,
        }
    }
    let bytes = s.as_bytes();
    if bytes.len() % 2 != 0 { return Err("hex input must have even length".into()); }
    bytes.chunks_exact(2).map(|p| {
        let a = digit(p[0]).ok_or("invalid hex digit")?;
        let b = digit(p[1]).ok_or("invalid hex digit")?;
        Ok((a << 4) | b)
    }).collect::<Result<Vec<_>, &str>>().map_err(str::to_owned)
}

fn to_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut result = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        result.push(HEX[(byte >> 4) as usize] as char);
        result.push(HEX[(byte & 15) as usize] as char);
    }
    result
}

/// Args exclude program name. Open/close on every call tests reopen persistence.
/// EveryBatch writes are acknowledged only after the operation and close succeed.
pub fn run(args: &[String], output: &mut impl Write) -> Result<(), String> {
    let usage = "usage: alpha_cli init DIR | put DIR KEY_HEX VALUE_HEX | get DIR KEY_HEX | delete DIR KEY_HEX | scan DIR PREFIX_HEX | scan-prefix DIR PREFIX_HEX";
    let verb = args.first().ok_or(usage)?;
    let dir = args.get(1).ok_or(usage)?;
    let expected = match verb.as_str() {
        "init" => 2, "put" => 4, "get" | "delete" | "scan" | "scan-prefix" => 3,
        _ => return Err(usage.into()),
    };
    if args.len() != expected { return Err(usage.into()); }
    let key = if expected >= 3 { from_hex(&args[2])? } else { Vec::new() };
    let value = if expected == 4 { from_hex(&args[3])? } else { Vec::new() };
    let mut db = Db::open(dir, SyncPolicy::EveryBatch).map_err(|e| format!("open: {e:?}"))?;
    let result: Result<String, String> = match verb.as_str() {
        "init" => Ok("OK\n".into()),
        "put" => db.put(&key, &value).map(|_| "OK\n".into()).map_err(|e| format!("put: {e:?}")),
        "delete" => db.delete(&key).map(|_| "OK\n".into()).map_err(|e| format!("delete: {e:?}")),
        "get" => db.try_get(&key).map(|value| match value {
            Some(data) => format!("VALUE {}\n", to_hex(&data)),
            None => "NOT_FOUND\n".into(),
        }).map_err(|e| format!("get: {e:?}")),
        "scan" | "scan-prefix" => (if verb == "scan-prefix" {
            db.scan_limit(&key, usize::MAX)
        } else {
            db.scan_all(&key)
        }).map(|rows| {
            let mut out = String::new();
            for (k, v) in rows {
                out.push_str(&format!("ENTRY {} {}\n", to_hex(&k), to_hex(&v)));
            }
            out.push_str("END\n");
            out
        }).map_err(|e| format!("scan: {e:?}")),
        _ => unreachable!("command checked above"),
    };
    let answer = result?;
    db.close().map_err(|e| format!("close: {e:?}"))?;
    output.write_all(answer.as_bytes()).map_err(|e| format!("stdout: {e}"))?;
    Ok(())
}
