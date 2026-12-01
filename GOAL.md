# RNScripter roadmap

The first desktop milestone is complete. The Rust core exposes script state, rendering data, and audio requests, and the desktop host owns storage, presentation, and input. The bundled demo and the public *Utakata* sample establish the current compatibility baseline. Scripts can use nested `for` loops, signed steps, and `break` with an optional target label. Save slots retain active loops and the remaining duration of timed waits.

- Expand the verified command set with public samples that cover sprite animation, sprite-based interfaces, and text presentation.
- Verify MIDI playback on additional platforms.
- Verify desktop builds and input on Linux and Windows.
