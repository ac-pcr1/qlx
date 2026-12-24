# gdtf-bench

Bench of the `rigger` GDTF reader against the QLX GDTF importer. Not in the QLX workspace: own `[workspace]` and lockfile (rigger needs Rust 1.85, QLX declares 1.75). Findings: `docs/design/gdtf-rigger-bench.md`.

```
cargo build --release
./target/release/gdtf-bench all fixtures/*.gdtf <other .gdtf files>
```

One child process per file, 20 s limit. Prints the QLX importer result and the rigger result per mode.

`fixtures/`: `Generic@RGBW8@test.gdtf` (from cpdt/gdtf-rs tests, MIT), `synth_*` and `bad_*` built by `make-fixtures.py`. Third-party maker files (Robe Robin Spiider, from the rigger test data) are not copied here.
