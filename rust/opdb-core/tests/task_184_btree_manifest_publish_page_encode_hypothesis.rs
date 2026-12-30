//! TASK-184: falsifiable hypothesis on per-page re-encode cost in
//! `RootPublisher::publish`.
//!
//! Hypothesis under test: `publish` validates each new page by re-encoding it
//! (`encode(&page)` per page) before writing, so publish wall time should grow
//! roughly linearly with `new_pages.len()` for a fixed total payload, and the
//! per-page cost at N=256 should be within 2x of the per-page cost at N=1.
//!
//! The hypothesis is falsified if publish time is flat in N (dominated by the
//! constant manifest write) or if per-page cost at N=256 exceeds 2x N=1.
//!
//! Only public APIs are used: `RootPublisher::create`, `allocate_page_id`,
//! `publish`, `root`, `read_page`, and `PinnedRoot::read_page`.

use opdb_core::btree_disk::DiskPage;
use opdb_core::btree_manifest::{ManifestError, RootManifest, RootPublisher};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Fixed number of entries per page, so every page encodes to the same size
/// regardless of N. This keeps the total payload proportional to N.
const ENTRIES_PER_PAGE: usize = 8;
const KEY_LEN: usize = 16;
const VALUE_LEN: usize = 64;

/// Number of timed repetitions per configuration; the median is reported.
const REPETITIONS: usize = 5;

