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

# With the names of variables in it, which have to stay.
function Get-UserPath { (Get-Item 'HKCU:\Environment').GetValue('Path', '', 'DoNotExpandEnvironmentNames') }
$path_before = Get-UserPath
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

# In a terminal, from another folder.
Assert ((Get-UserPath).TrimEnd(';').EndsWith(";$folder") -or (Get-UserPath) -eq $folder) 'terminals find the command'
$work = Join-Path $env:TEMP 'terminal'
New-Item -ItemType Directory -Force $work | Out-Null
Push-Location $work
& "$folder\clover.exe" run "$project\main.cpp"
Assert ($LASTEXITCODE -eq 0) 'a terminal builds and runs a program'
Assert ((Get-Content result.txt) -eq '55') 'its result is right'
Pop-Location

& "$folder\toolchain\bin\lldb-dap.exe" --version | Out-Null
Assert ($LASTEXITCODE -eq 0) 'the debugger starts'

foreach ($tool in 'cmake', 'ninja') {
    & (Get-Item "$folder\build-tools\$tool-*\bin\$tool.exe").FullName --version | Out-Null
    Assert ($LASTEXITCODE -eq 0) "it has $tool"
}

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

# Opens the app, runs the project in it and closes it.
function Try-App([string]$Program, [string]$Name, [switch]$IsNew) {
    Get-ChildItem $project -Recurse -Filter result.txt | Remove-Item
    $app = Start-Process $Program "`"$project\main.cpp`"" -PassThru
    Assert (Wait-Until { $app.Refresh(); $app.MainWindowHandle -ne 0 } 60) 'the window opens'
    Start-Sleep 5
    Picture "$Name-open"
    $keys = New-Object -ComObject WScript.Shell
    [void]$keys.AppActivate($app.Id)
    $keys.SendKeys('^{F5}')
    if ($IsNew) {
        Start-Sleep 3
        Picture "$Name-trust"
        $keys.SendKeys('{ENTER}')
    }
    $ran = Wait-Until { Get-ChildItem $project -Recurse -Filter result.txt } 90
    Start-Sleep 3
    Picture "$Name-ran"
    Assert $ran 'the program was built and ran'
    $result = Get-ChildItem $project -Recurse -Filter result.txt | Select-Object -First 1
    Assert ((Get-Content $result.FullName) -eq '55') 'the result is right'
    Assert (-not $app.HasExited) 'the app is still open'
    [void]$app.CloseMainWindow()
    Assert ($app.WaitForExit(20000)) 'the app closes'
}
Try-App $program '1' -IsNew

# The way a browser opens a link to code. The app asks where the code should be.
Start-Process 'clover-notebook://open#name=clicked.c&code=aW50IG1haW4odm9pZCkgeyByZXR1cm4gMDsgfQo'
$running = { Get-Process clover-notebook -ErrorAction SilentlyContinue | Where-Object MainWindowHandle -ne 0 }
Assert (Wait-Until $running 60) 'a link opens the window'
Start-Sleep 5
Picture '1-link'
$app = & $running | Select-Object -First 1
$keys = New-Object -ComObject WScript.Shell
[void]$keys.AppActivate($app.Id)
$keys.SendKeys('{ENTER}')
Assert (Wait-Until { Test-Path "$HOME\Clover Notebook\clicked\clicked.c" } 20) 'the code of a link is there'
Start-Sleep 2
Picture '1-link-opened'
[void]$app.CloseMainWindow()
Assert ($app.WaitForExit(20000)) 'the app closes again'

$uninstall = Start-Process "$folder\unins000.exe" '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART' -PassThru -Wait
Assert ($uninstall.ExitCode -eq 0) 'the uninstaller ends well'
# It removes itself a moment after it ended.
Assert (Wait-Until { -not (Test-Path $folder) } 20) 'nothing is left of the app'
Assert (-not (Test-Path 'HKCU:\Software\Classes\clover-notebook')) 'links no longer lead to it'
Assert ((Get-UserPath).Trim(';') -eq $path_before.Trim(';')) 'terminals have the folders from before'
Assert (Test-Path "$env:APPDATA\Clover Notebook") 'the settings of the person stay'
Assert (Test-Path "$project\main.cpp") 'the project stays'

# People can choose any folder on any disk.
$disk = Get-PSDrive -PSProvider FileSystem |
    Where-Object { $_.Root -ne "$env:SystemDrive\" -and $_.Free -gt 2GB } | Select-Object -First 1
$disk = if ($disk) { $disk.Root } else {
    $stand_in = Join-Path $env:TEMP 'other disk'
    New-Item -ItemType Directory -Force $stand_in | Out-Null
    subst W: $stand_in
    'W:\'
}
$folder = "${disk}Clover $([char]0xE9)t$([char]0xE9)\Clover Notebook"
$log = Join-Path $Pictures 'setup-elsewhere.log'
$install = Start-Process $Setup "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /CURRENTUSER /DIR=`"$folder`" /LOG=`"$log`"" -PassThru -Wait
Assert ($install.ExitCode -eq 0) "the installer ends well in $folder"
Assert (Test-Path "$folder\toolchain\bin\clang.exe") 'the compiler is there too'
Assert (-not (Test-Path "$env:LOCALAPPDATA\Programs\Clover Notebook")) 'nothing is in the usual folder'
Try-App "$folder\clover-notebook.exe" '2'
$uninstall = Start-Process "$folder\unins000.exe" '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART' -PassThru -Wait
Assert ($uninstall.ExitCode -eq 0) 'the uninstaller ends well there'
Assert (Wait-Until { -not (Test-Path $folder) } 20) 'nothing is left of the app there'

# Without this, the exit code of the program in the safe box would be the one of this script.
exit 0
