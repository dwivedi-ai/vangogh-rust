// Setjmp/longjmp shim for the prebuilt WebAssembly Skia (see build.rs).
//
// rust-skia's prebuilt wasm Skia bundles FreeType and libpng compiled with Emscripten's
// JavaScript-based setjmp/longjmp, which imports `invoke_*` trampolines and `emscripten_longjmp`.
// Rust's emscripten target uses native wasm exceptions, and Emscripten refuses to mix the two.
// Defining the trampolines here keeps them inside the module: calls go straight through, so
// setjmp works and returns normally. A longjmp — only taken on FreeType/libpng *error* paths
// (corrupt fonts or images; the engine loads its own embedded font and decodes no images) —
// aborts. The real fix is a from-source Skia build with -sSUPPORT_LONGJMP=wasm (TODO P0.8).

#include <stdint.h>
#include <stdlib.h>

int __THREW__ = 0;
int __threwValue = 0;

void emscripten_longjmp(uintptr_t env, int value) {
  (void)env;
  (void)value;
  abort();
}

int invoke_ii(int fp, int a0) { return ((int (*)(int))(uintptr_t)fp)(a0); }
int invoke_iii(int fp, int a0, int a1) { return ((int (*)(int, int))(uintptr_t)fp)(a0, a1); }
int invoke_iiii(int fp, int a0, int a1, int a2) { return ((int (*)(int, int, int))(uintptr_t)fp)(a0, a1, a2); }
int invoke_iiiii(int fp, int a0, int a1, int a2, int a3) { return ((int (*)(int, int, int, int))(uintptr_t)fp)(a0, a1, a2, a3); }
int invoke_iiiiiii(int fp, int a0, int a1, int a2, int a3, int a4, int a5) { return ((int (*)(int, int, int, int, int, int))(uintptr_t)fp)(a0, a1, a2, a3, a4, a5); }
int invoke_iiiiiiii(int fp, int a0, int a1, int a2, int a3, int a4, int a5, int a6) { return ((int (*)(int, int, int, int, int, int, int))(uintptr_t)fp)(a0, a1, a2, a3, a4, a5, a6); }
int invoke_iiiiiiiiii(int fp, int a0, int a1, int a2, int a3, int a4, int a5, int a6, int a7, int a8) { return ((int (*)(int, int, int, int, int, int, int, int, int))(uintptr_t)fp)(a0, a1, a2, a3, a4, a5, a6, a7, a8); }
void invoke_v(int fp) { ((void (*)(void))(uintptr_t)fp)(); }
void invoke_vi(int fp, int a0) { ((void (*)(int))(uintptr_t)fp)(a0); }
void invoke_vii(int fp, int a0, int a1) { ((void (*)(int, int))(uintptr_t)fp)(a0, a1); }
void invoke_viii(int fp, int a0, int a1, int a2) { ((void (*)(int, int, int))(uintptr_t)fp)(a0, a1, a2); }
void invoke_viiii(int fp, int a0, int a1, int a2, int a3) { ((void (*)(int, int, int, int))(uintptr_t)fp)(a0, a1, a2, a3); }
void invoke_viiiii(int fp, int a0, int a1, int a2, int a3, int a4) { ((void (*)(int, int, int, int, int))(uintptr_t)fp)(a0, a1, a2, a3, a4); }
void invoke_viiiiii(int fp, int a0, int a1, int a2, int a3, int a4, int a5) { ((void (*)(int, int, int, int, int, int))(uintptr_t)fp)(a0, a1, a2, a3, a4, a5); }
void invoke_viiiiiiiii(int fp, int a0, int a1, int a2, int a3, int a4, int a5, int a6, int a7, int a8) { ((void (*)(int, int, int, int, int, int, int, int, int))(uintptr_t)fp)(a0, a1, a2, a3, a4, a5, a6, a7, a8); }
