# Fonts embedded in the renderer

`Geist-Variable.ttf` is the same Geist variable font the UI ships (`packages/ui/src/fonts/`,
SIL Open Font License, see `OFL-LICENSE.txt`), decompressed from WOFF2 to TrueType because the
WebAssembly Skia's FreeType can't read WOFF2:

    uvx --from "fonttools[woff]" fonttools ttLib.woff2 decompress \
      -o crates/vangogh-render/fonts/Geist-Variable.ttf packages/ui/src/fonts/Geist-Variable.woff2
