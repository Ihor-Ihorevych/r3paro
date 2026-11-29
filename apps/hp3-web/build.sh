#!/usr/bin/env bash
# Builds the browser version: target/wasm32-unknown-emscripten/<profile>/hp3web.{js,wasm}. Needs the Emscripten SDK (EMSDK=<dir>, else
# ~/emsdk, or emcc already on PATH), rustup's wasm32-unknown-emscripten target, Ninja and CMake (SDL3 is built from source).
#   apps/hp3-web/build.sh [--release] [cargo options]
set -euo pipefail
cd "$(dirname "$0")/../.."
EM="${EMSDK:-$HOME/emsdk}"
if ! command -v emcc >/dev/null 2>&1 && ! command -v emcc.exe >/dev/null 2>&1; then
	export PATH="$EM/upstream/emscripten:$EM/upstream/bin:$PATH"
fi
case "$(uname -s)" in
MINGW* | MSYS* | CYGWIN*)
	# the Windows SDK has emcc.exe, no emcc.bat, which is the name rustc looks for
	LINKER="$(pwd -W)/apps/hp3-web/emcc-link.cmd" ;;
*) LINKER="$(pwd)/apps/hp3-web/emcc-link" ;;
esac
export CARGO_TARGET_WASM32_UNKNOWN_EMSCRIPTEN_LINKER="$LINKER"
export CMAKE_GENERATOR_wasm32_unknown_emscripten=Ninja CC_wasm32_unknown_emscripten=emcc CXX_wasm32_unknown_emscripten=em++ AR_wasm32_unknown_emscripten=emar
exec cargo build --target wasm32-unknown-emscripten -p hp3-web "$@"
