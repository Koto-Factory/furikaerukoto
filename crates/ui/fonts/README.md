# Fonts

Subsets of M PLUS Rounded 1c and Mochiy Pop One from
[google/fonts](https://github.com/google/fonts) (`ofl/mplusrounded1c`,
`ofl/mochiypopone`), SIL Open Font License 1.1 (`OFL.txt`). Compiled into
`furikaerukoto-ui` as Qt resources (ADR 0008).

Made with fontTools 4.69:

```bash
pyftsubset MPLUSRounded1c-Regular.ttf --layout-features='*' --drop-tables+=DSIG \
  --unicodes='U+0020-007E,U+00A0-017F,U+2000-206F,U+2190-21FF,U+2212,U+2022,U+25B6,U+3000-303F,U+3040-309F,U+30A0-30FF,U+FF01-FF5E' \
  --output-file=MPLUSRounded1c-Regular.ttf
```

Same for Medium, Bold, ExtraBold and `MochiyPopOne-Regular.ttf`. Glyphs outside
these ranges (kanji in clip names, for example) fall back to system fonts.
