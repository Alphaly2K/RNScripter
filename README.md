# RNScripter

RNScripter is an independent NScripter interpreter written in Rust and licensed under LGPL-2.1-only. The library exposes a script VM that receives input and time from the host and returns scene state and audio requests. The terminal program runs scripts for debugging and compatibility checks.

## Try the demo

```sh
cargo run --locked -- demos/crossing/0.txt
```

Press Enter to advance the text and enter `1` or `2` to choose a route. `--trace` also prints the background, visible images and audio requests. Use `--shift-jis` to load a Windows-31J script. The terminal program recognizes an XOR-encoded script by the `nscript.dat` filename.

## Compatibility

This first release covers basic script flow, dialogue and choices, common image commands, audio requests, and uncompressed NSA archive entries. The terminal program displays dialogue and choice transcripts. A graphical host supplies image decoding, font rendering, visual effects and audio playback. Save and load menus, compressed NSA entries, and broader command coverage remain planned.

Behavior is checked against ONScripter Yuri. The bundled Crossing script exercises both choice routes. The public NScripter demo *Utakata* (泡沫) exercises Windows-31J, a title screen with a multiline choice, and the opening dialogue. [Compatibility checks](docs/compatibility.md)

The Rust implementation uses the public command documentation and compares behavior with the reference executable. The reference engine and external demo are distributed by their authors.

## License

LGPL-2.1-only. See [LICENSE](LICENSE). The encoding dependency `encoding_rs` includes BSD-3-Clause encoding data and uses a choice of MIT or Apache-2.0 for the rest of its code. Its transitive dependency `cfg-if` offers the MIT or Apache-2.0 license. Preserve the applicable dependency notices when redistributing bundled copies.
