# Working on RustWire

RustWire is a local-first desktop network monitor. Its central workflow is to select a time range, identify the apps and hosts responsible for the traffic, and inspect their connections. Windows and macOS share a Rust 2024 workspace and a GPUI / GPUI Kit interface. Their capture guarantees differ.

## Before editing

1. Read [README.md](README.md), then check `git status --short --branch --untracked-files=all`, `git diff` and `git diff --cached`. Inspect relevant untracked files. Preserve existing work and never stage unrelated changes.
2. Check the owning crate, its tests and the relevant guide: [development](docs/DEVELOPMENT.md), [UI design](docs/DESIGN.md), [sync](docs/HISTORY_SYNC.md) or [Windows acceptance](docs/ACCEPTANCE.md). Verify behavior in the current tree. An old test report, a version string or a proposed feature is not proof.
3. Follow the user's latest explicit decisions. Write repository documentation in English by default. Keep [README.zh-CN.md](README.zh-CN.md) in sync with the English README. Report to the user in Chinese unless they request another language.

## Hard boundaries

- **Keep the product version strictly numeric `0.x.x`.** Without explicit approval for a major version change, never set, build, tag or release `1.0.0` or higher, including prerelease variants. Completing features, passing tests or being asked to release does not grant that approval.
- The source of truth is `workspace.package.version` in the root [Cargo.toml](Cargo.toml). Members inherit it. Keep the application [Cargo.lock](Cargo.lock) under version control. Check both READMEs, packaged guides, resources, service status, package names and installers on a bump. Do not renumber history, dependencies, storage schemas or IPC versions to match a product version.
- Windows MSI `ProductVersion` is the workspace version. Increase monotonically from `0.3.0` within MSI field limits. Do not bypass downgrade checks for old `0.99.x` packages. Lifecycle fixtures must keep a separate product identity and version.
- **Ask before committing, tagging, pushing, signing, notarizing or publishing.** Obtain separate explicit approval before installing, upgrading, rolling back or removing a service or extension, changing startup or network settings, rebooting or testing sleep. A request for code does not authorize machine changes.
- Prefer Rust and system bindings. Before adding dependencies, check upstream versions, compatibility, licenses and build requirements. Confirm new languages, runtimes, drivers, remote services or product scope first. Do not copy Argus code, vendor patches, artwork or branding.

## Ownership and platform boundaries

| Crate | Responsibility |
|---|---|
| `rustwire-ui` | Shared pages, search, charts, selections, drill-down, CSV, settings, localization and async job scheduling. Platform modules own windows, tray/menu bar, icons, shortcuts and system integration. |
| `rustwire-core` | Byte and time semantics, identities, events, queries, capabilities and bounded replication messages. No Win32 or AppKit state in shared data. |
| `rustwire-collector` | Windows ETW and IP Helper; macOS interface counters and `nettop` snapshots. Report source, attribution, cadence and missing observations. |
| `rustwire-service` | Windows SCM service, queue, writer and maintenance; macOS in-process recording worker. macOS has no persistent system extension in this implementation. |
| `rustwire-ipc` | Restricted local Windows requests, identity checks, framing, timeouts and compatibility. |
| `rustwire-storage` | SQLite transactions, sharding, rollups, queries, snapshots and recovery. Keep platform-specific paths, locking and file protection at the boundary. |
| `rustwire-glasswire` | Static backup inspection, isolated recovery, deduplication, resumable import, archive queries and CLI. |
| `rustwire-sync` | Vaults, redaction, authenticated encrypted objects, transports, protected credentials, local cache and read-only device queries. No capture or UI. |
| `rustwire-package` | Native distribution assembly and verification: Windows MSI and macOS app/DMG. [Packaging scripts](.github/scripts/package.ps1) stage clean artifacts and checksums. |

Use platform modules and target-specific Cargo dependencies. Do not duplicate entire pages, pre-create empty crates, disable existing behavior or weaken tests to make another target compile. Views must not call capture APIs, run system commands or perform disk/network I/O directly. Schedule work off the UI thread, support cancellation and discard stale results.

## Data correctness

