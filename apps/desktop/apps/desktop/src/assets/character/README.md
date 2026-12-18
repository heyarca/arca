# Arca character

Cut out of `CORE/assets/arca-character-orange-1024.png` (the current matte orange character on black) by `cutout.py`:

- `arca-character.png`: the character as drawn, 512px, transparent. Rendered for the default colour.
- `arca-character-body.png`: the same body with the `>|` face painted over in the surrounding orange; the recolour filter runs on this layer.
- `arca-character-face.png`: the white face alone, laid over a recoloured body so the face is never tinted.

The edge alpha is recovered against the black background (unpremultiplied), so there is no black fringe on light backgrounds.
Run: `python3 cutout.py <arca-character-orange-1024.png>` (numpy, scipy, Pillow); it writes the three PNGs into the current directory.
