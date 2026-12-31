# Parts of others that we changed

## GPUI's renderers, with glass

GPUI draws with another graphics system on each kind of computer, and none of them can show what is behind a menu. So this folder has GPUI's three renderers with one addition: glass, which bends and softens what is behind it.

| Folder                | System  | Graphics         |
| --------------------- | ------- | ---------------- |
| `gpui_renderer_d3d11` | Windows | Direct3D 11      |
| `gpui_platform_apple` | macOS   | Metal            |
| `gpui_renderer_wgpu`  | Linux   | Vulkan or OpenGL |

They are version 0.3.0 from crates.io, made by Zed Industries under the Apache 2.0 license, which is in each folder. Every file that we changed says so at its top. `glass.rs` is ours, under the MIT license like the rest of this repository. All three use it.

### How it works

- **What is glass:** a quad whose color has a hue of 2 or more, which no real color has. The number also says how much tint it gets. So GPUI itself stays as it is, and everything that takes a color can be glass. `glass` in `crates/app/src/look.rs` makes such a color.
- **How it is drawn:** the renderer stops before the glass, copies the part of the window that is behind it, and draws the glass from this copy. Its shader takes 72 samples around each pixel, moves them near the edge as thick glass would, adds the tint and puts light on the rim.
- **Solid rectangles** are normally drawn before everything else. Those that come after a piece of glass wait for it, or it would show them.
- **Shadows** get a hole where their glass is, or they would make it dark.
- **Without glass** in a frame, everything is drawn as before.

### One more change

`cosmic_text_system.rs` in `gpui_renderer_wgpu` puts the parts of an Arabic word in order when they have several fonts, such as a bold word with a full stop after it. A test in `crates/app/src/sides.rs` looks at it.

`crates/app/src/glass_tests.rs` draws glass on each system and looks at the pixels.

### Update GPUI

These folders must have exactly the version of GPUI that GPUI Kit uses.

1. Save our changes: compare each folder with its crate of the old version from crates.io.
2. Replace the folders with the new version, without `Cargo.lock`, `Cargo.toml.orig` and `benches/`, and apply the changes again.
3. Run the tests on all three systems, and look at a menu on each.

If GPUI gets glass or a blur of its own, use that and remove this folder.

## GPUI Component, with movement

`gpui-component` has the menus, dialogs, lists and fields of the window. It is version 1.1.0 from crates.io, made by Longbridge under the Apache 2.0 license, which is in the folder. GPUI Kit uses it, and `Cargo.toml` at the top puts our copy in its place. These changes can't be made from outside:

| Where                                                  | What it does                                                                                                                                                   |
| ------------------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `theme/motion.rs`, `root.rs`                           | Lets the app choose how long movements take. Without movement, everything is there at once.                                                                    |
| `menu/`, `popover.rs`, `tooltip.rs`, `notification.rs` | Opens and closes them softly, and moves the mark from one line of a menu to the next. Screen readers say each notification and know the chosen line of a menu. |
| `input/popovers/completion_menu.rs`, `list/`           | Separates the names of the project from the others with a thin line. `OWN` marks them. Screen readers say which name is chosen.                                |
| `setting/page.rs`                                      | Names every setting, so that Search everything can offer and show it.                                                                                          |
| `setting/settings.rs`, `sidebar/menu.rs`               | Gives the list of pages a name for screen readers.                                                                                                             |
| `reveal.rs`, `setting/item.rs`                         | Scrolls to what gets the keyboard, because GPUI leaves it out of view.                                                                                         |
| `input/popovers/diagnostic_popover.rs`                 | Gives the text of a mistake the glass of every other pop-up.                                                                                                   |
| `text/compat.rs`                                       | Lets the app look at each Markdown text before it is read, to limit how deep it goes.                                                                          |
| `locales/ui.yml`                                       | Has its texts in German too, and those that Italian and others lacked.                                                                                         |

Every file that we changed says so at its top. To update it, do the same as for GPUI above, and look at menus, suggestions and a mistake in the code afterwards.

## GPUI Base, with text from other people

`gpui-base` has the editor itself. It is version 1.1.0 from crates.io, made by Longbridge under the Apache 2.0 license, which is in the folder. When several people write in one file, the text of the others must come in without moving the cursor away or getting into Undo, which only the editor itself can do:

| Where                        | What it does                                                                                             |
| ---------------------------- | -------------------------------------------------------------------------------------------------------- |
| `input/base/others.rs`       | Ours, under the MIT license. Moves the steps of Undo and Redo around changes that someone else made.     |
| `input/base/state.rs`        | `apply_from_others` puts such changes in the text, also while it can only be read, and keeps its colors. |
| `input/base/undo_manager.rs` | Lets `others.rs` change its steps, and adds nothing for the changes of others.                           |

Cargo doesn't run the tests of a crate that isn't a part of this repository. Copy the folder elsewhere, with the `Cargo.lock` of the crate from crates.io and any `README.md` in the folder two levels above it, and run `cargo test --lib --features test-support others` there. To update it, do the same as for GPUI above.
