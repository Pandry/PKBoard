# Code from others

## tinyasr

The speech recogniser, from <https://github.com/dkaraush/tinyasr>, commit
`c2e03f26442ab2e4b9e14c3919a85eede2f86d84`, under the Apache License 2.0
(`tinyasr/LICENSE`). It is a copy of `src/`, `include/`, `Cargo.toml`,
`README.md` and `LICENSE`, unchanged. The crate of the same name on crates.io
is an older version under the GPL, so PKBoard can't use that one.
`Cargo.toml` next to this file is PKBoard's: it builds the copy without the
compiler's warnings about it.

To update it, copy those files again from a newer commit and change the commit
above. Only `src/voice/tinyasr.rs` uses it. The models it reads are pinned
there too: check that the new version still reads them.
