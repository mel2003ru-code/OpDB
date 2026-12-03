use opdb_core::btree_disk::{decode, encode, DiskPage, PAGE_SIZE};
use std::collections::BTreeMap;
use std::io::Write;
use std::process::{Command, Stdio};

fn reference(bytes: &[u8]) -> u32 {
    let mut value = u32::MAX;
    for byte in bytes {
        value ^= u32::from(*byte);
        for _ in 0..8 {
            value = (value >> 1) ^ (0xedb88320 & 0u32.wrapping_sub(value & 1));
        }
    }
    !value
}

fn page(entries: Vec<(Vec<u8>, Vec<u8>)>, children: Vec<u64>) -> DiskPage {
    DiskPage { id: 7, generation: 3, entries, children }
}

#[test]
fn actual_codec_checksums_match_independent_reference() {
    assert_eq!(reference(b"123456789"), 0xcbf43926);
    for seed in [1u64, 17, 88117, u64::MAX] {
        let mut state = seed;
        let mut model = BTreeMap::new();
        model.insert(Vec::new(), Vec::new());
        for i in 0u16..30 {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            model.insert(i.to_be_bytes().to_vec(), state.to_le_bytes().to_vec());
        }
        let entries: Vec<_> = model.into_iter().collect();
        for children in [vec![], (100..100 + entries.len() as u64 + 1).collect()] {
            let expected = page(entries.clone(), children);
            let encoded = encode(&expected).unwrap();
            assert_eq!(decode(&encoded).unwrap(), expected);
            assert_eq!(u32::from_le_bytes(encoded[4092..].try_into().unwrap()), reference(&encoded[..4092]));
        }
    }
    let boundary = page(vec![(vec![], vec![255; 4048])], vec![]);
    let encoded = encode(&boundary).unwrap();
    assert_eq!(decode(&encoded).unwrap(), boundary);
    assert_eq!(u32::from_le_bytes(encoded[4092..].try_into().unwrap()), reference(&encoded[..4092]));
}

#[test]
fn fixed_v0_fixture_and_python_zlib_agree_with_actual_codec() {
    // Fixed v0 header and payload; independent of production encode/decode.
    let prefix = [
        79,80,68,66,66,84,48,0, 0,0,0,0, 1,0,0,0,
        7,0,0,0,0,0,0,0, 3,0,0,0,0,0,0,0,
        1,0, 0,0, 6,0,0,0, 1,0,1,0,107,118,
    ];
    let mut fixture = [0u8; PAGE_SIZE];
    fixture[..prefix.len()].copy_from_slice(&prefix);
    let crc = reference(&fixture[..4092]);
    fixture[4092..].copy_from_slice(&crc.to_le_bytes());
    // Frozen bytes emitted by pre-change main 3ac9bf4 (not by this codec).
    assert_eq!(&fixture, include_bytes!("fixtures/task_088_v0_page.bin"));
    let expected = page(vec![(b"k".to_vec(), b"v".to_vec())], vec![]);
    assert_eq!(encode(&expected).unwrap(), fixture);
    assert_eq!(decode(&fixture).unwrap(), expected);
    let python = if cfg!(windows) { "python" } else { "python3" };
    let mut child = Command::new(python).args(["-c", "import sys,zlib; print(zlib.crc32(sys.stdin.buffer.read()))"])
        .stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().expect("Python with zlib required");
    child.stdin.take().unwrap().write_all(&fixture[..4092]).unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(result.status.success());
    assert_eq!(String::from_utf8(result.stdout).unwrap().trim().parse::<u32>().unwrap(), crc);
    for offset in 0..PAGE_SIZE {
        for bit in 0..8 {
            let mut corrupted = fixture;
            corrupted[offset] ^= 1 << bit;
            assert!(decode(&corrupted).is_err(), "offset={offset}, bit={bit}");
        }
    }
}
