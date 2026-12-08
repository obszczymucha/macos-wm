# macos-wm

Configurable keyboard shortcuts for focusing and moving windows between a top and
a bottom display on macOS, plus key remaps.

## Running

```bash
cargo run --release
```

macOS requires Accessibility permission: grant it in System Settings > Privacy &
Security > Accessibility, then relaunch. Pass `--debug` for log output
(`cargo run --release -- --debug`).

## Configuration

Hotkeys and remaps both come from `~/.config/macos-wm/config.yaml`. Without that
file, macos-wm does nothing.

1. From the repository root, copy the example config:

   ```bash
   mkdir -p ~/.config/macos-wm
   cp -n docs/config.example.yaml ~/.config/macos-wm/config.yaml
   ```

2. Edit it. [docs/config.example.yaml](docs/config.example.yaml) lists every key
   name.
3. Restart macos-wm. The config is only read at startup, and if it is invalid,
   macos-wm prints the problem and exits.

Key names refer to physical positions on a US keyboard, whatever layout is active.

### Hotkeys

```yaml
hotkeys:
  cmd+k: focus-top
  cmd+j: focus-bottom
  cmd+shift+k: move-top
  cmd+shift+j: move-bottom
```

| Action         | What it does                          |
|----------------|---------------------------------------|
| `focus-top`    | Focus the top display                 |
| `focus-bottom` | Focus the bottom display              |
| `move-top`     | Move the window to the top display    |
| `move-bottom`  | Move the window to the bottom display |

- Modifiers are `cmd`, `ctrl`, `option` and `shift`, in any order. At least one of
  `cmd`, `ctrl` or `option` is required.
- Modifiers must match exactly: `cmd+k` doesn't fire on Cmd+Ctrl+K.

### Remaps

```yaml
remaps:
  option+h: left
  option+j: down
  option+k: up
  option+l: right
```

- `option+h: left` means pressing Option+H acts like pressing the left arrow.
- Remaps must be Option plus one key, and can only become `left`, `right`, `up` or
  `down`.
- Shift is kept: Option+Shift+H becomes Shift+Left, which extends a selection.
- Remaps don't apply while Cmd or Ctrl is held.
