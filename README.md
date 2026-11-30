# Beautiful Taskbar

A macOS-style Liquid Glass dock for Windows, written in Rust. It stands in
for the Windows taskbar.

- **Dock**: your pinned apps, the open apps with a dot under them, a Start
  tile and the Recycle Bin. Magnification that follows the pointer, name
  labels, the launch bounce, icons that slide in and out as apps open and
  close. Drag an icon to move it; it stays where you put it.
- **Window previews**: point at an app with several windows and a live
  picture of each appears above its icon. Click one to switch to it, or
  its × to close just that window.
- **Menu bar** along the top: the Windows mark with a system menu, the name
  of the app in front, the notification area's icons (OBS, Telegram,
  Discord and the like), the keyboard's language, a Control Centre button,
  a bell for the notifications and the clock.
- **Liquid Glass**: the blurred screen behind, lit along its edge like a
  thick pane, with a soft shadow under it. Light and dark follow Windows.
- Hides the Windows taskbar, keeps other windows off the dock and the menu
  bar, and steps aside for full-screen games and films.

Windows' own compositor draws the glass and runs every motion at the
screen's refresh rate. The program only tells it where the pointer is, and
sleeps whenever nothing changes: no redraw loop, and one wake-up a minute
for the clock.

## Get it

Open the latest run under **Actions**, download the `beautiful-taskbar`
artifact and start `beautiful-taskbar.exe`. Windows 10 (1903 or later) or
Windows 11.

## Use it

| | |
|---|---|
| Click an icon | Opens the app, or brings it to the front. A click on the app in front goes on to its next window, or puts its only window away. |
| Point at an icon | Its name; for an app with two or more windows, live previews of them. Click a preview to switch to that window, its × to close it. |
| Right-click an icon | Its windows, to pick one; New Window; Keep in Dock; Close. |
| Drag an icon | Moves it along the dock and keeps it there. |
| Right-click anywhere on the dock | Turn Hiding On, Turn Magnification On, Dock Settings…, Task Manager, Quit. |
| The Windows mark in the menu bar | About This PC, System Settings, Dock Settings, Task Manager, Lock Screen, Sign Out, Restart, Shut Down. |
| The app's name in the menu bar | Hide or quit the app in front. |
| An icon in the menu bar | Left, right and double clicks go to its program, as in the notification area. |
| The language (EN, RU, …) | A menu of the keyboard's languages, to switch the app in front to one. It also follows Win+Space and Alt+Shift. |
| The switches | Windows' quick settings. |
| The bell and the clock | Windows' notifications with the calendar. |

**Dock Settings** has sliders for Size, Magnification and Liquid Glass
(clear to tinted), and switches for hiding the dock, the launch bounce, the
dots under open apps, the window previews, the menu bar, the notification-area icons, hiding the
Windows taskbar and starting with Windows. Everything takes effect as you
move it.

Quitting puts the Windows taskbar back. So does `beautiful-taskbar.exe
--quit` from anywhere. If the dock is ever killed while the taskbar is
hidden, start it again and quit it, or restart Explorer.

`beautiful-taskbar.exe --software` paints the icons with the processor
instead of the graphics card, which keeps the graphics driver out of the
program's memory.

## Not there yet

- True refraction. Windows hands a program what is behind its window
  already blurred, and bending it like a lens would mean recording the
  screen all the time, which costs the graphics card. The glass is lit and
  shaded instead.
- Windows' own status icons (network, sound, battery) are not programs'
  icons and are not in the menu bar; the Control Centre button opens them.
- The front app's own menus (File, Edit, …) in the menu bar, the genie
  effect, the dock on the left or right edge, more than the main screen.
- A program running as administrator cannot be switched to or closed by the
  dock unless the dock runs as administrator too; Windows forbids it.
- A pinned shortcut that starts its app through a separate launcher program
  is not recognised as that app's windows, so the open app shows as a second
  icon. Drag that one where you want it and unpin the shortcut.

## Build

```
cargo build --release
```

`cargo test` checks the layout and magnification maths on any system. Each
build on GitHub also runs the dock on the build machine, points and clicks
at it, and keeps pictures of the screen as the `screenshots` artifact.
