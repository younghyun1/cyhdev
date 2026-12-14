# Surface masks

[Poly Haven](https://polyhaven.com/license) publishes these textures under CC0. The tracer embeds the luminance of each 1K diffuse JPEG in one channel of [surfaces.rgba](surfaces.rgba). The masks control the material colours in linear space and require no runtime downloads.

| Channel | Asset | Source JPEG MD5 |
| --- | --- | --- |
| R | [Marble 01](https://polyhaven.com/a/marble_01) | `04325ced5018eb8a2e598a4ef69cb176` |
| G | [Rosewood Veneer1](https://polyhaven.com/a/rosewood_veneer1) | `dc521e4adac8d21b4439bb920fbe0682` |
| B | [Green Metal Rust](https://polyhaven.com/a/green_metal_rust) | `f69d8c507961f0629019652162090917` |
| A | [Marble Rock 01](https://polyhaven.com/a/marble_rock_01) | `3ae8062d6c46f875dec8191084cc4d88` |

To reproduce a channel, fetch the URL at `.Diffuse["1k"].jpg.url` in `https://api.polyhaven.com/files/{asset_id}`, then use `magick source.jpg -resize 256x256 -colorspace Gray -contrast-stretch 1%x1% -depth 8 gray:channel.raw`. Interleave the four channels in RGBA order per pixel, row-major. The packed SHA-256 is `5a0227729e1c8140ca21d2ea9de1bc73a5aa8c8e6ab1db53a3f2d08e351d068b`.

The gold, copper, silver and brass colours use [Filament’s metal swatches](https://google.github.io/filament/main/materials.html) converted from hexadecimal sRGB to linear RGB. The interference and mineral patterns are procedural. Sources checked December 14, 2026.
