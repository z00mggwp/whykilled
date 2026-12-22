# Contributing

`cargo test`, `cargo fmt` and `cargo clippy` are all you need. There are no dependencies, and it should stay like that.

- Reading a new kind of line: `src/log.rs`, with a test that has the real line in it.
- Advice for people: `explain()` in `src/main.rs`. Short, and only what is true in every case.
- `tests/real.sh` fills memory on purpose. Leave it to CI.
