# Beautiful Taskbar

A macOS-style Liquid Glass dock for Windows, written in Rust. It stands in
for the Windows taskbar.

- Your pinned apps, the open apps with a dot under them, a Start tile and
  the Recycle Bin.
- Magnification that follows the pointer, name labels, the launch bounce,
  icons that slide in and out as apps open and close.
- Hides the Windows taskbar, keeps other windows off the dock's strip of the
  screen, and steps aside for full-screen games and films.
- Follows Windows' light and dark look.

Windows' own compositor draws the glass and runs every motion at the
screen's refresh rate. The program only tells it where the pointer is, and
sleeps whenever nothing changes: no timers, no redraw loop.

## Get it

Open the latest run under **Actions**, download the `beautiful-taskbar`
artifact and start `beautiful-taskbar.exe`. Windows 10 (1903 or later) or
Windows 11.

## Use it

| | |
|---|---|
| Click an icon | Opens the app, or brings it to the front. A click on the app in front goes on to its next window, or puts its only window away. |
| Right-click an icon | Open, Keep in Dock, Close. |
| Right-click anywhere on the dock, or its icon in the notification area | Settings, below, and Quit. |

Settings:

- **Turn Hiding On**: the dock slides away until the pointer touches the
  bottom of the screen.
- **Magnification**: Off, Small, Medium, Large.
- **Size**: Small, Medium, Large.
- **Glass**: Clear, Regular, Tinted.
- **Hide the Windows Taskbar**: switch it off to get the taskbar back, for
  the clock and the notification area; the dock then sits above it.
- **Start with Windows**.

Quitting puts the Windows taskbar back. So does `beautiful-taskbar.exe
--quit` from anywhere. If the dock is ever killed while the taskbar is
hidden, start it again and quit it, or restart Explorer.

`beautiful-taskbar.exe --software` paints the icons with the processor
instead of the graphics card, which keeps the graphics driver out of the
program's memory.

## Not there yet

- Dragging icons to reorder them, and the genie effect when a window is
  put away.
- The dock on the left or right edge, and on more than the main screen.
- A pinned shortcut that starts its app through a separate launcher program
  is not recognised as that app's windows, so the open app shows as a second
  icon.

## Build

```
cargo build --release
```

`cargo test` checks the layout and magnification maths on any system. Each
build on GitHub also runs the dock on the build machine, points and clicks
at it, and keeps pictures of the screen as the `screenshots` artifact.
