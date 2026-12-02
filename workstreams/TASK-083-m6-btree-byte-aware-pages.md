# TASK-083 — M6 byte-aware persistent B-tree page planning

Goal: reject writes only when no valid v0 balanced page layout fits the
current 4096-byte disk format. Do not select leaf depth from record count
alone: legitimate medium-size records may exceed one page when grouped.

## Implementation
- Plan the complete COW tree using the actual disk page encoder and
  placeholder page IDs before allocating any IDs or appending bytes.
- Keep pages immutable, root publication EveryBatch, existing manifest
  and CRC format, and uniform leaf depth on reopen.
- If a leaf is too large, try another separator count and a higher B-tree
  level while respecting nonempty children, sorted separators, and the
  v0 page size. Preserve the existing conservative failure for truly
  unrepresentable v0 layouts.
- On a failed planning attempt, preserve the previously acknowledged root
  *and* do not reserve page IDs or write orphan pages.
- Do not change LSM, Lens, protected files, disk format or durability
  protocol. No unrelated optimization and no performance claims.

## Independent tests
- Eight 600-byte values, seven 1900-byte values, and seven 3000-byte
  values must fit via different balanced topologies.
- Forty-eight medium-size values, mixed batch delete and reopen after
  every accepted state; compare ordered entries, get and ranges to an
  independently updated std::collections::BTreeMap.
- Two individually valid ~3900-byte records that cannot both fit under
  current strict v0 nonempty-child invariant must fail *before* any bytes
  or manifest changes, and later valid writes still succeed.
- Fault injection during the atomic publication of a medium-record
  batch preserves the previously acknowledged state on reopen.
- Exact-head Rust/Python CI, independently authored second-seed probe
  on a review-only branch, and protected-files check required.
