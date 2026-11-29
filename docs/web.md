# Browser build

The game runs in a browser as WebAssembly (Emscripten, `wasm32-unknown-emscripten`). The page that hosts it, loads the player's game folder or zip and
draws the touch controls is in the Flipendo repository (`flipendo-droid/web/`, documented in its `docs/web.md`); this crate builds the engine half.

```
apps/hp3-web/build.sh --release     # target/wasm32-unknown-emscripten/release/hp3web.{js,wasm}
```

Needs the Emscripten SDK (`EMSDK=<dir>`, default `~/emsdk`, or `emcc` on PATH; 7.0.1 was used), `rustup target add wasm32-unknown-emscripten`, CMake and Ninja.
SDL3 is built from the `sdl3-src` crate's source (cc-rs and cmake are pointed at `emcc`/`em++`/`emar` by the script). Link flags are in `.cargo/config.toml`;
the linker is `apps/hp3-web/emcc-link` because `hp3` is also a cdylib for Android, which cannot be linked as an Emscripten side module.

What is different on the web (`cfg(target_os = "emscripten")`):

| Area | Desktop | Browser |
|---|---|---|
| Allocator | mimalloc | system |
| Window handle for wgpu | SDL's raw-window-handle | a fixed web handle (the GL backend draws on the page's canvas) |
| Presenter | thread | inline in `show` (wgpu is not `Send` on wasm32) |
| Audio decode | thread | one job per frame |
| Baked AO | on | off by default (and single-threaded if switched on) |
| Waiting / frame limit | sleep + spin | `emscripten_sleep` (JSPI); the browser draws and handles input in between |
| Mouse look | SDL relative mode | the page's pointer lock; `flipendo_raw_mouse(dx, dy)` pushes the motion into SDL's queue |
| Frame limit at run time | F10 | `flipendo_set_fps_limit(fps)` |
| Environment variables | process env | `/hp3.env`, written by the page, read first thing in `desktop_main` |
| Surface format | sRGB | no sRGB format on WebGL: frames render sRGB, the presenter's last pass encodes |
| Fonts | system fonts | `/fonts/NotoSans-Regular.ttf` from the page |

`flipendo_raw_mouse` and `flipendo_set_fps_limit` live in `apps/hp3-web/src/main.rs`; the page calls them as `Module._flipendo_raw_mouse` / `Module.ccall`.
The wasm still names wasm-bindgen imports (web-sys code that wgpu's browser backends carry and Emscripten never calls); the page stubs them when it
instantiates the module.

Seen working (Chrome/Edge, desktop GPU): menus, new game, the intro cutscene, walking in the first level with touch controls, sound, ~80-240 fps.
Not tried: Quidditch, other levels, phones (the game folder is about 800 MB in memory), Firefox/Safari.