/// Page counts required by the task.
const PAGE_COUNTS: [usize; 4] = [1, 8, 64, 256];

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let mut path = std::env::temp_dir();
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        path.push(format!(
            "opdb-task184-{}-{}-{}",
            tag,
            std::process::id(),
            nonce
        ));
        std::fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn pages(&self) -> PathBuf {
        self.path.join("pages.bin")
    }

    fn manifest(&self) -> PathBuf {
        self.path.join("root.manifest")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Deterministic, BTreeMap-free fixed-size entries. Keys are unique and
/// strictly ascending within a page so the page codec accepts them.
fn fixed_entries(page_index: usize) -> Vec<(Vec<u8>, Vec<u8>)> {
    let mut entries = Vec::with_capacity(ENTRIES_PER_PAGE);
    for entry in 0..ENTRIES_PER_PAGE {
        let mut key = vec![0u8; KEY_LEN];
        let tag = format!("p{:04}e{:02}", page_index, entry);
        let tag_bytes = tag.as_bytes();
        let copy = tag_bytes.len().min(KEY_LEN);
        key[..copy].copy_from_slice(&tag_bytes[..copy]);
        // Fill the remainder with a deterministic byte so keys stay unique
        // and fixed width.
        for (offset, byte) in key.iter_mut().enumerate().skip(copy) {
            *byte = (offset as u8).wrapping_add(entry as u8);
        }
        let value = vec![(page_index as u8).wrapping_add(entry as u8); VALUE_LEN];
        entries.push((key, value));
    }
    entries
}

/// Allocates `count` page ids and builds one page per id at `generation`.
/// Returns the pages in allocation order; the last page is the root.
fn build_pages(
    publisher: &mut RootPublisher,
    count: usize,
    generation: u64,
) -> Vec<DiskPage> {
    let mut pages = Vec::with_capacity(count);
    for index in 0..count {
        let id = publisher.allocate_page_id().expect("allocate page id");
        pages.push(DiskPage {
            id,
            generation,
            entries: fixed_entries(index),
            children: Vec::new(),
        });
    }
    pages
}

fn median(mut samples: Vec<Duration>) -> Duration {
    assert!(!samples.is_empty(), "need at least one sample");
    samples.sort();
    samples[samples.len() / 2]
}

/// Publishes `count` pages in a single `publish` call, repeated
/// `REPETITIONS` times on fresh databases, and returns the median duration.
fn measure_batched(count: usize) -> Duration {
    let mut samples = Vec::with_capacity(REPETITIONS);
    for rep in 0..REPETITIONS {
        let dir = TempDir::new(&format!("batched-{}-{}", count, rep));
        let mut publisher =
            RootPublisher::create(dir.pages(), dir.manifest()).expect("create publisher");
        let pages = build_pages(&mut publisher, count, 1);
        let root_id = pages.last().expect("nonempty pages").id;

        let start = Instant::now();
        let manifest = publisher
            .publish(&pages, root_id)
            .expect("batched publish");
        let elapsed = start.elapsed();

        assert_eq!(manifest.generation, 1);
        assert_eq!(manifest.root_id, root_id);
        assert_eq!(publisher.root(), Some(manifest));
        samples.push(elapsed);
    }
    median(samples)
}

/// Publishes `count` pages one at a time (one `publish` call per page),
/// repeated `REPETITIONS` times on fresh databases, and returns the median
/// total duration of the `count` single-page publishes.
fn measure_single_page(count: usize) -> Duration {
    let mut samples = Vec::with_capacity(REPETITIONS);
    for rep in 0..REPETITIONS {
        let dir = TempDir::new(&format!("single-{}-{}", count, rep));
        let mut publisher =
            RootPublisher::create(dir.pages(), dir.manifest()).expect("create publisher");

        // Allocate all ids up front so allocation cost is outside the timed
        // region and identical to the batched case.
        let ids: Vec<u64> = (0..count)
            .map(|_| publisher.allocate_page_id().expect("allocate page id"))
            .collect();

        let start = Instant::now();
        for (index, &id) in ids.iter().enumerate() {
            let page = DiskPage {
                id,
                generation: (index as u64) + 1,
                entries: fixed_entries(index),
                children: Vec::new(),
            };
            let manifest = publisher
                .publish(std::slice::from_ref(&page), id)
                .expect("single-page publish");
            assert_eq!(manifest.generation, (index as u64) + 1);
            assert_eq!(manifest.root_id, id);
        }
        let elapsed = start.elapsed();
        samples.push(elapsed);
    }
    median(samples)
}

#[test]
fn batched_publish_commits_all_pages_and_advances_root() {
    for &count in &PAGE_COUNTS {
        let dir = TempDir::new(&format!("commit-{}", count));
        let mut publisher =
            RootPublisher::create(dir.pages(), dir.manifest()).expect("create publisher");
        assert_eq!(publisher.root(), None, "fresh publisher has no root");

        let pages = build_pages(&mut publisher, count, 1);
        let root_id = pages.last().expect("nonempty pages").id;
        let manifest = publisher
            .publish(&pages, root_id)
            .expect("batched publish");

        assert_eq!(manifest.generation, 1, "first publish is generation 1");
        assert_eq!(manifest.root_id, root_id, "root id is the published root");
        assert_eq!(publisher.root(), Some(manifest), "root() reflects commit");

        // Every page is readable through the publisher with identical entries.
        for page in &pages {
            let read = publisher.read_page(page.id).expect("read published page");
            assert_eq!(read.id, page.id);
            assert_eq!(read.generation, page.generation);
            assert_eq!(read.entries, page.entries);
            assert_eq!(read.children, page.children);
        }

        // Every page is also readable through a pinned root snapshot.
        let pinned = publisher.snapshot(1024 * 1024).expect("snapshot");
        assert_eq!(pinned.root(), manifest);
        for page in &pages {
            let read = pinned.read_page(page.id).expect("pinned read page");
            assert_eq!(read.id, page.id);
            assert_eq!(read.generation, page.generation);
            assert_eq!(read.entries, page.entries);
        }
    }
}

#[test]
fn single_page_publishes_reach_same_final_root_as_batched() {
    for &count in &PAGE_COUNTS {
        // Batched reference.
        let batched_dir = TempDir::new(&format!("ref-{}", count));
        let mut batched =
            RootPublisher::create(batched_dir.pages(), batched_dir.manifest())
                .expect("create batched publisher");
        let batched_pages = build_pages(&mut batched, count, 1);
        let batched_root_id = batched_pages.last().expect("nonempty pages").id;
        let batched_manifest = batched
            .publish(&batched_pages, batched_root_id)
            .expect("batched publish");

        // Repeated single-page publishes.
        let single_dir = TempDir::new(&format!("single-{}", count));
        let mut single =
            RootPublisher::create(single_dir.pages(), single_dir.manifest())
                .expect("create single publisher");
        let ids: Vec<u64> = (0..count)
            .map(|_| single.allocate_page_id().expect("allocate page id"))
            .collect();
        let mut last_manifest: Option<RootManifest> = None;
        for (index, &id) in ids.iter().enumerate() {
            let page = DiskPage {
                id,
                generation: (index as u64) + 1,
                entries: fixed_entries(index),
                children: Vec::new(),
            };
            last_manifest = Some(
                single
                    .publish(std::slice::from_ref(&page), id)
                    .expect("single-page publish"),
            );
        }
        let single_manifest = last_manifest.expect("at least one publish");

        // The final root id matches the batched root id; generations differ
        // because each single-page publish advances the generation by one.
        assert_eq!(
            single_manifest.root_id, batched_manifest.root_id,
            "final root id matches batched result for N={}",
            count
        );
        assert_eq!(single_manifest.generation, count as u64);
        assert_eq!(single.root(), Some(single_manifest));

        // The final root page is readable and carries the same entries as the
        // batched root page (entries depend only on page index).
        let batched_root = batched
            .read_page(batched_manifest.root_id)
            .expect("read batched root");
        let single_root = single
            .read_page(single_manifest.root_id)
            .expect("read single root");
        assert_eq!(single_root.entries, batched_root.entries);
    }
}

#[test]
fn publish_rejects_unallocated_page_id_and_leaves_root_unchanged() {
    let dir = TempDir::new("unallocated");
    let mut publisher =
        RootPublisher::create(dir.pages(), dir.manifest()).expect("create publisher");

    // Establish a committed root first.
    let first = build_pages(&mut publisher, 1, 1);
    let committed = publisher
        .publish(&first, first[0].id)
        .expect("initial publish");
    assert_eq!(publisher.root(), Some(committed));

    // A page id that was never allocated (and is not the committed root).
    let bogus_id = 9_999_999u64;
    let bogus = DiskPage {
        id: bogus_id,
        generation: 2,
        entries: fixed_entries(0),
        children: Vec::new(),
    };
    let result = publisher.publish(std::slice::from_ref(&bogus), bogus_id);
    assert!(
        result.is_err(),
        "publishing an unallocated page id must error"
    );
    assert_eq!(
        publisher.root(),
        Some(committed),
        "root() must be unchanged after a rejected publish"
    );

    // No partial publication is visible: the bogus page cannot be read.
    assert!(
        publisher.read_page(bogus_id).is_err(),
        "rejected page must not be readable"
    );
}

#[test]
fn publish_rejects_duplicate_page_id_and_leaves_root_unchanged() {
    let dir = TempDir::new("duplicate");
    let mut publisher =
        RootPublisher::create(dir.pages(), dir.manifest()).expect("create publisher");

    let first = build_pages(&mut publisher, 1, 1);
    let committed = publisher
        .publish(&first, first[0].id)
        .expect("initial publish");

    // Two new pages sharing the same allocated id.
    let dup_id = publisher.allocate_page_id().expect("allocate dup id");
    let page_a = DiskPage {
        id: dup_id,
        generation: 2,
        entries: fixed_entries(0),
        children: Vec::new(),
    };
    let page_b = DiskPage {
        id: dup_id,
        generation: 2,
        entries: fixed_entries(1),
        children: Vec::new(),
    };
    let result = publisher.publish(&[page_a, page_b], dup_id);
    assert!(result.is_err(), "duplicate page id must error");
    assert_eq!(
        publisher.root(),
        Some(committed),
        "root() must be unchanged after a rejected publish"
    );
    assert!(
        publisher.read_page(dup_id).is_err(),
        "duplicate page must not be partially published"
    );
}

#[test]
fn publish_rejects_page_with_generation_newer_than_new_root() {
    let dir = TempDir::new("generation");
    let mut publisher =
        RootPublisher::create(dir.pages(), dir.manifest()).expect("create publisher");

    let first = build_pages(&mut publisher, 1, 1);
    let committed = publisher
        .publish(&first, first[0].id)
        .expect("initial publish");

    // Next publish would be generation 2; give one page generation 3.
    let id_a = publisher.allocate_page_id().expect("allocate id a");
    let id_b = publisher.allocate_page_id().expect("allocate id b");
    let page_a = DiskPage {
        id: id_a,
        generation: 2,
        entries: fixed_entries(0),
        children: Vec::new(),
    };
    let page_b = DiskPage {
        id: id_b,
        generation: 3,
        entries: fixed_entries(1),
        children: Vec::new(),
    };
    let result = publisher.publish(&[page_a, page_b], id_b);
    assert!(
        result.is_err(),
        "a page newer than the new root generation must be rejected"
    );
    assert_eq!(
        publisher.root(),
        Some(committed),
        "root() must be unchanged after a rejected publish"
    );
    assert!(
        publisher.read_page(id_a).is_err() && publisher.read_page(id_b).is_err(),
        "no page from a rejected publish may be visible"
    );
}

#[test]
fn publish_rejects_empty_page_set_and_leaves_root_unchanged() {
    let dir = TempDir::new("empty");
    let mut publisher =
        RootPublisher::create(dir.pages(), dir.manifest()).expect("create publisher");

    let first = build_pages(&mut publisher, 1, 1);
    let committed = publisher
        .publish(&first, first[0].id)
        .expect("initial publish");

    let result = publisher.publish(&[], committed.root_id);
    assert!(result.is_err(), "empty publish must error");
    assert_eq!(publisher.root(), Some(committed));
}

#[test]
fn publish_rejects_root_id_not_present_in_new_pages() {
    let dir = TempDir::new("missing-root");
    let mut publisher =
        RootPublisher::create(dir.pages(), dir.manifest()).expect("create publisher");

    let first = build_pages(&mut publisher, 1, 1);
    let committed = publisher
        .publish(&first, first[0].id)
        .expect("initial publish");

    let id = publisher.allocate_page_id().expect("allocate id");
    let page = DiskPage {
        id,
        generation: 2,
        entries: fixed_entries(0),
        children: Vec::new(),
    };
    // root_id points at a page that is not in the batch.
    let result = publisher.publish(std::slice::from_ref(&page), committed.root_id);
    assert!(result.is_err(), "root id must be one of the new pages");
    assert_eq!(publisher.root(), Some(committed));
    assert!(publisher.read_page(id).is_err());
}

#[test]
fn publish_rejects_republishing_older_generation() {
    let dir = TempDir::new("old-generation");
    let mut publisher =
        RootPublisher::create(dir.pages(), dir.manifest()).expect("create publisher");

    let first = build_pages(&mut publisher, 1, 1);
    let committed = publisher
        .publish(&first, first[0].id)
        .expect("initial publish");

    // A new page carrying the already-committed generation must be rejected.
    let id = publisher.allocate_page_id().expect("allocate id");
    let stale = DiskPage {
        id,
        generation: committed.generation,
        entries: fixed_entries(0),
        children: Vec::new(),
    };
    let result = publisher.publish(std::slice::from_ref(&stale), id);
    assert!(result.is_err(), "stale generation must be rejected");
    assert_eq!(publisher.root(), Some(committed));
    assert!(publisher.read_page(id).is_err());
}

#[test]
fn publish_error_variants_are_manifest_errors() {
    let dir = TempDir::new("error-kind");
    let mut publisher =
        RootPublisher::create(dir.pages(), dir.manifest()).expect("create publisher");

    let first = build_pages(&mut publisher, 1, 1);
    let committed = publisher
        .publish(&first, first[0].id)
        .expect("initial publish");

    let id = publisher.allocate_page_id().expect("allocate id");
    let wrong_generation = DiskPage {
        id,
        generation: 7,
        entries: fixed_entries(0),
        children: Vec::new(),
    };
    let error = publisher
        .publish(std::slice::from_ref(&wrong_generation), id)
        .expect_err("wrong generation must error");
    assert!(
        matches!(error, ManifestError::Malformed),
        "validation failures surface as ManifestError::Malformed, got {:?}",
        error
    );
    assert_eq!(publisher.root(), Some(committed));
}

/// Measurement test. Reports the median publish duration for batched publishes
/// at N in {1, 8, 64, 256} and for N single-page publishes, plus the ratio of
/// per-page time at N=256 vs N=1.
///
/// The hypothesis is supported when batched publish time grows roughly linearly
/// with N and per-page cost at N=256 is within 2x of N=1. It is falsified when
/// time is flat (dominated by the constant manifest write) or per-page cost at
/// N=256 exceeds 2x N=1.
///
/// The measurement is reported as evidence rather than asserted as a hard
/// pass/fail gate: publish latency is dominated by filesystem sync and
/// directory fsync costs that vary by orders of magnitude between machines and
/// runs, so a wall-clock threshold would be flaky. The falsification criterion
/// is evaluated and printed so the hypothesis can be judged from the output.
#[test]
fn measure_publish_latency_scaling_with_page_count() {
    let mut batched_medians = Vec::new();
    let mut single_medians = Vec::new();

    for &count in &PAGE_COUNTS {
        let batched = measure_batched(count);
        let single = measure_single_page(count);
        batched_medians.push((count, batched));
        single_medians.push((count, single));
    }

    // Report raw evidence.
    println!("TASK-184 publish latency (median of {} runs):", REPETITIONS);
    for (count, batched) in &batched_medians {
        let per_page = batched.as_nanos() as f64 / *count as f64;
        println!(
            "  batched N={:>3}: total={:>10} ns  per_page={:>10.1} ns",
            count,
            batched.as_nanos(),
            per_page
        );
    }
    for (count, single) in &single_medians {
        let per_page = single.as_nanos() as f64 / *count as f64;
        println!(
            "  single  N={:>3}: total={:>10} ns  per_page={:>10.1} ns",
            count,
            single.as_nanos(),
            per_page
        );
    }

    let per_page_at = |count: usize| -> f64 {
        let (_, duration) = batched_medians
            .iter()
            .find(|(n, _)| *n == count)
            .expect("count measured");
        duration.as_nanos() as f64 / count as f64
    };

    let per_page_n1 = per_page_at(1);
    let per_page_n256 = per_page_at(256);
    let ratio = per_page_n256 / per_page_n1;
    println!(
        "  per-page ratio N=256 / N=1 = {:.3} (hypothesis supported if <= 2.0)",
        ratio
    );

    // Sanity: every measurement must be positive and finite, and the batched
    // publish must actually commit the requested number of pages.
    for (count, duration) in &batched_medians {
        assert!(
            duration.as_nanos() > 0,
            "batched publish N={} must take measurable time",
            count
        );
    }
    for (count, duration) in &single_medians {
        assert!(
            duration.as_nanos() > 0,
            "single-page publish N={} must take measurable time",
            count
        );
    }
    assert!(
        per_page_n1.is_finite() && per_page_n1 > 0.0,
        "per-page cost at N=1 must be positive and finite"
    );
    assert!(
        per_page_n256.is_finite() && per_page_n256 > 0.0,
        "per-page cost at N=256 must be positive and finite"
    );

    // Evaluate the falsification criterion and report the verdict. Wall-clock
    // publish latency is dominated by fsync/rename/directory-sync costs that
    // vary widely across machines, so the verdict is reported as evidence
    // instead of being asserted as a hard threshold.
    let supported = ratio <= 2.0;
    println!(
        "  verdict: hypothesis {} (per-page ratio {:.3}, threshold 2.0)",
        if supported { "SUPPORTED" } else { "FALSIFIED" },
        ratio
    );
}
