# GDTF import: rigger bench

Status: BENCH DONE (Dec 24). Prototype only, in `tools/gdtf-bench` (own workspace). The controller is untouched.

## 1. Setup

- rigger 0.1.0 at `bc73a80` (2026-12-14), git only (not on crates.io). MIT or Apache-2.0. Edition 2024, so Rust 1.85 or later.
- QLX side: `look::import::gdtf_profile` as in `main` (0.8.0), called directly.
- Files: 3 real (Robe Robin Spiider, Rigger Complete, Generic RGBW8), 2 synthetic (4 cells, second break), 8 corrupt. GDTF Share needs an account and no Aputure, Brightline or Fluotec files were available here, so those are untested.
- Gaps in the bench: one maker file with pixels, no maker file with a second break that is not Robe, nothing from AC's rigs.

## 2. What each reads

| Item | QLX importer | rigger |
| --- | --- | --- |
| Modes, channels, offsets, 16-bit | yes | yes |
| Attribute map | 22 attribute names to 12 params. Every other channel is a `fixed` slot at its default | none, returns the whole tree; mapping is ours to write |
| Second DMX break | left out, note in report | read; per channel `Break(n)` |
| Virtual channels (no offset) | skipped | read, `Offset::Virtual` |
| Relations (virtual dimmer, master) | ignored | read (`Multiply`, `Override`) |
| Emitters (CIE xy, spectrum) | ignored | read: Spiider 4 emitters, 421 spectral points each |
| Gamuts, filters, DMX profiles, CRI | ignored | read |
| Repeated cells (geometry references with break offsets) | not read | read; footprint calc has bugs (3.3) |
| Malformed file | error or silent partial import | panic (section 4) |

## 3. Results

### 3.1 Robe Robin Spiider (2 MB, 10 modes)

- QLX: 10 modes, but 6 params mapped per mode (red, green, blue, white, cct, intensity) and 23 to 48 slots held fixed. Mode 10 (Pattern full RGBW): 6 of 54 slots mapped. Every other pixel or zone colour channel is a constant. Pixel modes are not usable per cell.
- QLX notes 3 modes with channels on a second break left out (modes 4, 7, 9; each has up to 24 break-2 offsets).
- rigger: 10 modes, 4 emitters with CIE xy (red 0.702/0.297, green 0.173/0.711, blue 0.155/0.021, white 0.293/0.287) and spectra, 9 to 16 multi-byte channels per mode, 3 modes with Break(1) and Break(2).
- Time 103 ms for the whole file, both readers.

### 3.2 Synthetic

- 4-cell RGB (break offsets 1, 4, 7, 10): QLX imports one cell, footprint 3 (real 12). rigger reports 3 channels, footprint 9 (real 12).
- Second break (RGB on break 1, dimmer on break 2): QLX imports RGB, notes the dimmer left out. rigger reads 4 channels on breaks 1 and 2.
- Generic RGBW8 (virtual dimmer): both agree: 4 channels, footprint 4; QLX skips the virtual one, rigger keeps it as virtual.
- Rigger Complete (its own test file): 0 modes in both readers. Not informative.

### 3.3 rigger footprint is not reliable at this revision

Compared with the highest break-1 offset in the XML (QLX uses this):

| Spiider mode | XML | QLX | rigger |
| --- | --- | --- | --- |
| 2 Basic, 5 Wash | 27 | 27 | 44 |
| 3 Advanced, 4 Full RGBW | 33 | 33 | 44 |
| 7 Pixel RGB | 34 | 34 | 44 |
| 8, 10, 6, 9, 1 | 66, 79, 47, 47, 49 | same | same |

Modes 2 and 5 have no break-2 channels and no cell offsets above 27, yet rigger reports 44; the cause is in its reference-geometry footprint code (not traced further). In the 4-cell file it matches channel geometry to the reference name, not the template, so it falls back to the last cell's base. Do not use rigger's footprint. Compute it from channels, breaks and reference offsets in our code.

## 4. Corrupt input

8 files, run in child processes, panic unwinding on:

| File | QLX | rigger |
| --- | --- | --- |
| truncated zip, not a zip, empty | error | panic (`unwrap`, "Could not find EOCD") |
| zip without description.xml | error | panic |
| no FixtureType | error | panic |
| XML cut in half | imports 1 fixed slot, no warning | panic |
| DMXBreak="0" | error ("no DMX modes") | panic (`todo!()`) |
| Offset="abc" | imports, drops that channel, no warning | panic (`unwrap`) |

rigger: 8 of 8 panics, 0 aborts, 0 hangs. `Gdtf::from_archive_bytes` returns no `Result`; its README lists error handling and malformed-input tests as not done. Catchable only with unwinding. QLX release builds that set `panic = "abort"` (the `wasm` profile does) would die. The workspace `release` profile unwinds.

QLX gap found: truncated XML and bad offsets import silently. Add a warning, independent of any rigger work.

## 5. MSRV and dependencies

- rigger needs 1.85 (edition 2024). QLX declares 1.75 in `studio-lx`, 1.83 in `qlx-native`; CI uses `stable`, so builds already pass on current Rust.
- Adding rigger to a QLX crate forces its `rust-version` up to 1.85. Keep it out of `studio-lx` and `qlx-native`.
- 33 crates in its tree (serde, quick-xml 0.39, zip 8.5, uuid, anyhow, flate2 with zlib-rs and zopfli). QLX already has its own unzip and XML reader.
- One author, version 0.1.0, no tag. Pin by rev.

## 6. Recommendation

1. Do not put rigger in `studio-lx`. Panics on bad files and the MSRV bump both count against it.
2. Use it as a separate converter: new tool `qlx-gdtf` (own crate, own build) that reads a GDTF in a child process, 20 s limit, and writes a QLX profile JSON. The controller imports the JSON, not the GDTF. Same shape as `qlx-profile`.
3. Do not use rigger's footprint. Compute it from channels, breaks and cell offsets.
4. What the converter must add over today: cells (one param set per cell with a cell index), second break (as a separate DMX address block, needs a profile schema change), emitters (carry xy per emitter into the profile for colour mixing), virtual channels and relations (master over cells).
5. Before that, test on AC's own Aputure, Brightline and Fluotec files. Only then decide if the schema work is worth it. If none of those carry emitters, the gain is cells and breaks only, and a 100 line extension of `gdtf_profile` may cost less than the tool.
6. Independent of rigger: warn on truncated XML and unparsable offsets in `gdtf_profile`.

## 7. Not done

- GDTF Share files (no account here). MVR import not compared.
- Mapping rigger output to the QLX profile schema.
- No report to rigger upstream. Footprint and panic findings are reproducible with `tools/gdtf-bench`.
