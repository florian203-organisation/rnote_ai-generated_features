# Rnote Surface

This personal, AI-assisted edition is based on [Rnote 0.14.2](https://github.com/flxzt/rnote/tree/8cac558fa73ee63d958cec05124ea2fdbd7d608d). It was developed for a Surface Pro 8 with a Slim Pen 2 on Linux. The source and license of the original project are included in this repository.

## Drawing tools

- Preserve the start of short pen strokes and remember the width of each pen preset.
- Change the color and width of selected strokes with the lasso.
- Draw and hold to recognize shapes or arrows. Keep the pen down to resize and rotate. Axis snapping is optional.
- Drag corners or endpoints with a finger or mouse. The pen tip can still draw at those points.
- Highlight text, lock a fading laser trail, resize the ruler with two fingers and reuse stickers.
- Choose the fixed-page layout with writable margins to annotate outside the page.

## Standalone Linux build

Use the Linux dependencies in [BUILDING.md](../BUILDING.md), Rust and Cargo, Python 3.11 or newer, and the LLD linker. The build uses the system Rnote schema and translations under `/usr/share`. Keep the native Rnote package installed for these files.

Run this command from the root of a fresh checkout of `surface`.

```bash
bash surface/build.sh
```

Save your work and close any running copy of Rnote Labortest before launching `./surface/out/Rnote-Labortest`. Copies of this edition share the same application ID. The script leaves the installed Rnote launcher in place.

Keep the executable name `Rnote-Labortest`. This edition stores stickers and tool preferences beside the executable. Back up that directory before removing a checkout. Git ignores `surface/out/`.

The `surface` branch preserves this working version. Test future upstream changes on a separate branch before merging them into `surface`. Keep AI-assisted changes in this fork.
