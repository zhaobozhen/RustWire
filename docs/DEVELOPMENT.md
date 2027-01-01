# RustWire development guide

[English README](../README.md) · [简体中文](../README.zh-CN.md) · [Project rules](../AGENTS.md)

Run commands from the repository root. The [workspace](../Cargo.toml) defines the product version. [CI](../.github/workflows/ci.yml) pins the toolchain and runs on Windows x64 MSVC and macOS arm64. Use Visual Studio C++ Build Tools and the Windows SDK on Windows, or Xcode on Apple silicon. macOS builds compile Metal shaders at runtime. Keep the bundled SQLite configuration; do not persist `LIBSQLITE3_SYS_USE_PKG_CONFIG` in your shell.

## Running locally

```sh
cargo run --release --locked -p rustwire-ui
```

The development binary is `target/release/rustwire-desktop` (`.exe` on Windows). A `Library` folder beside the executable takes precedence over the default location. An explicit `--library` overrides both.

| Platform | Local history and preferences | Capture |
|---|---|---|
| Windows | `%LOCALAPPDATA%\RustWire\Library` | The separately installed service runs from `%ProgramFiles%\RustWire` and writes under `%ProgramData%\RustWire`. `--library` does **not** isolate that service. |
| macOS | `~/Library/Application Support/RustWire/Library` | The app records under the selected library. The first sample establishes a baseline. Only comparable intervals count. |

- **Windows:** The ZIP includes an empty portable library. The per-user MSI installs the desktop files, not the service. `--tray` requests a minimized launch. If the tray is unavailable, closing the window exits. Disable login startup before moving a portable copy.
- **macOS:** Use `--processes`, `--map`, `--hosts` or `--settings` to choose the initial view. `--record` starts real local recording; omit it for read-only history review. Login startup requires the app bundle and macOS 13 or newer. Snapshot data does not drive Windows event alerts.
- **Both:** `rustwire.ini` stores library preferences, including `language=en` or `language=zh-CN`. A missing or invalid language defaults to Simplified Chinese. Keep test libraries separate from personal data.

## Offline import and verification

For a reproducible smoke test, pick **unused** paths. The sample creates a static backup and a matching library. The CLI commands below independently convert the backup to a second file outside the input directory.

```sh
cargo run --release --locked -p rustwire-glasswire --example sample -- .local/demo
cargo run --release --locked -p rustwire-glasswire --bin rustwire -- inspect .local/demo/backup
cargo run --release --locked -p rustwire-glasswire --bin rustwire -- import .local/demo/backup .local/archive.sqlite
cargo run --release --locked -p rustwire-glasswire --bin rustwire -- summary .local/archive.sqlite
```

Compare UTC bounds, row counts and exact received/sent bytes. The Windows package calls this tool `RustWire-CLI.exe`. For an actual migration, replace the backup and output paths. Use a different output file for each backup.

- A full backup includes `glasswire.db` and `stats/`. A single partition needs its original filename and lacks app and domain metadata. Preserve `SHA256.csv` and database sidecars. Never delete a WAL to make an import pass.
- A retry with the same static source and destination can resume committed partitions in `.rwtmp`. A matching completed import is verified rather than duplicated. Recovery runs only on isolated copies. Keep the original backup.
- Remove or restore batches through the import UI. Clearing local service history affects **all apps** in complete intervals, not just search matches. Snapshot restore switches histories; it does not combine them. Keep space for a full copy and one free snapshot slot (12 maximum).
- Ordinary search filters ranking rows. Port and protocol filters can change the totals. Local dates include the full final day; explicit end times are exclusive. Supply an ISO offset for an ambiguous local time.

