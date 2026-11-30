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
'@
$program = 'target\release\beautiful-taskbar.exe'
$notes = 'target\release\beautiful-taskbar-error.txt'
$choices = 'HKCU:\Software\BeautifulTaskbar'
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
    $paint.DrawString('Beautiful Taskbar 0123456789 the quick brown fox jumps over the lazy dog', $font, [System.Drawing.Brushes]::Black, 10, $y)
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
$bar = [Native.Win]::FindWindow('BeautifulTaskbarMenuBar', 'Menu Bar')
function Language-Shown {
    $letters = [Native.Win]::GetProp($bar, 'BeautifulTaskbar.Language').ToInt64()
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
    Point ([Native.Win]::GetProp($bar, 'BeautifulTaskbar.LanguageAt').ToInt32()) 14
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
if ([Native.Win]::FindWindow('BeautifulTaskbarMenuBar', 'Menu Bar') -eq [IntPtr]::Zero) {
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
$from = [Native.Win]::GetProp($bar, 'BeautifulTaskbar.LanguageAt').ToInt32() - 28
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
$row = $screen.Height - 40
Point $middle $row
Shot '02-pointer-on-notepad'
Point ($middle - 64) $row
Shot '03-pointer-on-edge'
Point 5 60
Shot '04-pointer-away'

# Pointing at an app with two windows shows a preview of each above its
# icon, and a click on a preview brings that window to the front.
function Previews {
    $found = [Native.Win]::FindWindow('BeautifulTaskbarPreviews', 'Window Previews')
    if ($found -ne [IntPtr]::Zero -and [Native.Win]::IsWindowVisible($found)) {
        # Left, top, right, bottom: a rectangle read as x, y, width, height.
        $place = New-Object System.Drawing.Rectangle
        [Native.Win]::GetWindowRect($found, [ref]$place) | Out-Null
        $place
    }
}
Point $middle $row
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
Point $middle $row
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
Point ($middle - 64) $row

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
Point $middle $row
[Native.Win]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero)
Point ($middle - 20) $row
Point ($middle - 64) $row
Point ($middle - 122) $row
[Native.Win]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
Wait 1
Point 5 60
Shot '09b-notepad-moved-to-the-front'

# The button at the end of a preview's title closes that window, and the
# previews go with the last but one.
Point ($middle - 122) $row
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
Point ($middle - 180) $row
Click 8 16
Wait 1
[System.Windows.Forms.SendKeys]::SendWait('{DOWN}{DOWN}{DOWN}{DOWN}{ENTER}')
Wait 2
$settings = [Native.Win]::FindWindow('BeautifulTaskbarSettings', 'Dock Settings')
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
$bar = [Native.Win]::FindWindow('BeautifulTaskbarMenuBar', 'Menu Bar')
# Icons stand 30 apart, the newest last before the keyboard's language.
$newest = [Native.Win]::GetProp($bar, 'BeautifulTaskbar.LanguageAt').ToInt32() - 28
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
$newest = [Native.Win]::GetProp($bar, 'BeautifulTaskbar.LanguageAt').ToInt32() - 28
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

foreach ($pad in $notepad, $second) { if (-not $pad.HasExited) { $pad.Kill() } }
if ($script:failed) { exit 1 }
