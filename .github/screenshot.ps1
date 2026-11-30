# Starts the dock over a colourful full-screen window, saves a picture of
# the screen as dock.png and fails if the dock did not stay running.
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$program = 'target\release\beautiful-taskbar.exe'
$screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds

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

# The glass needs Windows' transparency effects, which a build machine may
# have switched off.
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize'
if (-not (Test-Path $key)) { New-Item $key -Force | Out-Null }
Write-Output "Windows $([Environment]::OSVersion.Version), graphics: $((Get-CimInstance Win32_VideoController).Name -join ', ')"
Write-Output "transparency effects were: $((Get-ItemProperty $key).EnableTransparency)"
Set-ItemProperty $key EnableTransparency 1 -Type DWord
Add-Type -Namespace Native -Name User -MemberDefinition '[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr SendMessageTimeout(IntPtr window, uint message, UIntPtr wide, string text, uint flags, uint wait, out UIntPtr result);'
$result = [UIntPtr]::Zero
[Native.User]::SendMessageTimeout([IntPtr]0xffff, 0x1a, [UIntPtr]::Zero, 'ImmersiveColorSet', 2, 2000, [ref]$result) | Out-Null
Start-Sleep -Seconds 1

$behind = New-Object System.Windows.Forms.Form
$behind.FormBorderStyle = 'None'
$behind.StartPosition = 'Manual'
$behind.Bounds = $screen
$behind.BackgroundImage = $picture
$behind.Show()
[System.Windows.Forms.Application]::DoEvents()

$dock = Start-Process -FilePath $program -PassThru
for ($wait = 0; $wait -lt 40; $wait++) {
    Start-Sleep -Milliseconds 100
    [System.Windows.Forms.Application]::DoEvents()
}

$shot = New-Object System.Drawing.Bitmap $screen.Width, $screen.Height
[System.Drawing.Graphics]::FromImage($shot).CopyFromScreen($screen.Location, [System.Drawing.Point]::Empty, $screen.Size)
$shot.Save('dock.png')
Write-Output "screen: $($screen.Width) x $($screen.Height)"

if ($dock.HasExited) {
    Write-Output "the dock quit with code $($dock.ExitCode)"
    Get-ChildItem target\release\*-error.txt | ForEach-Object { Get-Content $_ }
    exit 1
}
$dock.Refresh()
Write-Output ('after 4 seconds: {0:N1} MB of memory, {1:N0} ms of processor time' -f ($dock.WorkingSet64 / 1MB), $dock.TotalProcessorTime.TotalMilliseconds)
$dock.Kill()
