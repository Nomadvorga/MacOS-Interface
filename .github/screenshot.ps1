# Runs the dock on this machine the way a person would use it: over a
# colourful window with an app open, pointing at it, clicking, opening its
# menu, then again with other settings. Saves pictures of the screen in
# shots\ and fails if the dock quit, hung or left a note about an error.
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -Namespace Native -Name Win -MemberDefinition @'
[DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint dx, uint dy, uint data, UIntPtr extra);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindow(string kind, string title);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string kind, string title);
[DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
[DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
[DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowText(IntPtr window, System.Text.StringBuilder text, int size);
[DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr window, ref System.Drawing.Point point);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr GetProp(IntPtr window, string name);
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out System.Drawing.Rectangle box);
[DllImport("user32.dll")] public static extern IntPtr GetKeyboardLayout(uint thread);
[DllImport("user32.dll")] public static extern int GetKeyboardLayoutList(int count, IntPtr list);
[DllImport("user32.dll")] public static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
[DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr window, IntPtr after, int x, int y, int cx, int cy, uint flags);
[StructLayout(LayoutKind.Sequential)] public struct Animation { public uint size; public int on; }
[DllImport("user32.dll")] public static extern bool SystemParametersInfo(uint action, uint size, ref Animation data, uint flags);
[DllImport("user32.dll")] public static extern bool PostMessage(IntPtr window, uint message, IntPtr wparam, IntPtr lparam);
[DllImport("user32.dll")] public static extern IntPtr GetWindowLongPtr(IntPtr window, int index);
[DllImport("user32.dll")] public static extern bool IsIconic(IntPtr window);
[DllImport("user32.dll")] public static extern bool IsZoomed(IntPtr window);
[DllImport("user32.dll", CharSet = CharSet.Unicode, EntryPoint = "SystemParametersInfoW")] public static extern bool SetWallpaper(uint action, uint size, string path, uint flags);
'@
$program = 'target\release\macos-interface.exe'
$notes = 'target\release\macos-interface-error.txt'
$choices = 'HKCU:\Software\MacOSInterface'
$theme = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize'
$screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
$middle = [int]($screen.Width / 2)
$script:failed = $false
New-Item -ItemType Directory -Force shots | Out-Null
Write-Output "Windows $([Environment]::OSVersion.Version), screen $($screen.Width) x $($screen.Height), graphics: $((Get-CimInstance Win32_VideoController).Name -join ', ')"

function Wait($seconds) {
    for ($wait = 0; $wait -lt $seconds * 10; $wait++) {
        Start-Sleep -Milliseconds 100
        [System.Windows.Forms.Application]::DoEvents()
    }
}
function Shot($name) {
    $shot = New-Object System.Drawing.Bitmap $screen.Width, $screen.Height
    [System.Drawing.Graphics]::FromImage($shot).CopyFromScreen($screen.Location, [System.Drawing.Point]::Empty, $screen.Size)
    $shot.Save("shots\$name.png")
}
function Point($x, $y) {
    [System.Windows.Forms.Cursor]::Position = New-Object System.Drawing.Point $x, $y
    Wait 1
}
function Click($down, $up) {
    [Native.Win]::mouse_event($down, 0, 0, 0, [UIntPtr]::Zero)
    Wait 0.1
    [Native.Win]::mouse_event($up, 0, 0, 0, [UIntPtr]::Zero)
}
# Points at a place inside a window, given from the top left of its contents.
function Point-In($window, $x, $y) {
    $place = New-Object System.Drawing.Point $x, $y
    [Native.Win]::ClientToScreen($window, [ref]$place) | Out-Null
    Point $place.X $place.Y
}
function Front {
    $title = New-Object System.Text.StringBuilder 200
    [Native.Win]::GetWindowText([Native.Win]::GetForegroundWindow(), $title, 200) | Out-Null
    $title.ToString()
}
# The Windows taskbar itself: the dock keeps a hidden window of the same kind
# to hear about notification-area icons, and that one does not count.
function Taskbar {
    $bar = [IntPtr]::Zero
    do {
        $bar = [Native.Win]::FindWindowEx([IntPtr]::Zero, $bar, 'Shell_TrayWnd', $null)
        $owner = 0
        [Native.Win]::GetWindowThreadProcessId($bar, [ref]$owner) | Out-Null
    } while ($bar -ne [IntPtr]::Zero -and $script:dock -and $owner -eq $script:dock.Id)
    $bar
}
# What a person would notice about the desktop around the dock. Fails when
# the Windows taskbar is not in the state it should be in by then.
function Desktop($when, $expected, $room) {
    $bar = Taskbar
    $taskbar = if ($bar -eq [IntPtr]::Zero) { 'missing' } elseif ([Native.Win]::IsWindowVisible($bar)) { 'shown' } else { 'hidden' }
    $free = [System.Windows.Forms.SystemInformation]::WorkingArea
    Write-Output "${when}: Windows taskbar $taskbar, room for windows $($free.Width) x $($free.Height), in front: $(Front)"
    if ($taskbar -ne $expected) {
        Write-Output "${when}: the Windows taskbar should be $expected"
        $script:failed = $true
    }
    if ($room -and $free.Height -ne $room) {
        Write-Output "${when}: the room for windows should be $room high"
        $script:failed = $true
    }
}
function Start-Dock {
    $script:dock = Start-Process -FilePath $program -PassThru
    Wait 4
}
function Stop-Dock($what) {
    if ($script:dock.HasExited) {
        Write-Output "${what}: the dock quit by itself with code $($script:dock.ExitCode)"
        $script:failed = $true
    } else {
        # Asked to quit, it must put the Windows taskbar back and go.
        Start-Process -FilePath $program -ArgumentList '--quit' -Wait
        if (-not $script:dock.WaitForExit(5000)) {
            Write-Output "${what}: the dock did not quit when asked"
            $script:dock.Kill()
            $script:failed = $true
        }
    }
    if (Test-Path $notes) {
        Write-Output "${what}: the dock left these notes:"
        Get-Content $notes
        Remove-Item $notes
        $script:failed = $true
    }
    Wait 1
}

$picture = New-Object System.Drawing.Bitmap $screen.Width, $screen.Height
$paint = [System.Drawing.Graphics]::FromImage($picture)
$colours = 'Crimson', 'Orange', 'Gold', 'SeaGreen', 'DodgerBlue', 'MediumPurple', 'White', 'Black'
for ($x = 0; $x -lt $screen.Width; $x += 40) {
    $colour = [System.Drawing.Color]::FromName($colours[($x / 40) % $colours.Count])
    $paint.FillRectangle((New-Object System.Drawing.SolidBrush $colour), $x, 0, 40, $screen.Height)
}
$font = New-Object System.Drawing.Font 'Segoe UI', 20
for ($y = 0; $y -lt $screen.Height; $y += 34) {
    $paint.DrawString('MacOS Interface 0123456789 the quick brown fox jumps over the lazy dog', $font, [System.Drawing.Brushes]::Black, 10, $y)
}
# Not quite the whole screen: the dock steps aside for full-screen windows.
$behind = New-Object System.Windows.Forms.Form
$behind.Text = 'Stripes'
$behind.FormBorderStyle = 'None'
$behind.StartPosition = 'Manual'
$behind.Bounds = New-Object System.Drawing.Rectangle 0, 4, $screen.Width, ($screen.Height - 4)
$behind.BackgroundImage = $picture
$behind.Show()
# A second keyboard language, for the menu bar to tell apart from the first.
try {
    Set-WinUserLanguageList -LanguageList en-US, ru-RU -Force -WarningAction SilentlyContinue
} catch {
    Write-Output "no second keyboard language: $_"
}
$notepad = Start-Process notepad -PassThru
Wait 2
$second = Start-Process notepad -PassThru
Wait 2
Point 5 60

# Set to look at some parts alone: dock, motion, launchpad, mission or
# menus, with commas between them.
$only = $env:ONLY
if ($env:MOTION_ONLY) { $only = 'motion' }
function Part($name) { -not $only -or ($only -split ',') -contains $name }
$row = $screen.Height - 40
# Where the dock's icons are as it comes: Start, Launchpad, File Explorer,
# Edge and Notepad, then the bin.
$startAt = $middle - 209
$launchpadAt = $middle - 151
$frontAt = $middle - 93
$edgeAt = $middle - 35
$notepadAt = $middle + 29
if (Part 'dock') {

# 1. As it comes: the dock in place of the Windows taskbar.
Remove-Item $choices -Recurse -ErrorAction SilentlyContinue
Desktop 'before the dock' 'shown'
Start-Dock
Desktop 'with the dock' 'hidden' ($screen.Height - 30 - 84)
Shot '01-rest'

# The mark at the left end opens the system menu; closing it gives the
# keyboard back to the app that had it.
$had = Front
Point 22 14
Click 2 4
Wait 1
Shot '01c-system-menu'
[System.Windows.Forms.SendKeys]::SendWait('{ESC}')
Wait 0.5
if ((Front) -ne $had) {
    Write-Output "after the system menu: '$(Front)' is in front instead of '$had'"
    $script:failed = $true
}

# The menu bar shows which language the app in front types in; its menu
# switches it, and it follows when the language is switched elsewhere.
$bar = [Native.Win]::FindWindow('MacOSInterfaceMenuBar', 'Menu Bar')
function Language-Shown {
    $letters = [Native.Win]::GetProp($bar, 'MacOSInterface.Language').ToInt64()
    if ($letters -eq 0) { '' } else { "$([char]($letters -shr 16))$([char]($letters -band 0xffff))" }
}
function Language-Of($window) {
    $owner = 0
    $thread = [Native.Win]::GetWindowThreadProcessId($window, [ref]$owner)
    '{0:x4}' -f ([Native.Win]::GetKeyboardLayout($thread).ToInt64() -band 0xffff)
}
function Language-Check($when, $letters, $code) {
    Write-Output "${when}: the menu bar shows '$(Language-Shown)', the app in front types in $(Language-Of $typing)"
    if ((Language-Shown) -ne $letters -or (Language-Of $typing) -ne $code) {
        Write-Output "${when}: it should be '$letters' and $code"
        $script:failed = $true
    }
}
$typing = [Native.Win]::GetForegroundWindow()
Language-Check 'keyboard at first' 'EN' '0409'
if ([Native.Win]::GetKeyboardLayoutList(0, [IntPtr]::Zero) -lt 2) {
    Write-Output 'this machine has one keyboard language only, so switching is not tried'
} else {
    Point ([Native.Win]::GetProp($bar, 'MacOSInterface.LanguageAt').ToInt32()) 14
    Click 2 4
    Wait 1
    Shot '01d-languages'
    [System.Windows.Forms.SendKeys]::SendWait('{DOWN}{DOWN}{ENTER}')
    Wait 1.5
    Language-Check 'after picking the second language from the menu' 'RU' '0419'
    Shot '01e-russian'
    # With the keyboard, as people do: the Windows key and Space, or failing
    # that Alt and Shift.
    foreach ($keys in @(0x5B, 0x20), @(0x12, 0x10)) {
        if ((Language-Of $typing) -eq '0419') {
            [Native.Win]::keybd_event($keys[0], 0, 0, [UIntPtr]::Zero)
            [Native.Win]::keybd_event($keys[1], 0, 0, [UIntPtr]::Zero)
            [Native.Win]::keybd_event($keys[1], 0, 2, [UIntPtr]::Zero)
            [Native.Win]::keybd_event($keys[0], 0, 2, [UIntPtr]::Zero)
            Wait 1.5
        }
    }
    Language-Check 'after switching back with the keyboard' 'EN' '0409'
}
Point 5 60

# A program's icon in the notification area must turn up in the menu bar,
# and a click on it there must reach the program.
if ([Native.Win]::FindWindow('MacOSInterfaceMenuBar', 'Menu Bar') -eq [IntPtr]::Zero) {
    Write-Output 'there is no menu bar'
    $script:failed = $true
}
$script:clicks = 0
$icon = New-Object System.Windows.Forms.NotifyIcon
$icon.Icon = [System.Drawing.SystemIcons]::Information
$icon.Text = 'Test icon'
$icon.add_MouseClick({ $script:clicks++ })
$icon.Visible = $true
Wait 2
Shot '01b-menu-bar-with-an-icon'
# The newest icon is the last before the keyboard's language.
$from = [Native.Win]::GetProp($bar, 'MacOSInterface.LanguageAt').ToInt32() - 28
for ($x = $from; $x -gt $from - 60 -and $script:clicks -eq 0; $x -= 6) {
    [System.Windows.Forms.Cursor]::Position = New-Object System.Drawing.Point $x, 14
    Wait 0.3
    Click 2 4
    Wait 0.4
}
if ($script:clicks -eq 0) {
    Write-Output 'a click on the icon in the menu bar did not reach its program'
    $script:failed = $true
} else {
    Write-Output "the icon in the menu bar passed a click on to its program (pointer at $x)"
}
$icon.Visible = $false
$icon.Dispose()
Point 5 60
Point $notepadAt $row
Shot '02-pointer-on-notepad'
Point $edgeAt $row
Shot '03-pointer-on-edge'
Point 5 60
Shot '04-pointer-away'

# Pointing at an app with two windows shows a preview of each above its
# icon, and a click on a preview brings that window to the front.
function Previews {
    $found = [Native.Win]::FindWindow('MacOSInterfacePreviews', 'Window Previews')
    if ($found -ne [IntPtr]::Zero -and [Native.Win]::IsWindowVisible($found)) {
        # Left, top, right, bottom: a rectangle read as x, y, width, height.
        $place = New-Object System.Drawing.Rectangle
        [Native.Win]::GetWindowRect($found, [ref]$place) | Out-Null
        $place
    }
}
Point $notepadAt $row
Wait 1
Shot '04b-previews'
$box = Previews
if (-not $box) {
    Write-Output 'pointing at Notepad with two windows open did not show their previews'
    $script:failed = $true
} else {
    $was = [Native.Win]::GetForegroundWindow()
    # The second of the two cards.
    Point ([int]($box.X + ($box.Width - $box.X) * 0.75)) ([int](($box.Y + $box.Height) / 2))
    Shot '04c-pointer-on-a-preview'
    Click 2 4
    Wait 1
    $now = [Native.Win]::GetForegroundWindow()
    Write-Output "previews: $($box.Width - $box.X) x $($box.Height - $box.Y), a click on the second moved the front from window $was to window $now ($(Front))"
    if ($now -eq $was -or (Front) -ne 'Untitled - Notepad') {
        Write-Output 'a click on a preview should bring that window to the front'
        $script:failed = $true
    }
    if (Previews) {
        Write-Output 'the previews should go once a window is picked'
        $script:failed = $true
    }
}
Point 5 60
Wait 1
if (Previews) {
    Write-Output 'the previews should go once the pointer has left'
    $script:failed = $true
}

# Notepad is in front, so a click on its icon puts it away and the next
# click brings it back.
Point $notepadAt $row
Click 2 4
Wait 1
Desktop 'after a click on Notepad' 'hidden'
Shot '05-notepad-put-away'
Click 2 4
Wait 1
Desktop 'after a second click' 'hidden'

# Right button: the menu, which lists both Notepad windows. The second one
# is picked with the keyboard.
Click 8 16
Wait 1
Shot '06-menu-with-two-windows'
[System.Windows.Forms.SendKeys]::SendWait('{DOWN}{DOWN}{ENTER}')
Wait 1
Desktop 'after picking the second window from the menu' 'hidden'
Point $edgeAt $row

# A click on an app that is not open starts it; its icon jumps meanwhile.
Click 2 4
Wait 0.3
Shot '07-edge-starting'
Wait 8
Point 5 60
Shot '08-edge-open'
Get-Process msedge -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
Wait 3
Shot '09-edge-closed'

# Dragging Notepad's icon to the front of the row moves it there and keeps
# it in the dock.
Point $notepadAt $row
[Native.Win]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero)
Point ($notepadAt - 20) $row
Point $edgeAt $row
Point $frontAt $row
[Native.Win]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
Wait 1
Point 5 60
Shot '09b-notepad-moved-to-the-front'

# The button at the end of a preview's title closes that window, and the
# previews go with the last but one.
Point $frontAt $row
Wait 1
$box = Previews
if (-not $box) {
    Write-Output 'no previews to close a window from'
    $script:failed = $true
} else {
    # Inside the shadow, the row's edge and the card's: the second card's button.
    Point ($box.Width - 37) ($box.Y + 40)
    Shot '09e-pointer-on-a-close-button'
    Click 2 4
    Wait 2
    Shot '09f-one-window-left'
    $left = @(@($notepad, $second) | Where-Object { -not $_.HasExited }).Count
    Write-Output "after the close button of a preview: $left Notepad window(s) left, previews $(if (Previews) { 'still shown' } else { 'gone' })"
    if ($left -ne 1) {
        Write-Output 'the close button of a preview should close that one window'
        $script:failed = $true
    }
}
Point 5 60


# The settings window, opened from the menu of the Start tile: Size all the
# way up, then the dots under open apps switched off.
Point $startAt $row
Click 8 16
Wait 1
[System.Windows.Forms.SendKeys]::SendWait('{DOWN}{DOWN}{DOWN}{DOWN}{ENTER}')
Wait 2
$settings = [Native.Win]::FindWindow('MacOSInterfaceSettings', 'Dock Settings')
Desktop 'with the settings open' 'hidden'
Shot '09c-settings'
if ($settings -eq [IntPtr]::Zero) {
    Write-Output 'the settings window did not open'
    $script:failed = $true
} else {
    Point-In $settings 450 43
    Click 2 4
    Wait 1
    Point-In $settings 445 315
    Click 2 4
    Wait 1
    Point-In $settings 250 520
    Shot '09d-largest-and-no-dots'
    # The larger dock keeps a taller strip of the screen for itself.
    Desktop 'with the largest size' 'hidden' ($screen.Height - 30 - 119)
    $now = Get-ItemProperty $choices
    Write-Output "settings saved: size $($now.DockSize), dots $($now.Dots)"
    if ($now.DockSize -lt 900 -or $now.Dots -ne 0) {
        Write-Output 'the slider and the switch in the settings did not take the clicks'
        $script:failed = $true
    }
    [System.Windows.Forms.SendKeys]::SendWait('%{F4}')
    Wait 1
}
Point 5 60

$script:dock.Refresh()
Write-Output ('so far: {0:N1} MB of memory, {1:N0} ms of processor time' -f ($script:dock.WorkingSet64 / 1MB), $script:dock.TotalProcessorTime.TotalMilliseconds)
$before = $script:dock.TotalProcessorTime.TotalMilliseconds
Wait 8
$script:dock.Refresh()
Write-Output ('8 idle seconds: {0:N0} ms of processor time, {1:N1} MB of memory afterwards' -f ($script:dock.TotalProcessorTime.TotalMilliseconds - $before), ($script:dock.WorkingSet64 / 1MB))
Write-Output "kept in the dock: $((Get-ItemProperty $choices -ErrorAction SilentlyContinue).Pins -join ' | ')"
Stop-Dock 'first run'
Desktop 'after quitting' 'shown' ($screen.Height - 48)

# 2. Large icons, most magnification, tinted glass, the other Windows look,
# and the Windows taskbar left alone.
$light = (Get-ItemProperty $theme -ErrorAction SilentlyContinue).SystemUsesLightTheme
Set-ItemProperty $theme SystemUsesLightTheme ([int](-not $light)) -Type DWord
Set-ItemProperty $choices DockSize 700 -Type DWord
Set-ItemProperty $choices DockMagnify 1000 -Type DWord
Set-ItemProperty $choices DockGlass 1000 -Type DWord
Set-ItemProperty $choices Dots 1 -Type DWord
Set-ItemProperty $choices Replace 0 -Type DWord
Start-Dock
Desktop 'beside the Windows taskbar' 'shown' ($screen.Height - 30 - 48 - 102)
Shot '10-large-other-look'
Point $middle ($screen.Height - 100)
Shot '11-large-pointer'
Point 5 60
Stop-Dock 'second run'
Set-ItemProperty $theme SystemUsesLightTheme ([int]$light) -Type DWord

# 3. Small icons, no magnification, clear glass, and hiding: the dock slides
# away until the pointer touches the bottom of the screen.
Set-ItemProperty $choices DockSize 150 -Type DWord
Set-ItemProperty $choices DockMagnify 0 -Type DWord
Set-ItemProperty $choices DockGlass 0 -Type DWord
Set-ItemProperty $choices Replace 1 -Type DWord
Set-ItemProperty $choices Hiding 1 -Type DWord
Start-Dock
Desktop 'with a hiding dock' 'hidden' ($screen.Height - 30)
Shot '12-hidden'
Point $middle ($screen.Height - 1)
Shot '13-back'
Point $middle ($screen.Height - 30)
Shot '14-small-pointer'
Point 5 60
Wait 2
Shot '15-hidden-again'
Stop-Dock 'third run'

# 4. The notification area with a real program in it: Telegram, built on Qt
# as OBS is, started before the dock so that its icon is already there.
Remove-Item $choices -Recurse -ErrorAction SilentlyContinue
$telegram = $null
try {
    Invoke-WebRequest 'https://telegram.org/dl/desktop/win64_portable' -OutFile telegram.zip
    Expand-Archive telegram.zip -DestinationPath telegram -Force
    $telegram = Start-Process (Get-ChildItem telegram -Recurse -Filter Telegram.exe | Select-Object -First 1).FullName -PassThru
    Wait 20
} catch {
    Write-Output "Telegram could not be fetched, so its icon is not tried: $_"
}
Start-Dock
Wait 3
$bar = [Native.Win]::FindWindow('MacOSInterfaceMenuBar', 'Menu Bar')
# Icons stand 30 apart, the newest last before the keyboard's language.
$newest = [Native.Win]::GetProp($bar, 'MacOSInterface.LanguageAt').ToInt32() - 28
function Front-Owner {
    $owner = 0
    [Native.Win]::GetWindowThreadProcessId([Native.Win]::GetForegroundWindow(), [ref]$owner) | Out-Null
    $owner
}
if ($telegram -and -not $telegram.HasExited) {
    # A right click on its icon must bring up Telegram's own menu.
    $found = $false
    $main = $telegram.MainWindowHandle
    for ($n = 0; $n -lt 6 -and -not $found; $n++) {
        Point ($newest - 30 * $n) 14
        Click 8 16
        Wait 1.5
        $found = (Front-Owner) -eq $telegram.Id -and [Native.Win]::GetForegroundWindow() -ne $main
        if ($found) { Shot '16-telegram-menu' }
        [System.Windows.Forms.SendKeys]::SendWait('{ESC}')
        Wait 0.5
    }
    Write-Output "Telegram's icon in the menu bar: its menu $(if ($found) { 'opened' } else { 'did not open' })"
    if (-not $found) {
        Shot '16-no-telegram-menu'
        $script:failed = $true
    }
}

# Explorer moves its taskbar in front of all windows now and then. The dock
# must step back in front of it at once, or it would miss the icons of
# programs started after that.
$real = Taskbar
[Native.Win]::SetWindowPos($real, [IntPtr](-1), 0, 0, 0, 0, 0x13) | Out-Null
Wait 0.5
if ([Native.Win]::FindWindow('Shell_TrayWnd', $null) -eq $real) {
    Write-Output 'the dock did not step back in front of the Windows taskbar'
    $script:failed = $true
}
$script:clicks = 0
$script:doubles = 0
$script:menus = 0
$menu = New-Object System.Windows.Forms.ContextMenuStrip
$menu.Items.Add('Test item') | Out-Null
$menu.add_Opened({ $script:menus++ })
$icon = New-Object System.Windows.Forms.NotifyIcon
$icon.Icon = [System.Drawing.SystemIcons]::Information
$icon.Text = 'Test icon'
$icon.ContextMenuStrip = $menu
$icon.add_MouseClick({ $script:clicks++ })
$icon.add_MouseDoubleClick({ $script:doubles++ })
$icon.Visible = $true
Wait 2
$newest = [Native.Win]::GetProp($bar, 'MacOSInterface.LanguageAt').ToInt32() - 28
Point $newest 14
Click 2 4
Wait 1
Click 2 4
Wait 0.15
Click 2 4
Wait 1
Click 8 16
Wait 1.5
Shot '17-menu-of-an-icon-added-later'
[System.Windows.Forms.SendKeys]::SendWait('{ESC}')
Wait 0.5
$menu.Close()
Write-Output "an icon added after the taskbar came forward: $($script:clicks) clicks, $($script:doubles) double click(s), $($script:menus) menu(s)"
if ($script:clicks -lt 2 -or $script:doubles -ne 1 -or $script:menus -ne 1) {
    Write-Output 'it should have had clicks, one double click and one menu'
    $script:failed = $true
}
$icon.Visible = $false
$icon.Dispose()
Point 5 60
Stop-Dock 'fourth run'
if ($telegram -and -not $telegram.HasExited) { $telegram.Kill() }
Desktop 'at the end' 'shown' ($screen.Height - 48)

}

if (Part 'motion') {
# 5. Windows that move as on a Mac: a new window grows out of its middle, a
# window put away pours into its icon like a genie and pours back out, and
# a window that fills the screen grows into it. Eight times slower than
# usual here, so that the pictures taken on the way show the motion.
Remove-Item $choices -Recurse -ErrorAction SilentlyContinue
New-Item $choices -Force | Out-Null
Set-ItemProperty $choices MotionSlow 800 -Type DWord
Set-ItemProperty $choices MotionNotes 1 -Type DWord
$diary = 'target\release\macos-interface-motion.txt'
Remove-Item $diary -ErrorAction SilentlyContinue
function Animate-Windows($on) {
    $animation = New-Object Native.Win+Animation
    $animation.size = 8
    $animation.on = [int]$on
    [Native.Win]::SystemParametersInfo(0x49, 8, [ref]$animation, 0) | Out-Null
}
function Film($name, $count, $gap) {
    for ($frame = 1; $frame -le $count; $frame++) {
        Wait $gap
        Shot "$name-$frame"
    }
}
function Moved($what) { [Native.Win]::GetProp($script:motion, "MacOSInterface.$what").ToInt32() }
# After a motion: it must have happened, and the window must be left solid.
function Landed($when, $what, $count, $window) {
    $moved = Moved $what
    $style = [Native.Win]::GetWindowLongPtr($window, -20).ToInt64()
    Write-Output "${when}: $what $moved, window $(if ([Native.Win]::IsIconic($window)) { 'in the dock' } elseif ([Native.Win]::IsZoomed($window)) { 'fills the screen' } else { 'open' }), $(if ($style -band 0x80000) { 'see-through' } else { 'solid' })"
    if ($moved -ne $count) {
        Write-Output "${when}: $what should be $count"
        $script:failed = $true
    }
    if ($style -band 0x80000) {
        Write-Output "${when}: the window was left see-through"
        $script:failed = $true
    }
}
# Where the window's icon is in the dock, which the diary tells.
function Icon-Of-Last {
    $line = Get-Content $diary | Where-Object { $_ -match 'goes away' } | Select-Object -Last 1
    if ($line -match 'to Area \{ left: ([\d.]+), top: ([\d.]+), right: ([\d.]+), bottom: ([\d.]+)') {
        [int](([double]$Matches[1] + [double]$Matches[3]) / 2), [int](([double]$Matches[2] + [double]$Matches[4]) / 2)
    } else {
        Write-Output 'the diary does not say where the window went'
        $script:failed = $true
        $middle, ($screen.Height - 40)
    }
}
function Put-Away($window) { [Native.Win]::PostMessage($window, 0x112, [IntPtr]0xF020, [IntPtr]::Zero) | Out-Null }
function Click-Icon {
    $x, $y = Icon-Of-Last
    Point $x $y
    Click 2 4
}

# One Notepad window only from here on, so that a click on Notepad's icon
# can only mean that window.
foreach ($old in $notepad, $second) { if (-not $old.HasExited) { $old.Kill() } }
Animate-Windows $false
Start-Dock
$script:motion = [Native.Win]::FindWindow('MacOSInterfaceMotion', 'Window Motion')
if ($script:motion -eq [IntPtr]::Zero) {
    Write-Output 'nothing is there to move the windows'
    $script:failed = $true
}

$pad = Start-Process notepad -PassThru
Film '20-opening' 4 0.4
Wait 2
$window = $pad.MainWindowHandle
Landed 'a window opened' 'Opened' 1 $window
[Native.Win]::SetWindowPos($window, [IntPtr]::Zero, 150, 90, 560, 400, 0x14) | Out-Null
Wait 1
[System.Windows.Forms.SendKeys]::SendWait('A window on its way into the dock{ENTER}and back out of it')
Wait 1
Shot '21-before-the-genie'

# Its own minimize button.
Put-Away $window
Film '22-genie' 5 0.7
Wait 2
Landed 'put away' 'PutAway' 1 $window
Shot '23-in-the-dock'

# A click on its icon brings it back the way it went.
Click-Icon
Film '24-genie-back' 5 0.7
Wait 2
Point 5 60
Landed 'brought back' 'BroughtBack' 1 $window
if ([Native.Win]::IsIconic($window) -or (Front) -notmatch 'Notepad') {
    Write-Output "after the click on its icon the window is not back in front: '$(Front)'"
    $script:failed = $true
}
Shot '25-back'

# Clicked on its way into the dock, it turns round where it is.
Put-Away $window
Wait 1.6
Shot '26-about-to-turn'
Click-Icon
Film '26-turned-round' 3 0.6
Wait 2
Point 5 60
Landed 'turned round' 'BroughtBack' 2 $window
if ([Native.Win]::IsIconic($window)) {
    Write-Output 'the window that turned round is still in the dock'
    $script:failed = $true
}

# With Windows' own animations on, as they are on most PCs, the window is
# see-through while its picture moves, so that Windows' animation of it does
# not show as well.
Animate-Windows $true
Wait 1
Put-Away $window
Film '27-genie-over-windows-own' 4 0.8
Wait 2.5
Landed 'put away, Windows animating' 'PutAway' 2 $window
Click-Icon
Film '28-back-over-windows-own' 4 0.8
Wait 2.5
Point 5 60
Landed 'brought back, Windows animating' 'BroughtBack' 3 $window

# The window's own maximize button, and back.
[Native.Win]::PostMessage($window, 0x112, [IntPtr]0xF030, [IntPtr]::Zero) | Out-Null
Film '29-zoom' 3 0.6
Wait 2
Landed 'zoomed' 'Zoomed' 1 $window
Shot '30-zoomed'
[Native.Win]::PostMessage($window, 0x112, [IntPtr]0xF120, [IntPtr]::Zero) | Out-Null
Film '31-zoom-back' 3 0.6
Wait 2
Landed 'zoomed back' 'Zoomed' 2 $window

# A window drawn by the graphics card, as browsers and most new apps are.
try { Start-Process wt } catch { Write-Output "no terminal here: $_" }
Film '32-terminal-opening' 4 0.4
Wait 2
Shot '33-terminal-open'
Write-Output "with a terminal: opened $(Moved 'Opened')"
Animate-Windows $false

$script:dock.Refresh()
$before = $script:dock.TotalProcessorTime.TotalMilliseconds
Wait 6
$script:dock.Refresh()
Write-Output ('6 idle seconds after the motions: {0:N0} ms of processor time, {1:N1} MB of memory' -f ($script:dock.TotalProcessorTime.TotalMilliseconds - $before), ($script:dock.WorkingSet64 / 1MB))
Stop-Dock 'fifth run'

# 6. The plain way into the dock, chosen in the settings: the whole
# picture shrinks into its icon.
Set-ItemProperty $choices Genie 0 -Type DWord
Start-Dock
$script:motion = [Native.Win]::FindWindow('MacOSInterfaceMotion', 'Window Motion')
Put-Away $window
Film '34-scale' 3 0.7
Wait 2
Landed 'put away the plain way' 'PutAway' 1 $window
Click-Icon
Film '35-scale-back' 3 0.7
Wait 2
Point 5 60
Landed 'brought back the plain way' 'BroughtBack' 1 $window
Stop-Dock 'sixth run'

# 7. At the speed windows really move, to count the frames.
Remove-ItemProperty $choices MotionSlow
Set-ItemProperty $choices Genie 1 -Type DWord
Start-Dock
$script:motion = [Native.Win]::FindWindow('MacOSInterfaceMotion', 'Window Motion')
Put-Away $window
Wait 0.2
Shot '36-genie-at-full-speed'
Wait 1.5
Landed 'put away at full speed' 'PutAway' 1 $window
Click-Icon
Wait 1.5
Point 5 60
Landed 'brought back at full speed' 'BroughtBack' 1 $window
Stop-Dock 'seventh run'
Write-Output 'what the motions wrote down:'
Get-Content $diary -ErrorAction SilentlyContinue
Remove-Item $diary -ErrorAction SilentlyContinue
if (-not $pad.HasExited) { $pad.Kill() }
}

# 8. Launchpad: every app on a pane of glass, found by typing its name.
if (Part 'launchpad') {
Remove-Item $choices -Recurse -ErrorAction SilentlyContinue
Start-Dock
function Launchpad {
    $found = [Native.Win]::FindWindow('MacOSInterfaceLaunchpad', 'Launchpad')
    if ($found -ne [IntPtr]::Zero -and [Native.Win]::IsWindowVisible($found)) { $found }
}
function Launchpad-Says($pad, $what) { [Native.Win]::GetProp($pad, "MacOSInterface.$what").ToInt32() }
function Launchpad-Check($when, $open) {
    $pad = Launchpad
    if ([bool]$pad -ne $open) {
        Write-Output "${when}: Launchpad should be $(if ($open) { 'open' } else { 'closed' })"
        $script:failed = $true
    }
    $pad
}
Launchpad-Check 'before it is asked for' $false | Out-Null

# A click on its icon in the dock opens it, and it takes the keyboard.
Point $launchpadAt $row
Shot '40-pointer-on-launchpad'
Click 2 4
Wait 2
Point 5 60
Shot '41-launchpad'
$pad = Launchpad-Check 'after a click on its icon' $true
if ($pad) {
    $apps = Launchpad-Says $pad 'Apps'
    Write-Output "Launchpad: $apps apps, up in $(Launchpad-Says $pad 'OpenedIn') ms, $(Launchpad-Says $pad 'Icons') with their icon after two seconds, front window: $(Front)"
    if ($apps -lt 5) {
        Write-Output 'Launchpad should list the apps of this machine'
        $script:failed = $true
    }
    if ([Native.Win]::GetForegroundWindow() -ne $pad) {
        Write-Output 'Launchpad should be the window in front, to type in'
        $script:failed = $true
    }
    # The wheel slides the grid; arrows choose an app.
    $place = New-Object System.Drawing.Rectangle
    [Native.Win]::GetWindowRect($pad, [ref]$place) | Out-Null
    Point ([int](($place.X + $place.Width) / 2)) ([int](($place.Y + $place.Height) / 2))
    [Native.Win]::mouse_event(0x0800, 0, 0, [uint32]::MaxValue - 239, [UIntPtr]::Zero)
    Wait 1
    Shot '42-launchpad-slid'
    Write-Output "after the wheel: $(Launchpad-Says $pad 'Icons') apps have their icon"
    [System.Windows.Forms.SendKeys]::SendWait('{HOME}{RIGHT}{RIGHT}{DOWN}')
    Wait 1
    Shot '43-launchpad-arrows'

    # Typing searches, and Return opens what was found first.
    $before = @(Get-Process notepad -ErrorAction SilentlyContinue).Count
    [System.Windows.Forms.SendKeys]::SendWait('notep')
    Wait 1
    Shot '44-launchpad-search'
    $found = Launchpad-Says $pad 'Found'
    Write-Output "a search for 'notep' found $found app(s)"
    if ($found -lt 1 -or $found -ge $apps) {
        Write-Output 'the search should find Notepad and leave the rest out'
        $script:failed = $true
    }
    [System.Windows.Forms.SendKeys]::SendWait('{ENTER}')
    Wait 3
    Shot '45-launchpad-opened-notepad'
    Launchpad-Check 'after opening an app' $false | Out-Null
    $after = @(Get-Process notepad -ErrorAction SilentlyContinue)
    Write-Output "Notepad windows before and after Return: $before, $($after.Count); front window: $(Front)"
    if ($after.Count -le $before) {
        Write-Output 'Return should have opened Notepad'
        $script:failed = $true
    }
    $after | Sort-Object StartTime | Select-Object -Last ($after.Count - $before) | Stop-Process -Force
    Wait 1
}

# Alt and Space open it from anywhere; Escape first clears the search and
# then closes it, and the window that was in front is in front again.
$had = Front
[System.Windows.Forms.SendKeys]::SendWait('% ')
Wait 2
$pad = Launchpad-Check 'after Alt and Space' $true
[System.Windows.Forms.SendKeys]::SendWait('zzzz')
Wait 1
Shot '46-launchpad-nothing-found'
if ($pad -and (Launchpad-Says $pad 'Found') -ne 0) {
    Write-Output 'a search for zzzz should find nothing'
    $script:failed = $true
}
[System.Windows.Forms.SendKeys]::SendWait('{ESC}')
Wait 1
Launchpad-Check 'after Escape with a search' $true | Out-Null
[System.Windows.Forms.SendKeys]::SendWait('{ESC}')
Wait 1
Launchpad-Check 'after Escape' $false | Out-Null
if ((Front) -ne $had) {
    Write-Output "closing Launchpad should leave '$had' in front, not '$(Front)'"
    $script:failed = $true
}

# Asked for from outside, it opens too, and a click elsewhere closes it.
Start-Process -FilePath $program -ArgumentList '--launchpad' -Wait
Wait 2
Launchpad-Check 'after --launchpad' $true | Out-Null
Point 60 300
Click 2 4
Wait 1
Launchpad-Check 'after a click elsewhere' $false | Out-Null
Point 5 60

$script:dock.Refresh()
$before = $script:dock.TotalProcessorTime.TotalMilliseconds
Wait 8
$script:dock.Refresh()
Write-Output ('8 idle seconds after Launchpad: {0:N0} ms of processor time, {1:N1} MB of memory' -f ($script:dock.TotalProcessorTime.TotalMilliseconds - $before), ($script:dock.WorkingSet64 / 1MB))
Stop-Dock 'eighth run'

# The other Windows look.
$light = (Get-ItemProperty $theme -ErrorAction SilentlyContinue).SystemUsesLightTheme
Set-ItemProperty $theme SystemUsesLightTheme (1 - [int]$light) -Type DWord
Start-Dock
Point $launchpadAt $row
Click 2 4
Wait 2
Point 5 60
Shot '47-launchpad-other-look'
Launchpad-Check 'in the other look' $true | Out-Null
[System.Windows.Forms.SendKeys]::SendWait('{ESC}')
Wait 1
Stop-Dock 'ninth run'
Set-ItemProperty $theme SystemUsesLightTheme ([int]$light) -Type DWord
}

# 9. Mission Control: every window made smaller and set out side by side
# over the desktop, to pick one from. Eight times slower than usual at
# first, so that the pictures taken on the way show the windows flying.
if (Part 'mission') {
Remove-Item $choices -Recurse -ErrorAction SilentlyContinue
New-Item $choices -Force | Out-Null
Set-ItemProperty $choices MotionSlow 800 -Type DWord
# A desktop that can be told from the windows on it.
$paper = New-Object System.Drawing.Bitmap $screen.Width, $screen.Height
$brush = [System.Drawing.Graphics]::FromImage($paper)
$brush.Clear([System.Drawing.Color]::Teal)
$brush.DrawString('the desktop', (New-Object System.Drawing.Font 'Segoe UI', 44), [System.Drawing.Brushes]::White, 60, 330)
$file = Join-Path $env:TEMP 'desktop.bmp'
$paper.Save($file, [System.Drawing.Imaging.ImageFormat]::Bmp)
[Native.Win]::SetWallpaper(20, 0, $file, 3) | Out-Null
$pads = @()
foreach ($place in @(40, 80, 520, 380), @(400, 140, 560, 420), @(200, 300, 500, 330)) {
    $pad = Start-Process notepad -PassThru
    Wait 2
    [Native.Win]::SetWindowPos($pad.MainWindowHandle, [IntPtr]::Zero, $place[0], $place[1], $place[2], $place[3], 0x14) | Out-Null
    $pads += $pad
}
Start-Dock
function Mission {
    $found = [Native.Win]::FindWindow('MacOSInterfaceMissionControl', 'Mission Control')
    if ($found -ne [IntPtr]::Zero -and [Native.Win]::IsWindowVisible($found)) { $found }
}
function Mission-Says($mission, $what) { [Native.Win]::GetProp($mission, "MacOSInterface.$what").ToInt32() }
function Mission-Check($when, $open) {
    $mission = Mission
    if ([bool]$mission -ne $open) {
        Write-Output "${when}: Mission Control should be $(if ($open) { 'open' } else { 'closed' })"
        $script:failed = $true
    }
    $mission
}
function Film($name, $count, $gap) {
    for ($frame = 1; $frame -le $count; $frame++) {
        Wait $gap
        Shot "$name-$frame"
    }
}
Shot '50-before-mission-control'
$had = Front

# Asked for from outside: the windows fly apart.
Start-Process -FilePath $program -ArgumentList '--mission-control'
Film '51-windows-flying-apart' 3 0.6
Wait 3
Point 5 400
Shot '52-mission-control'
$mission = Mission-Check 'after --mission-control' $true
if ($mission) {
    $count = Mission-Says $mission 'Windows'
    Write-Output "Mission Control: $count windows set out, front window: $(Front)"
    if ($count -lt 4) {
        Write-Output 'it should set out the three Notepad windows and the striped one'
        $script:failed = $true
    }
    if ([Native.Win]::GetForegroundWindow() -ne $mission) {
        Write-Output 'Mission Control should be the window in front'
        $script:failed = $true
    }
    # Pointing at a window frames it and names it; a click brings it to
    # the front. The rear-most one here, which was behind all others.
    $at = Mission-Says $mission 'RearAt'
    Point ($at -shr 16) ($at -band 0xffff)
    Wait 1
    Shot '53-pointer-on-the-rear-window'
    Click 2 4
    Film '54-windows-flying-back' 3 0.6
    Wait 3
    Point 5 60
    Shot '55-the-rear-window-in-front'
    Mission-Check 'after a click on a window' $false | Out-Null
    Write-Output "in front before: '$had', after a click on the rear-most window: '$(Front)'"
    if ((Front) -eq $had) {
        Write-Output 'the click should have brought another window to the front'
        $script:failed = $true
    }
}

# At the speed it really moves: Control, Windows and Up open it, the
# arrows go through the windows, and Escape closes it again.
Remove-ItemProperty $choices MotionSlow
$had = Front
foreach ($key in 0x11, 0x5B, 0x26) { [Native.Win]::keybd_event($key, 0, 0, [UIntPtr]::Zero) }
foreach ($key in 0x26, 0x5B, 0x11) { [Native.Win]::keybd_event($key, 0, 2, [UIntPtr]::Zero) }
Wait 2
$mission = Mission-Check 'after Control, Windows and Up' $true
[System.Windows.Forms.SendKeys]::SendWait('{RIGHT}{RIGHT}')
Wait 1
Shot '56-mission-control-by-keys'
[System.Windows.Forms.SendKeys]::SendWait('{ESC}')
Wait 2
Mission-Check 'after Escape' $false | Out-Null
if ((Front) -ne $had) {
    Write-Output "closing Mission Control should leave '$had' in front, not '$(Front)'"
    $script:failed = $true
}

# Return brings the window the arrows chose to the front.
Start-Process -FilePath $program -ArgumentList '--mission-control' -Wait
Wait 2
Mission-Check 'opened again' $true | Out-Null
[System.Windows.Forms.SendKeys]::SendWait('{RIGHT}{RIGHT}{ENTER}')
Wait 2
Mission-Check 'after Return' $false | Out-Null
Write-Output "in front before: '$had', after choosing with the arrows: '$(Front)'"

# A click on the desktop's name puts every window away.
Start-Process -FilePath $program -ArgumentList '--mission-control' -Wait
Wait 2
$mission = Mission-Check 'opened a third time' $true
if ($mission) {
    $place = New-Object System.Drawing.Rectangle
    [Native.Win]::GetWindowRect($mission, [ref]$place) | Out-Null
    Point ([int](($place.X + $place.Width) / 2)) ($place.Y + 27)
    Click 2 4
    Wait 4
    Point 5 60
    Shot '57-the-desktop'
    Mission-Check 'after a click on the desktop' $false | Out-Null
    $open = @($pads | Where-Object { -not [Native.Win]::IsIconic($_.MainWindowHandle) }).Count
    Write-Output "Notepad windows still open after a click on the desktop: $open"
    if ($open -ne 0) {
        Write-Output 'a click on the desktop should put every window away'
        $script:failed = $true
    }
}

$script:dock.Refresh()
$before = $script:dock.TotalProcessorTime.TotalMilliseconds
Wait 8
$script:dock.Refresh()
Write-Output ('8 idle seconds after Mission Control: {0:N0} ms of processor time, {1:N1} MB of memory' -f ($script:dock.TotalProcessorTime.TotalMilliseconds - $before), ($script:dock.WorkingSet64 / 1MB))
Stop-Dock 'tenth run'
foreach ($pad in $pads) { if (-not $pad.HasExited) { $pad.Kill() } }
}

# 10. The menu bar shows the menus of the app in front: the app's own if
# its window has a menu bar, and one for its windows.
if (Part 'menus') {
Remove-Item $choices -Recurse -ErrorAction SilentlyContinue
$pad = Start-Process notepad -PassThru
Wait 2
[Native.Win]::SetWindowPos($pad.MainWindowHandle, [IntPtr]::Zero, 120, 110, 620, 420, 0x14) | Out-Null
Start-Dock
$bar = [Native.Win]::FindWindow('MacOSInterfaceMenuBar', 'Menu Bar')
function Menus { [Native.Win]::GetProp($bar, 'MacOSInterface.Menus').ToInt32() }
function Menu-Click($index) {
    Point ([Native.Win]::GetProp($bar, "MacOSInterface.Menu$index").ToInt32()) 14
    Click 2 4
    Wait 1
}
Point-In $pad.MainWindowHandle 300 200
Click 2 4
Wait 1
Point 5 60
Shot '60-menus-of-notepad'
Write-Output "in front: '$(Front)', menus in the menu bar: $(Menus)"
if ((Menus) -ne 6) {
    Write-Output 'Notepad should have File, Edit, Format, View and Help of its own, and Window'
    $script:failed = $true
}
# Its Edit menu; the last thing in it writes the time and the date.
Menu-Click 1
Shot '61-edit-menu-of-notepad'
[System.Windows.Forms.SendKeys]::SendWait('{UP}{ENTER}')
Wait 1
Point 5 60
Shot '62-time-and-date-written'
Write-Output "after Time/Date from the menu bar: '$(Front)'"
if ((Front) -notlike '`**Notepad') {
    Write-Output 'Notepad should have written the time and be in front, with unsaved changes'
    $script:failed = $true
}
# The Window menu: Zoom makes the window fill the screen.
Menu-Click 5
Shot '63-window-menu'
[System.Windows.Forms.SendKeys]::SendWait('{DOWN}{DOWN}{ENTER}')
Wait 2
Point 5 60
Shot '64-zoomed-from-the-menu'
if (-not [Native.Win]::IsZoomed($pad.MainWindowHandle)) {
    Write-Output 'Zoom in the Window menu should make the window fill the screen'
    $script:failed = $true
}

# An app without a menu bar of its own gets File, Edit, View and Window.
$behind.Activate()
Wait 1
Shot '65-menus-of-an-app-without-any'
Write-Output "in front: '$(Front)', menus in the menu bar: $(Menus)"
if ((Menus) -ne 4) {
    Write-Output 'an app without menus should get File, Edit, View and Window'
    $script:failed = $true
}
Menu-Click 1
Shot '66-edit-menu-for-any-app'
[System.Windows.Forms.SendKeys]::SendWait('{ESC}')
Wait 1
# Window, Minimize puts its window away.
Menu-Click 3
[System.Windows.Forms.SendKeys]::SendWait('{DOWN}{ENTER}')
Wait 3
Write-Output "the striped window after Minimize from the menu bar: $($behind.WindowState)"
if ($behind.WindowState -ne 'Minimized') {
    Write-Output 'Minimize in the Window menu should put the window away'
    $script:failed = $true
}
$behind.WindowState = 'Normal'
Wait 2
Stop-Dock 'eleventh run'
if (-not $pad.HasExited) { $pad.Kill() }
}

foreach ($pad in $notepad, $second) { if (-not $pad.HasExited) { $pad.Kill() } }
if ($script:failed) { exit 1 }
