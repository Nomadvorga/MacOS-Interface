# Runs the dock over a colourful window with an app open, moves the pointer
# over it, and saves pictures of the screen in shots\. Fails if the dock did
# not stay running or left a note about something going wrong.
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$program = 'target\release\beautiful-taskbar.exe'
$notes = 'target\release\beautiful-taskbar-error.txt'
$screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
New-Item -ItemType Directory -Force shots | Out-Null
Write-Output "Windows $([Environment]::OSVersion.Version), screen $($screen.Width) x $($screen.Height), graphics: $((Get-CimInstance Win32_VideoController).Name -join ', ')"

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
}

$notepad = Start-Process notepad -PassThru
Wait 2
Point 5 5
$dock = Start-Process -FilePath $program -PassThru
Wait 5
Shot '1-rest'

$middle = [int]($screen.Width / 2)
$row = $screen.Height - 40
Point $middle $row
Wait 1
Shot '2-pointer-in-the-middle'
Point ($middle - 90) $row
Wait 1
Shot '3-pointer-left'
Point 5 5
Wait 1
Shot '4-pointer-away'

$failed = $false
if ($dock.HasExited) {
    Write-Output "the dock quit with code $($dock.ExitCode)"
    $failed = $true
} else {
    $dock.Refresh()
    Write-Output ('after 9 seconds: {0:N1} MB of memory, {1:N0} ms of processor time' -f ($dock.WorkingSet64 / 1MB), $dock.TotalProcessorTime.TotalMilliseconds)
    $before = $dock.TotalProcessorTime.TotalMilliseconds
    Wait 5
    $dock.Refresh()
    Write-Output ('5 idle seconds took {0:N0} ms of processor time' -f ($dock.TotalProcessorTime.TotalMilliseconds - $before))

    # Asked to quit, it must put the Windows taskbar back and go.
    Start-Process -FilePath $program -ArgumentList '--quit' -Wait
    if (-not $dock.WaitForExit(5000)) {
        Write-Output 'the dock did not quit when asked'
        $dock.Kill()
        $failed = $true
    }
}
if (Test-Path $notes) {
    Write-Output 'the dock left these notes:'
    Get-Content $notes
    $failed = $true
}
Write-Output "kept in the dock: $((Get-ItemProperty 'HKCU:\Software\BeautifulTaskbar' -ErrorAction SilentlyContinue).Pins -join ' | ')"
if (-not $notepad.HasExited) { $notepad.Kill() }
if ($failed) { exit 1 }
