# GPUI's renderers, with glass

GPUI draws with another graphics system on each kind of computer, and none of them can show what is behind a menu. So this folder has GPUI's three renderers with one addition: glass, which bends and softens what is behind it.

| Folder                | System  | Graphics         |
| --------------------- | ------- | ---------------- |
| `gpui_renderer_d3d11` | Windows | Direct3D 11      |
| `gpui_platform_apple` | macOS   | Metal            |
| `gpui_renderer_wgpu`  | Linux   | Vulkan or OpenGL |

They are version 0.3.0 from crates.io, made by Zed Industries under the Apache 2.0 license, which is in each folder. Every file that we changed says so at its top. `glass.rs` is ours, under the MIT license like the rest of this repository. All three use it.

## How it works

- **What is glass:** a quad whose color has a hue of 2 or more, which no real color has. The number also says how much tint it gets. So GPUI itself stays as it is, and everything that takes a color can be glass. `glass` in `crates/app/src/look.rs` makes such a color.
- **How it is drawn:** the renderer stops before the glass, copies the part of the window that is behind it, and draws the glass from this copy. Its shader takes 72 samples around each pixel, moves them near the edge as thick glass would, adds the tint and puts light on the rim.
- **Solid rectangles** are normally drawn before everything else. Those that come after a piece of glass wait for it, or it would show them.
- **Shadows** get a hole where their glass is, or they would make it dark.
- **Without glass** in a frame, everything is drawn as before.

`crates/app/src/glass_tests.rs` draws glass on each system and looks at the pixels.

## Update GPUI

These folders must have exactly the version of GPUI that GPUI Kit uses.

1. Save our changes: compare each folder with its crate of the old version from crates.io.
2. Replace the folders with the new version, without `Cargo.lock`, `Cargo.toml.orig` and `benches/`, and apply the changes again.
3. Run the tests on all three systems, and look at a menu on each.

If GPUI gets glass or a blur of its own, use that and remove this folder.