<a name="checks"></a>
## Verification

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-features --locked
cargo build --workspace --release --locked
```

Run on each supported native target. Some Windows tests require a normal desktop session, temporary non-startup registry keys and unmodified loopback HTTP. An isolated test service does not establish that the installed service has been upgraded. The sync tests use local fixtures, not production cloud accounts.

<a name="ui-qa"></a>
### Synthetic UI checks

Use the default sample above. The QA binary checks the fixture marker outside `Library` and rejects mixed-in batches. Keep output in ignored directories. The normal desktop build does not enable the harness.

**Windows PowerShell** — use a dedicated shell so QA variables do not persist:

```powershell
New-Item -ItemType Directory -Force .local/qa | Out-Null
$env:RUSTWIRE_QA_DIR = (Resolve-Path .local/qa).Path
$env:RUSTWIRE_QA_VIEW = 'inputs'
$env:RUSTWIRE_QA_SIZE = '1160x800'
cargo run --release --locked --target-dir target/qa -p rustwire-ui --features ui-qa -- --library .local/demo/Library
if ($LASTEXITCODE -ne 0 -or !(Test-Path .local/qa/tests.log)) { throw 'QA did not complete' }
Get-Content .local/qa/tests.log
if (Select-String -Path .local/qa/tests.log -Pattern '^FAIL') { throw 'Input regression' }
```

**macOS**:

```sh
mkdir -p .local/qa-mac
RUSTWIRE_QA_DIR="$PWD/.local/qa-mac" RUSTWIRE_QA_VIEW=inputs RUSTWIRE_QA_SIZE=1160x800 \
  cargo run --release --locked --target-dir target/qa -p rustwire-ui --features ui-qa -- --library .local/demo/Library
