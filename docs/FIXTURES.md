# Fixture profiles

## Cineo Quantum Studio

Eos CSV and station import add modes to any profile named `Cineo Quantum Studio`. The imported mode keeps its id (`std` or `eos`).

| Mode id | Personality | Slots |
|---|---|---|
| hsik, hsik16 | 1, 2 | intensity, cct, hue, sat |
| rgbk, rgbk16 | 3, 4 | red, green, blue, cct |
| hsikg, hsikg16 | 5, 6 | hsik + tint (+/-G) |
| rgbkg16 | 8 | rgbk + tint |
| dim, dim16 | 9, 10 | intensity |
| dimcct, dimcct16 | 11, 12 | intensity, cct |

Personality 7 (RGBK +/-G 8-bit) is the imported mode. 13 is local control; no DMX.

Source: Quantum II user guide 1.1, appendix B (slot counts only). Studio assumed to match.

UNVERIFIED: slot order in every mode except RGBK +/-G 8-bit. 16-bit modes assume coarse/fine pairs (ch 1-2, 3-4, ...). Check against the Studio personality chart or on a fixture.
