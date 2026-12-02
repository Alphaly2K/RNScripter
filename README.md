# RNScripter

RNScripter is an independent NScripter interpreter written in Rust and licensed under LGPL-2.1-only. The library exposes a platform independent VM. A host supplies assets, input, and time, and uses the VM's scene and audio events to present the game.

## Play on desktop

Install SDL2 development files (2.0.18 or newer) and `pkg-config`, then run the SDL2 host with a game directory.

```sh
cargo run --locked --features desktop --bin rnscripter-play -- demos/crossing
```

Use the mouse or arrow keys and Enter to select an option. Click or press Enter to advance. Escape and right click open the game menu when the script allows it. F5 and F9 open the save and load menus. F10 opens the script-defined menu bar when the game supplies one. Saves and unlocked progress use the platform's application data directory by default. `--save-dir DIRECTORY` selects a different directory.

The host looks for `0.utf`, `0.utf.txt`, `0.txt`, or `nscript.dat` and reads loose assets and plain NSA, SAR, and NS2 archives. Plain scripts may be split into numbered files in the game directory. Use `--font FONT` to supply a font with the game's character set. Use `--shift-jis`, `--utf8`, or `--latin1` to override the script encoding. Desktop sound supports WAV, Ogg Vorbis, and MP3. MIDI playback is available on macOS.

## Run a terminal trace

```sh
cargo run --locked -- --trace demos/crossing/0.txt
```

Press Enter to advance and enter `1` or `2` to choose a route. `--trace` prints scene changes and audio requests. The terminal host is intended for script debugging. It detects UTF-8, Shift-JIS, and legacy Latin-1 dialogue. Use `--shift-jis`, `--utf8`, or `--latin1` to override detection.

## Translation patches

Both hosts accept `--translation-patch PATH`. The patch is a UTF-8 file keyed by the original dialogue or choice text. Text without a matching entry is displayed as written. Clickable text links can be translated by matching their captions. For dialogue with ruby readings, match the base text without the reading. A line with an inline click wait (`@`) needs a separate entry for each side of the wait. Keep the original spacing in each key.

```sh
cargo run --locked --features desktop --bin rnscripter-play -- --translation-patch patch.json demos/crossing
```

A JSON object maps source strings to translations, for example `{"The lantern is lit.": "灯笼亮了。"}`. JSON arrays and `.jsonl` files use entries with `source` and either `translation` or `target`. A `.tsv` file uses one pair per line with a tab between the source and its translation. Lines starting with `#` are comments in TSV.

## Compatibility

Both routes of the bundled *Crossing* demo have been compared with ONScripter Yuri. The public NScripter demo *Utakata* (泡沫) exercises Windows-31J, compressed archives, scene effects, branching, and persistent progress through eleven endings. See the [compatibility checks](docs/compatibility.md) for the tested scope and remaining gaps.

## License

LGPL-2.1-only. See [LICENSE](LICENSE). Refer to the dependency licenses in `Cargo.lock`'s corresponding packages when distributing a build and preserve the applicable notices. Desktop builds include [Symphonia](https://github.com/pdeljanov/Symphonia) under MPL-2.0. When redistributing a desktop binary, preserve its notices and provide access to the corresponding Symphonia source for the versions in `Cargo.lock`. The external engine and sample used for compatibility checks are distributed by their authors.
