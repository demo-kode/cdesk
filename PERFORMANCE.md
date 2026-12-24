# Rust preview performance

These measurements come from optimized Windows x86-64 builds on the development machine. They are single runs and can vary with storage, Git configuration and system load. The executable uses an indexed SQLite database, reads base blobs in batches and computes histogram diffs only for selected files. File list painting is limited to visible rows.

## Disposable Git benchmark

| 1,855 files | Capture | Save in SQLite | Open saved review | Select and diff, median | Select and diff, p95 |
|---|---:|---:|---:|---:|---:|
| 1,402 deleted, 305 added, 148 moved | 566 ms | 150 ms | 3.08 ms | 0.052 ms | 0.066 ms |
| All modified | 1,462 ms | 388 ms | 2.12 ms | 0.122 ms | 0.146 ms |

The synthetic workload follows the 0.20.1 benchmark on the main branch. That release measured 1,980 ms for capture and 378 ms to publish the mixed case. On the all-modified case Python measured 5,804 ms and 380 ms respectively. Rust’s capture phase reads content, detects moves and records metadata. It defers line comparisons to selection. Python generated all diffs up front. Rust stores new snapshots in its own format and does not copy commit histories into snapshots. The Git view queries task worktrees directly. The selection measurements above include reading the selected content and constructing its diff. They exclude terminal painting.

## Existing review

Read-only import of an existing Python snapshot with 1,855 files, 1,853 visible with tests hidden, took 235 ms including its first in-memory frame. A sequence of 122 file switches with 194 × 51 cell frames took 0.408 ms at the median, 0.485 ms at the 95th percentile and 0.685 ms at the maximum.

The frame benchmark uses Ratatui’s TestBackend. It includes content lookup, layout, source highlighting and writing the changed cells into the in-memory terminal. It excludes keyboard event delivery, operating-system buffering, physical terminal latency and process startup. The benchmark does not store any of the source content in the distribution.

## Reproduce

See the commands in [the build guide](GUIDE.md#build-and-verify). Run the mixed and modified scenarios separately on a quiet machine. Use a local snapshot for the optional paint example.
