AllroundFileViewer – Hinweise zu Komponenten Dritter
================================================

AllroundFileViewer enthält bzw. nutzt folgende Komponenten. Die vollständigen
Lizenztexte folgen unten.

* PDFium (https://pdfium.googlesource.com/pdfium/), BSD-3-Clause, Teile Apache-2.0.
  Binärpaket von https://github.com/bblanchon/pdfium-binaries (MIT).
  Darin enthalten: FreeType, libjpeg-turbo, OpenJPEG, libpng, zlib, Little CMS,
  HarfBuzz, ICU, Abseil, Highway, fast_float, simdutf, Dragonbox, LLVM libc, AGG.
  Portions of this software are copyright © The FreeType Project
  (www.freetype.org). All rights reserved.
* windows-rs (https://github.com/microsoft/windows-rs), MIT OR Apache-2.0,
  Copyright (c) Microsoft Corporation.
* jxl-oxide (https://github.com/tirr-c/jxl-oxide), MIT OR Apache-2.0.
* resvg, usvg, tiny-skia, fontdb, rustybuzz, ttf-parser
  (https://github.com/linebender/resvg), Apache-2.0 OR MIT; tiny-skia BSD-3-Clause.
  Für eingebettete Rasterbilder in SVG: gif mit weezl (MIT OR Apache-2.0),
  image-webp (MIT OR Apache-2.0), zune-jpeg (MIT OR Apache-2.0 OR Zlib).
* syntect (https://github.com/trishume/syntect), MIT, mit fancy-regex (MIT).
  Die mitgelieferten Syntax-Definitionen und Farbschemata stammen aus dem
  Sublime-Text-Paketbestand und stehen unter ihren jeweiligen Lizenzen
  (überwiegend MIT bzw. BSD).
* pulldown-cmark (https://github.com/pulldown-cmark/pulldown-cmark), MIT.
* zip (https://github.com/zip-rs/zip2), MIT, mit flate2 und zlib-rs
  (MIT OR Apache-2.0 bzw. Zlib).
* qrcodegen (https://github.com/nayuki/QR-Code-generator), MIT.
* quick-xml (https://github.com/tafia/quick-xml), MIT.

Die vollständigen Lizenztexte aller Rust-Abhängigkeiten werden beim Release
aus `Cargo.lock` erzeugt und als THIRD-PARTY-NOTICES.txt beigelegt.
