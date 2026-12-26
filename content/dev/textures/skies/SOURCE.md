# Sky images

Stand-in art for the example rooftop sky, made for this project. Repaint any of it.

Colour and glow (`_e`) images are sRGB. Normals (`_n`) follow the world convention: +Y down the image. `cloud_dither` is the tile that frays the clouds' soft edges: black cells go first. Every other image is an order map: gray says when a texel goes, black first; transparent is outside the effect.

No generator is kept. It filled the blackout's order maps window by window, which no shipped tool may do (`context/lib/resource_management.md` §4.9, Patent-avoidance rules).
