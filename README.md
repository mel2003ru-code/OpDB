# OpDB — Open Adaptive Database

![OpDB · experimental Rust storage engine for Linux x86_64](docs/assets/opdb-alpha.jpg)

OpDB is an experimental embedded key-value store for Linux x86_64. This alpha lets you write, reopen, read, scan by prefix and delete data from the command line. Each invocation opens the database again.

**Research alpha. Use a new directory and disposable test data.** There is no stable SQL interface, file compatibility guarantee across alphas or power-loss guarantee. The Python Lens and experimental B-tree are separate research components. This demo uses the Rust LSM.

[Download alpha.43](https://github.com/mel2003ru-code/OpDB/releases/tag/v0.1.0-alpha.43) · [Build and failure checks](https://github.com/mel2003ru-code/OpDB/actions/runs/52333856756) · [Verification of the published archive](https://github.com/mel2003ru-code/OpDB/actions/runs/52334459668)

## Try a key that survives a restart

Download `opdb-alpha-linux-x86_64-d3412d14ae3f.tar.gz` from the linked release. Open Bash in the download directory and run the following in a fresh shell. The first step checks the archive against the published SHA-256. No installation or admin rights are required.

```bash
(
set -eu
file=opdb-alpha-linux-x86_64-d3412d14ae3f.tar.gz
printf '%s  %s\n' '133b82f4ee3ef4ae18819ac86c89ab52bea5293029698841587a01b11bf43e11' "$file" | sha256sum --check
d="$(mktemp -d)"
tar -xzf "$file" -C "$d" bin/alpha_cli
cd "$d"
printf 'Demo directory: %s\n' "$d" >&2
bin/alpha_cli init store
bin/alpha_cli put store 616263 00ff
bin/alpha_cli get store 616263
bin/alpha_cli scan store 61
bin/alpha_cli delete store 616263
bin/alpha_cli get store 616263
)
```

The key is the hex encoding of `abc`. Its binary value is `00ff`. After the checksum line, expect these lines in order.

```text
OK
OK
VALUE 00ff
ENTRY 616263 00ff
END
OK
NOT_FOUND
```

The scan prefix `61` means `a`. The last line confirms the key was deleted. The example uses a fresh temporary directory. If anything differs, [open an issue](https://github.com/mel2003ru-code/OpDB/issues/new) with your Linux distribution, CPU architecture, tag, command and observed output. Use synthetic data and leave out secrets and private files.

## Research and development

OpDB (formerly MELDB) studies how to speed up repeated queries while preserving the original data. The [Python/SQLite reference](docs/LENS_0.1.md) maintains disposable aggregates called Lenses. The [native Rust LSM](rust/opdb-core/src/lsm/) backs the CLI. The [persistent B-tree](docs/BTREE_DESIGN.md) is a separate single-writer v0 experiment.

- [Development priorities](STRATEGY.md) and [task queue](workstreams/BACKLOG.md)
- [Benchmark method and limits](docs/benchmarks/README.md)
- [Query surface and format decisions](docs/adr/ADR-007-query-surface-and-disk-format.md)
- [Release policy](docs/release/ALPHA_STAGE_C2.md)

## Mission

- Correctness and durability before speed.
- Source of truth independent of disposable indexes, caches and predicted views.
- Measure the full cost: builds, migrations, CPU, RAM, disk I/O, p95/p99 latency and recovery.
- Fail closed if a derived representation is stale or cannot be validated.
- Preserve failed experiments and reproducible evidence.

## License

OpDB is released under the [Apache License 2.0](LICENSE).
