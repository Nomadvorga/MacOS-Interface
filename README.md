# MacOS Interface

The macOS interface for Windows, written in Rust: a Liquid Glass dock in
place of the taskbar, a menu bar along the top with the menus of the app in
front, Launchpad, Mission Control, and windows that open, go into the dock
and fill the screen the way they do on a Mac. It is built in parts; this
page says what is there so far.

- **Launchpad**: every app of the Start menu on a pane of glass. Type to
  search and press Return to open what was found; the arrows, the wheel
  and the mouse work too.
- **Mission Control**: every open window flies apart and gets smaller, so
  that all of them can be seen at once over the desktop. Click one to
  bring it to the front, or the desktop's name to put them all away.

- **Windows that move**: a new window grows out of its own middle. A
  window you minimize pours into its icon in the dock like a genie, and
  pours back out when you click the icon; click while it is still on its
  way and it turns round where it is. A window you maximize, or put back to
  its size, glides from one frame to the other. Every program's windows do
  this, with their own buttons and keys; nothing is installed into them.
- **Dock**: your pinned apps, the open apps with a dot under them, a Start
  tile, Launchpad and the Recycle Bin. Magnification that follows the pointer, name
  labels, the launch bounce, icons that slide in and out as apps open and
  close. Drag an icon to move it; it stays where you put it.
- **Window previews**: point at an app with several windows and a live
  picture of each appears above its icon. Click one to switch to it, or
  its × to close just that window.
- **Menu bar** along the top: the Windows mark with a system menu, the name
  of the app in front and its menus, the notification area's icons (OBS, Telegram,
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

A moving window is Windows' own live picture of it, the kind the taskbar
shows in its previews, cut into strips for the genie and placed anew for
each frame of the screen, whatever its rate, for the half second a motion
lasts at most. The window itself is see-through meanwhile. Windows that
cover the whole screen, such as games and films, are never touched.

## Get it

Open the latest run under **Actions**, download the `macos-interface`
artifact and start `macos-interface.exe`. Windows 10 (1903 or later) or
Windows 11.

## Use it

| | |
|---|---|
| A window's minimize button | The window pours into its icon in the dock. So does a click on the icon of the app in front. |
| A window's maximize button, or a double click on its title | The window glides to its new size, and back. |
| Click an icon | Opens the app, or brings it to the front. A click on the app in front goes on to its next window, or puts its only window away. |
| Point at an icon | Its name; for an app with two or more windows, live previews of them. Click a preview to switch to that window, its × to close it. |
| Right-click an icon | Its windows, to pick one; New Window; Keep in Dock; Close. |
| Drag an icon | Moves it along the dock and keeps it there. |
| Right-click anywhere on the dock | Turn Hiding On, Turn Magnification On, Dock Settings…, Mission Control, Task Manager, Quit. |
| The Launchpad icon, or Alt+Space | Launchpad. Type a name and press Return; Escape clears the search, then closes it, and so does a click elsewhere. |
| Ctrl+Win+Up | Mission Control. Click a window, or choose one with the arrows and Return; Escape or a click beside the windows goes back. A click on **Desktop** at the top puts every window away. |
| The Windows mark in the menu bar | About This PC, System Settings, Dock Settings, Mission Control, Task Manager, Lock Screen, Sign Out, Restart, Shut Down. |
| The app's name in the menu bar | Hide or quit the app in front. |
| The menus after it | The app's own menus (File, Edit, …) if its window has a menu bar; they do what they do in the window. Other apps get File, Edit and View, which press the usual keys for them (Ctrl+N, Ctrl+Z, Ctrl+C, F11, …). **Window** is always there: Minimize, Zoom, the app's windows and Mission Control. |
| An icon in the menu bar | Left, right and double clicks go to its program, as in the notification area. |
| The language (EN, RU, …) | A menu of the keyboard's languages, to switch the app in front to one. It also follows Win+Space and Alt+Shift. |
| The switches | Windows' quick settings. |
| The bell and the clock | Windows' notifications with the calendar. |

**Dock Settings** has sliders for Size, Magnification and Liquid Glass
(clear to tinted), and switches for hiding the dock, the launch bounce, the
dots under open apps, the window previews, the windows' motions, the genie
(off, a minimized window shrinks into its icon as a whole, which macOS
calls the scale effect), the menu bar, the notification-area icons, hiding
the Windows taskbar and starting with Windows. Everything takes effect as
you move it.

Quitting puts the Windows taskbar back. So does `macos-interface.exe
--quit` from anywhere. If the dock is ever killed while the taskbar is
hidden, start it again and quit it, or restart Explorer.

`macos-interface.exe --launchpad` and `macos-interface.exe
--mission-control` open those from anywhere, for a mouse button or a
touchpad gesture of your own. If another program should have Alt+Space and
Ctrl+Win+Up, set `Keys` to 0 (a DWORD) under
`HKEY_CURRENT_USER\Software\MacOSInterface` and start the dock again.

`macos-interface.exe --software` paints the icons with the processor
instead of the graphics card, which keeps the graphics driver out of the
program's memory.

## Not there yet

- The three round buttons at the left of every window's title and the rest
  of the Mac's look. They come part by part.
- Mission Control shows the windows of the main screen that are not in the
  dock, and no other desktops along its top.
- Apps that draw their menus themselves, as Office and most browsers do,
  have no menu bar Windows knows of, so they get the menus every app gets.
  Pictures in an app's own menus are left out.
- A window brought back by something other than the dock, such as Alt+Tab,
  appears the Windows way. So does a window that closes.
- Windows glide to their new size only while Windows' own "Animate windows
  when minimizing and maximizing" is on, as it is unless you switched it
  off: its animation is what hides the jump to the new size.
- While it moves, a window's picture has square corners and no shadow, and
  an app that takes long to answer can hold its window's motion up.

- True refraction. Windows hands a program what is behind its window
  already blurred, and bending it like a lens would mean recording the
  screen all the time, which costs the graphics card. The glass is lit and
  shaded instead.
- Windows' own status icons (network, sound, battery) are not programs'
  icons and are not in the menu bar; the Control Centre button opens them.
- The dock on the left or right edge, more than the main screen.
- A program running as administrator cannot be switched to or closed by the
  dock unless the dock runs as administrator too; Windows forbids it.
- A pinned shortcut that starts its app through a separate launcher program
  is not recognised as that app's windows, so the open app shows as a second
  icon. Drag that one where you want it and unpin the shortcut.

## Build

```
cargo build --release
```

`cargo test` checks the layout, the magnification, Launchpad's search, how
Mission Control sets windows out and the paths of moving windows on any
system. Each build on GitHub also runs the program on the
build machine, points and clicks at it, moves windows in slow motion, and
keeps pictures of the screen as the `screenshots` artifact.