cat .local/qa-mac/tests.log
```

Use a fresh report directory per run. Check assertions, not only the exit code. Set `RUSTWIRE_QA_DARK=1` for dark mode; unset for light. Test `RUSTWIRE_QA_SCALE` at `1` and `1.5` on Windows and check native Retina output on Mac.

| Scope | Scenes and setup |
|---|---|
| Language | Windows `language-toggle` at 1100×800 clicks both language buttons. Run `language-en` or `language-zh`, then reopen the same library with `settings` and `inputs` to check persistence. |
| Navigation and charts | `dashboard`, `inputs`, `custom`, `motion`, `error`. Keep the **default** sample for `inputs`; specialized fixtures replace its test domain. |
| Hosts and map | In a new sample directory append `--regions`, `--brands` or `--endpoints` to the sample command. Use the corresponding `regions`, `brand-search` or `endpoint-search` scene. Try `world-empty`, `world-fault`, `world-hover` and `world-many`. |
| Sources and storage | `cloud-setup`, `cloud-google`, `cloud-view` and `cloud-devices`. Windows `service-history` and `service-cloud` use an isolated service fixture. |
| Platform checks | Windows: `nics-select`, `events`, `rules`. Mac: `mac-views`, `mac-processes`, `mac-sockets` and `mac-adapters`. |

Never point screenshot runs at real libraries. Do not run live recording, service lifecycle, reboot or sleep scenarios without separate authorization. See [Windows acceptance](ACCEPTANCE.md) for the difference between a successful launch, capture and durable writes.

### Windows recording semantics

- The service consumes ETW metadata off the network path. It does not send test packets or DNS queries. An unambiguous local device path can be mapped to a drive when a process lifetime is observed. Do not merge older identities using today's drive mappings. Mapped IPv4 addresses use IPv4 keys for new history, not for rewriting existing records.
- The live app and socket window at UTC second T reports [T−2, T−1). Startup, loss and discontinuities invalidate it until it warms up. A missing rates_valid field means an older service. Late events within the 60-second backfill window still update durable totals, first-use alerts in this writer session and previous-month quota checks. Adapter rates use measured intervals; stored deltas remain exact.
- The bounded callback map may use spare capacity beyond 65,536 keys, up to 98,304, without growing again. Live socket detail has its own 65,536-row ceiling. Missing detail never truncates recorded history. Loss and partially observed seconds must be checked separately from byte totals. History retains partial bytes; the precise coverage API excludes buckets intersecting gaps.
- Only the dedicated writer commits history. Each tick folds identical history keys in chronological order; the rows counter still counts accepted input flows. The rollback journal and FULL synchronization remain enabled. The writer defers hourly compaction during backlog. A normal stop closes the owned trace and waits for callbacks before submitting the tail. This is not a guarantee against abrupt power loss.
- New services report optional session high-water marks in --status: batch_max_ms includes retries, commit_max_ms covers COMMIT attempts within one batch, maintenance_max_ms measures automatic compaction, pending_max counts outstanding samples at collection, and busy_retries is cumulative. Maxima need not come from the same batch. These fields contain no endpoints or paths.

### Investigating a slow Windows writer

Run the matched service executable with `--status` from the desktop installation directory. This query is local and does not start another trace. Older services may return only high-water marks. Current builds also report the latest completed batch (`write=last`), longest batch (`write=slowest`) and most recent batch taking at least one second (`write=last_slow`, if any). These are independent records; compare fields within one line. Repeated polls can report the same batch.

- `at` is the last tick's UTC second. `queue_ms` measures the oldest tick's residence before this write. `ticks` is the batch size, `remaining` the outstanding samples behind it at completion. No writer waits to fill a batch.
- `batch_ms` covers the storage call, including retries; `commit_ms` is its COMMIT phase. `lock_wait_ms` includes measured writer busy-handler sleep and lock backoff across all phases. `commit_lock_ms` is the overlap with COMMIT. Never add these values together. The remainder includes filesystem work, scheduling and SQLite processing, not exclusively disk latency.
- `retries` counts explicit retries including `commit_retries`. A short reader can cause a nonzero wait without any retry. Only plain SQLITE_BUSY with the transaction still open permits retrying COMMIT in place. A failed or ambiguous I/O is never automatically replayed. Journal mode, FULL synchronization, single-writer ownership and the 16-tick batch ceiling are unchanged.
- `slow_batches` counts completed storage calls taking at least 1000 ms, including failed calls. Check `saved`, loss counters and queue recovery independently. A stall still in progress is not a completed sample. Check storage counters over matching times, not a drive health label alone.

### Performance checks

```sh
cargo test --locked --release -p rustwire-storage --test history export_scaling -- --ignored --nocapture
cargo run --release --locked -p rustwire-glasswire --example measure -- .local/archive.sqlite --verify
cargo run --release --locked -p rustwire-storage --example soak -- 72
```

The first measures local paging, not end-to-end sync. The second checks history totals and drill-downs. The third simulates 72 hours; it does not replace a 72-hour real-machine run. Record hardware, build hash, sample size, duration and output before comparing results.

## Packaging

The [manual workflow](https://github.com/zhaobozhen/RustWire/actions/workflows/ci.yml) accepts `platform=both`, `windows` or `macos`. A push or PR builds and tests but does not publish a release.

- **Bundled Google login** is the manual workflow default. On `main`, configure Actions secrets `RUSTWIRE_GOOGLE_CLIENT_ID` and `RUSTWIRE_GOOGLE_CLIENT_SECRET` for the same **desktop** OAuth client. Only the packaging step receives them. The [check](../.github/scripts/google-drive.ps1) rejects incomplete configuration or missing values in the staged executable. This does not test real authorization. Installed app credentials are extractable; never use server credentials.
- **Without a client**, turn off `google_drive`. Users can supply their own desktop client. Local source builds also accept the two environment variables at compile time. Do not commit client JSON, refresh tokens or recovery keys. See [history sync](HISTORY_SYNC.md).
- [package.ps1](../.github/scripts/package.ps1) requires PowerShell 7.4+ and a fresh `dist/ci`. It writes `BUILD-INFO.txt` (including `google-drive=bundled` or `manual`) and `SHA256SUMS.txt`. Actions artifacts expire after 14 days. Neither signing nor notarization is performed.
- Windows uses static CRT. The script builds the service, binds its SHA-256 with `RUSTWIRE_BUNDLE_SERVICE_SHA256`, rebuilds, checks the hash again and stages an allowlist. A normal source build does not offer elevated service maintenance. Never recursively package a used application folder.
- The Mac packager checks the arm64 executable and bundle contents. The ZIP preserves execute bits, and the DMG is verified and mounted read-only for inspection. Launch and signing are separate checks.

## Windows service maintenance

Use the matching package and original installation account. The following queries are read-only; they do not install the service.

```powershell
.\RustWire-Service.exe --check-registration
.\RustWire-Service.exe --status
```

Registration checks path and startup type. Confirm the running build, capture state and write progress separately. `lost`, `dropped`, `unsaved` and `pending` count different things, not seconds of missing data. A missing `recent_event` is different from zero. Windows history publication also requires `sync_export=1`.

Service installation, update, rollback and removal require explicit administrator confirmation. Updating or uninstalling the desktop alone does not change the service. A rollback must use the previous executable with its paired history. Do not manually remove service files, protected snapshots or active databases.
