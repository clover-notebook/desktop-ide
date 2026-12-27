# Installs the app like a person would, runs a program in it, and removes it again.
#   packaging\windows\try.ps1 setup.exe folder-for-pictures
param([string]$Setup, [string]$Pictures)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing

function Assert($Condition, [string]$Message) {
    if (-not $Condition) { throw $Message }
    Write-Host "ok: $Message"
}
function Picture([string]$Name) {
    $area = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $image = New-Object System.Drawing.Bitmap $area.Width, $area.Height
    $graphics = [System.Drawing.Graphics]::FromImage($image)
    $graphics.CopyFromScreen($area.Location, [System.Drawing.Point]::Empty, $area.Size)
    $image.Save((Join-Path $Pictures "$Name.png"))
}
function Wait-Until([scriptblock]$Condition, [int]$Seconds) {
    for ($i = 0; $i -lt $Seconds * 2; $i++) {
        if (& $Condition) { return $true }
        Start-Sleep -Milliseconds 500
    }
    return $false
}
New-Item -ItemType Directory -Force $Pictures | Out-Null
$Pictures = (Resolve-Path $Pictures).Path

# Only the compiler inside the app may be found.
$env:PATH = "$env:SystemRoot\System32;$env:SystemRoot"
Remove-Item Env:CLOVER_TOOLCHAIN -ErrorAction SilentlyContinue

$log = Join-Path $Pictures 'setup.log'
$started = Get-Date
$install = Start-Process $Setup "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /CURRENTUSER /LOG=`"$log`"" -PassThru -Wait
Assert ($install.ExitCode -eq 0) "the installer ends well, after $([int]((Get-Date) - $started).TotalSeconds) s"
$folder = "$env:LOCALAPPDATA\Programs\Clover Notebook"
$program = "$folder\clover-notebook.exe"
Assert (Test-Path $program) 'the program is there'
Assert (Test-Path "$folder\licenses.html") 'the licenses are there'
Assert ((Get-Item $program).VersionInfo.ProductName -eq 'Clover Notebook') 'the program has its name'
$size = (Get-ChildItem $folder -Recurse | Measure-Object Length -Sum).Sum / 1MB
Write-Host "Setup: $([int]((Get-Item $Setup).Length / 1MB)) MB, installed: $([int]$size) MB"

# A project with C++ and C, in a folder with a space and an accent.
$project = Join-Path $env:TEMP "Clover $([char]0xE9)t$([char]0xE9)"
New-Item -ItemType Directory -Force $project | Out-Null
Copy-Item "$PSScriptRoot\..\example\*" $project

& "$folder\toolchain\bin\lldb-dap.exe" --version | Out-Null
Assert ($LASTEXITCODE -eq 0) 'the debugger starts'

# The safe box, as the app uses it.
$box = "$folder\safe-box\clover-box.exe"
Copy-Item "$PSScriptRoot\boxed.cpp" $project
Push-Location $project
$started = Get-Date
& $box c++ -std=c++23 -g -c "$project\boxed.cpp" -o "$project\boxed.o"
Assert ($LASTEXITCODE -eq 0) "the safe box compiles, after $([int]((Get-Date) - $started).TotalMilliseconds) ms"
& $box c++ "$project\boxed.o" -o "$project\boxed.wasm"
Assert ($LASTEXITCODE -eq 0) 'the safe box links'
$text = & $box run "$project\boxed.wasm" 7
Assert ($LASTEXITCODE -eq 3) 'the exit code of a program in the safe box arrives'
Assert ("$text" -eq 'caught 7, outside 0') "the program in the safe box says: $text"
Assert ((Get-Content boxed.txt) -eq '49') 'it can write in its folder'
Pop-Location
Remove-Item "$project\boxed.*"
$size = (Get-ChildItem "$folder\safe-box" -Recurse | Measure-Object Length -Sum).Sum / 1MB
Write-Host "Safe box: $([int]$size) MB"

$app = Start-Process $program "`"$project\main.cpp`"" -PassThru
Assert (Wait-Until { $app.Refresh(); $app.MainWindowHandle -ne 0 } 60) 'the window opens'
Start-Sleep 5
Picture '1-open'
$keys = New-Object -ComObject WScript.Shell
[void]$keys.AppActivate($app.Id)
$keys.SendKeys('^{F5}')
Start-Sleep 3
Picture '2-trust'
$keys.SendKeys('{ENTER}')
$ran = Wait-Until { Get-ChildItem $project -Recurse -Filter result.txt } 90
Start-Sleep 3
Picture '3-ran'
Assert $ran 'the program was built and ran'
$result = Get-ChildItem $project -Recurse -Filter result.txt | Select-Object -First 1
Assert ((Get-Content $result.FullName) -eq '55') 'the result is right'
Assert (-not $app.HasExited) 'the app is still open'
[void]$app.CloseMainWindow()
Assert ($app.WaitForExit(20000)) 'the app closes'

$uninstall = Start-Process "$folder\unins000.exe" '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART' -PassThru -Wait
Assert ($uninstall.ExitCode -eq 0) 'the uninstaller ends well'
# It removes itself a moment after it ended.
Assert (Wait-Until { -not (Test-Path $folder) } 20) 'nothing is left of the app'
Assert (Test-Path "$env:APPDATA\Clover Notebook") 'the settings of the person stay'
Assert (Test-Path "$project\main.cpp") 'the project stays'

# Without this, the exit code of the program in the safe box would be the one of this script.
exit 0
