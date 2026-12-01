# Compatibility checks

The command contract is described in the [*NScripter API reference](https://github.com/insani-org/nscripter-api-doc). The reference run uses [ONScripter Yuri v0.7.7beta](https://github.com/YuriSizuku/OnscripterYuri/releases/tag/v0.7.7beta) on macOS ARM64.

Run the two routes in the bundled Crossing script. The reference engine opens the script with `--root demos/crossing --enc:utf8 --font /path/to/font.ttf`. In RNScripter, the two inputs are reproducible with the terminal host.

```sh
printf '\n1\n\n\n' | cargo run --locked -- --trace demos/crossing/0.txt
printf '\n2\n\n\n' | cargo run --locked -- --trace demos/crossing/0.txt
```

Both engines show an arrival page followed by the route menu. The ferry route switches to `#1c5349` and the shore route switches to `#764729`. Each shows its own dialogue, advances to the common ending, and finishes. `cargo test --locked` tests both routes with the core API.

Download *Utakata* (泡沫) from the [NScripter author's archive](https://nscripter.com/archive/). The tested ZIP has SHA-256 `39a0771ec895ed427461f211c758afe56e6ac44629ea8cf8dbf423a7859414bc`. Point the desktop host at the extracted game directory. Yuri uses the same directory with a Japanese font and `--enc:sjis`.

```sh
cargo run --locked --features desktop --bin rnscripter-play -- --shift-jis /path/to/utakata
```

Choose `始めから` to reach the first train dialogue. The macOS desktop verification covered the title and opening, script right click menu, save and quit, and reopening the same save from `続きから`. The first dialogue frame matched before and after restarting. The desktop host rendered intermediate transition frames and preserved global progress across restarting separately from the save slots. WAV and macOS MIDI playback were checked with audio samples, including looping MIDI.

The core was exercised with an advancing test clock and choice inputs. It reached all eleven ending flags in unlock order and returned to the title. The NSA decoder was checked against all 21 entries extracted by `nsadec` from the sample's archive. The public sample is a separate manual check. Normal `cargo test --locked` runs with only repository fixtures.

The official button demo returns the chosen button number to the script and displays it in dialogue. The terminal host verified buttons 1, 3, and 5, an outside click, and a right click. Each result uses Shift-JIS full-width digits, and advancing resets the demo for another choice. Run `cargo run --locked -- --shift-jis /path/to/0.txt` on the button demo bundled in the [official NScripter documentation archive](https://nscripter.com/nscrdoc.zip).

The `defsub` sample in the same archive was run through both the left and right click branches. The terminal trace verified that the custom commands returned the click result through an indirect variable, selected the standing portrait, and queued background music.

The official extended button demo in the same archive was run with the macOS Metal renderer. It opens three text buttons and changes the caption and image cell under the pointer. The check covered all three previews, the selected button value, the final dialogue, and the order of the supported script menu entries. F10 opens the script menu in the SDL desktop host.

The official horizontal AVG demo was exercised through all three custom choices in the terminal host. The check verified dialogue callbacks, script-positioned choice buttons, and the matching outcome for each choice. Separate macOS Metal checks covered text and portrait layer ordering and the script's menu colors.

Desktop audio was verified on macOS with generated Ogg Vorbis, MP3, and WAV tones played by a regular script. The check covered loose files and an MP3 stored in an NSA archive, continuous BGM and sound loops, one-shot playback, and stopping both types of channels. After restarting and selecting the saved slot, both looping tracks resumed from the beginning. The one-shot sound stayed silent. The script also exercised `mp3`, `mp3loop`, and `mp3stop`.

The supported subset includes basic variables and control flow, dialogue, choices, atlas and sprite buttons, backgrounds, and sprites with movement, affine transforms, timed cells, and text images, scene transitions and shake, system menus, save slots, global variables, and uncompressed, SPB, and LZSS entries in NSA. RNScripter uses its own save format. Animated standing portraits, advanced text commands, and MIDI outside macOS remain compatibility gaps. Timing and pixel accuracy across the full NScripter effect set have yet to be compared with the reference.

The official vertical AVG demo also completes all three routes in the terminal host. A separate macOS Metal check compared the ruby and base glyph positions in both writing directions. An automated test covers ruby configuration and visible annotations after restoring a save.

The official basic text button demo shows the expected message for each link and allows the script to continue after dismissal. A macOS Metal check covered the rendered link colors and the hit areas of both links.

The official advanced text button demo completes both pages. The native macOS Metal check verified that a hovered link shows its own tooltip, long tips wrap, and leaving the link hides the sprite.
