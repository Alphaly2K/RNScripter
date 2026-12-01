# RNScripter roadmap

The first desktop milestone is complete. The Rust core exposes script state, rendering data, and audio requests, and the desktop host owns storage, presentation, and input. The bundled demo, the public *Utakata* sample, and the official button and `defsub` demos establish the current compatibility baseline. The official demos cover dialogue variables, button return values, custom commands, and indirect assignment. Scripts can use nested `for` loops, signed steps, and `break` with an optional target label. Save slots retain active loops and the remaining duration of timed waits.

- Sprite sheets support manual selection and timed changes. The engine preserves the selected cell and remaining delay when loading a save. Native macOS checks covered frame selection and cell bounds on the Metal and software renderers. Checking timed changes in a public game is still pending.
- Sprite buttons support cell selection, visibility changes, positioning, and sound through hover controls. Native macOS checks covered rendering and hit boundaries after sprite movement. Text sprites support a distinct color for each cell and use the rendered glyph bounds for hit testing. The official extended button demo verifies its three previews, returned button IDs, and nested menu order. The desktop host opens the script menu from F10 and supports common actions. Legacy font, text timing, CD audio, and volume actions await desktop implementations.
- Verify MIDI playback on additional platforms.
- Verify desktop builds and input on Linux and Windows.
