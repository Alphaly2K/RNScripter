# Compatibility checks

The command contract is described in the [*NScripter API reference](https://github.com/insani-org/nscripter-api-doc). The reference run uses [ONScripter Yuri v0.7.7beta](https://github.com/YuriSizuku/OnscripterYuri/releases/tag/v0.7.7beta) on macOS ARM64.

Run the two routes in the bundled Crossing script. The reference engine opens the script with `--root demos/crossing --enc:utf8 --font /path/to/font.ttf`. In RNScripter, the two inputs are reproducible with the terminal host.

```sh
printf '\n1\n\n\n' | cargo run --locked -- --trace demos/crossing/0.txt
printf '\n2\n\n\n' | cargo run --locked -- --trace demos/crossing/0.txt
```

Both engines show an arrival page followed by the route menu. The ferry route switches to `#1c5349` and the shore route switches to `#764729`. Each shows its own dialogue, advances to the common ending, and finishes. `cargo test --locked` tests both routes with the core API.

Download *Utakata* (泡沫) from the [NScripter author's archive](https://nscripter.com/archive/). The tested ZIP has SHA-256 `39a0771ec895ed427461f211c758afe56e6ac44629ea8cf8dbf423a7859414bc`. Run Yuri with the extracted game directory, a Japanese font and `--enc:sjis`. The RNScripter terminal host can inspect the same script.

```sh
cargo run --locked -- --trace --shift-jis /path/to/utakata/0.TXT
```

At the title, choose `始めから`. Both runs reach the first train dialogue. RNScripter emits the title background, standing picture, and music paths and exposes the two title choices. The check covers game flow through the first dialogue. Comparing the rendered title and playing through the rest of the story require a graphical host and additional archive and command support.
