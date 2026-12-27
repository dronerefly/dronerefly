# Fonts

Both fonts are under the SIL Open Font License 1.1, with no reserved font name; their licences are next to them.

| File | Font | Source |
|---|---|---|
| `Inter-Variable.ttf` | Inter, by The Inter Project Authors | `ofl/inter/Inter[opsz,wght].ttf` of github.com/google/fonts |
| `GeistMono-Variable.ttf` | Geist Mono, by The Geist Project Authors | `ofl/geistmono/GeistMono[wght].ttf` of github.com/google/fonts |

They are cut down for the size of the web build (877 KB and 172 KB before, 255 KB and 61 KB after): the optical size of Inter is fixed at 14, the weight kept from 400 to 600, and the characters limited to the Latin, Greek and Cyrillic alphabets (Vietnamese included), punctuation, currencies, arrows and a few symbols. With fonttools:

```sh
U='U+0020-007E,U+00A0-024F,U+0300-036F,U+0370-03FF,U+0400-052F,U+1E00-1EFF,U+2000-206F,U+20A0-20CF,U+2100-214F,U+2190-21FF,U+2212,U+2264-2265,U+2318'
fonttools varLib.instancer 'Inter[opsz,wght].ttf' opsz=14 wght=400:600 -o Inter-inst.ttf
pyftsubset Inter-inst.ttf --unicodes="$U" --layout-features='kern,liga,calt,tnum,case,ccmp,locl,mark,mkmk' --output-file=Inter-Variable.ttf
fonttools varLib.instancer 'GeistMono[wght].ttf' wght=400:600 -o GeistMono-inst.ttf
pyftsubset GeistMono-inst.ttf --unicodes="$U" --layout-features='kern' --output-file=GeistMono-Variable.ttf
```

Geist Mono's missing letters (most of Greek, some of Cyrillic) come from Inter. Natively, other characters fall back to egui's own fonts (emojis), then, with the `system-fonts` feature, to those of the system: Chinese, Japanese, Korean and others. The web builds have neither (egui's weigh 1.4 MB): there, Chinese, Japanese, Korean, Arabic, Hebrew and emojis have no font yet.