- Never modify an import source. Check SHA-256, partitions and sidecars before and after reading. Reject active, unsupported or unverifiable input. Recover only on isolated copies. Never use SQLite immutable mode to ignore a WAL that may contain committed transactions.
- Use UTC seconds and half-open intervals `[start, end)` internally. Display local civil days, time zones and regional formats. Keep exact nonnegative byte counts and check overflow. IDs may be negative; never cast an app ID to an unsigned index. PID alone is not a persistent identity. Windows path folding does not apply to native Mac paths.
- Resolve overlapping precisions by **whole windows before filtering or aggregating**. Do not interpolate coarse buckets into seconds. For unified history, local recording wins. Imports extend only the left boundary, newest-ending first, using complete buckets. Never fill later gaps or sum overlapping sources. Keep provenance and withdrawal reversible.
- Distinguish missing data, zero, offline, unavailable, unauthorized and unsupported. Never invent hosts, domains or process ownership. Preserve legacy `0.2.0` TCP receive bytes without assigning a peer. Count adapters, app traffic and loopback separately. DNS and brand matches are hints.
- Never treat snapshot deltas as flow events. Resets, process reuse, sleep, disconnection and queue overflow must not create spikes. On source changes rebuild the baseline. Never attribute an entire gap to its final second.
- Keep ranking pages consistent with one selection and snapshot. Invalidate stale responses after maintenance or a source change. Preserve idle coverage and legacy TCP splitting when changing export cursors. CSV must cover all matching pages.
- Publish imports atomically. Failure, cancellation or disk exhaustion must not expose partial batches. Version schema changes independently; include backups, restore procedures and rollback tests. Validate upgrades on copies, keep the previous program with its matching history and never automatically merge histories across a rollback.

## Privacy and authorization

- Offline viewing needs no elevation. Only the designated writer may modify a live capture store. Authenticate both IPC peers, validate versions, operations, lengths and deadlines, and reject arbitrary SQL, paths and commands. Never replay an uncertain write automatically after a disconnect.
- Detect capabilities, not just versions. Older `0.3.0` services omit `recent_event`; a numeric `0` is a valid cursor. Publishing Windows history needs `sync_export=1`. Retain tested legacy fallbacks and include a commit or binary hash in acceptance evidence.
- Do not disturb other ETW sessions or assume extension approval. Do not change firewall rules, intercept, redirect or decrypt traffic, capture payloads, enrich history online or send telemetry.
- Sync is off by default. Connecting is not consent to publish. Honor cancellation before committing authorization. Missing input is not a deletion request. Publish only the effective history of this device; never combine devices, write back replicas, upload app paths/icons or mix revisions during fallback. Keep credentials and recovery keys out of Git, logs, test output and screenshots.
- Never put real samples, private reports, databases or screenshots into Git, CI or public issues. Use only explicitly designated local directories for real backup validation; report aggregate counts and consistency only. Keep user paths, hostnames, identities, raw blobs and connection details out of default logs and diagnostics. Use synthetic fixtures for UI work and keep artifacts under ignored directories.

## Interface conventions

Follow [DESIGN.md](docs/DESIGN.md). Keep shared interaction semantics, platform fonts and shortcuts. Preserve the centered title/search group, minimum 800 × 480 logical window, circular indicators, square list selection, draggable scrollbars and offline SVG labels. Windows close-to-tray is distinct from quitting or stopping the service. Mac background recording is a session choice.

Update English and Simplified Chinese together. Use paired labels and typed formatters in [strings](crates/rustwire-ui/src/strings.rs). Refresh input hints and native menus without discarding edits. Keep settings keys, protocol values and persisted identities independent of translated display text. The default UI remains Simplified Chinese; the documentation default is English.

## Definition of done

1. Reproduce the old behavior first. Deliver a usable flow with regression tests and synthetic fixtures. For data changes cover corruption, duplicates, overlap, missing data, boundaries, failure and rollback. Separate synthetic results from real-machine evidence.
2. Follow the [verification commands](docs/DEVELOPMENT.md#checks) on Windows MSVC and native Apple silicon for supported targets. Check formatting, Clippy, tests and Release builds. Reconcile shared results across platforms; do not infer a Mac pass from Windows or vice versa. For documentation-only work check links, examples, language parity and the final diff.
3. For UI changes check both languages and themes, narrow windows, keyboard navigation, loading/empty/error states, chart interactions, Windows 100%/150% DPI and Mac Retina/Command shortcuts. For performance claims include the build, hardware, sample size, duration and measured numbers. Treat compilation, UI, capture, migration and installation as separate checks.
4. Update the relevant guides and both READMEs when usage changes. Recheck tracked and untracked files and version consistency. Report scope, commands, results, skipped checks with reasons and reproduction steps, remaining risks, documentation changes and whether the work can be archived.
