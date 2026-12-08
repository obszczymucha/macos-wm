# macos-wm

Configurable keyboard shortcuts for focusing and moving windows between a top
and a bottom display on macOS, plus key remaps.

## Running

```bash
cargo run --release
```

macOS requires Accessibility permission: grant it in System Settings > Privacy
& Security > Accessibility, then relaunch. Pass `--debug` for log output
(`cargo run --release -- --debug`).

## Configuration

Copy the example config, edit it and restart macos-wm:

```bash
mkdir -p ~/.config/macos-wm
cp -n docs/config.example.yaml ~/.config/macos-wm/config.yaml
```

See [docs/config.example.yaml](docs/config.example.yaml) for the available
options.
