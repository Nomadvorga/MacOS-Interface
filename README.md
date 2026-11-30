# Beautiful Taskbar

A macOS-style Liquid Glass dock for Windows, written in Rust.

Windows' own compositor draws the glass and runs the animations, so the
program does no drawing of its own and sleeps whenever nothing changes.

## Get it

Open the latest run under **Actions**, download the `beautiful-taskbar`
artifact and start `beautiful-taskbar.exe`. To quit, right-click the dock or
its icon in the notification area.

## Build

```
cargo build --release
```

The logic that has no Windows code is tested with `cargo test` on any system.
