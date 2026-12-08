# Pathway to Glory: Reforged - setup launcher (Windows PowerShell 5.1+, no extra modules).
# Started by Launcher.exe (or Launcher.bat in a fresh source checkout) in the root folder. Steps:
#   1. pick the original game data (data.pak, a folder that contains it, or a .zip backup)
#   2. build the game (installs Rust on request) into <repo>\game\
#   3. optionally generate the HD textures with Real-ESRGAN (resumable)
#   4. play
# Nothing from the original game is ever uploaded or published; everything stays on this PC.

Set-StrictMode -Version 2
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.IO.Compression.FileSystem
# When started from Launcher.bat, hide the PowerShell console so only the launcher window shows.
Add-Type -Namespace PtgLauncher -Name Native -MemberDefinition @'
[DllImport("kernel32.dll")] public static extern System.IntPtr GetConsoleWindow();
[DllImport("user32.dll")] public static extern bool ShowWindow(System.IntPtr hWnd, int nCmdShow);
'@
$consoleWnd = [PtgLauncher.Native]::GetConsoleWindow()
if ($consoleWnd -ne [System.IntPtr]::Zero) { [void][PtgLauncher.Native]::ShowWindow($consoleWnd, 0) }
[System.Windows.Forms.Application]::EnableVisualStyles()
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$Root      = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$SrcDir    = Join-Path $Root 'ptg_reforged'
$GameDir   = Join-Path $Root 'game'
$PakDest   = Join-Path $GameDir 'system\apps\6r72\data.pak'
$GameExe   = Join-Path $GameDir 'PathwayToGloryReforged.exe'
$HdDir     = Join-Path $GameDir 'assets_hd\overrides'
# The game also looks one folder above its own (repository root), so reuse data that is already there.
$RootPak   = Join-Path $Root 'system\apps\6r72\data.pak'
if (Test-Path (Join-Path $Root 'assets_hd')) { $HdDir = Join-Path $Root 'assets_hd\overrides' }
$EsrDir    = Join-Path $Root 'tools\realesrgan'
$EsrExe    = Join-Path $EsrDir 'realesrgan-ncnn-vulkan.exe'
$EsrUrl    = 'https://github.com/xinntao/Real-ESRGAN/releases/download/v0.2.5.0/realesrgan-ncnn-vulkan-20220424-windows.zip'
$EsrSha256 = 'ABC02804E17982A3BE33675E4D471E91EA374E65B70167ABC09E31ACB412802D'
$RustupUrl = 'https://win.rustup.rs/x86_64'
$LogFile   = Join-Path $env:TEMP 'ptg_reforged_launcher_task.log'
# Release downloads ship a prebuilt game\PathwayToGloryReforged.exe and no source code.
$HasSource = Test-Path (Join-Path $SrcDir 'Cargo.toml')

# ---------------------------------------------------------------- helpers

function Get-CargoPath {
    $cmd = Get-Command cargo.exe -ErrorAction SilentlyContinue
    if ($cmd) { return $cmd.Source }
    $p = Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe'
    if (Test-Path $p) { return $p }
    return $null
}

function Test-PakHeader([string]$path) {
    # data.pak: u32 data start, u32 entry count, then count * 17-byte entries.
    try {
        $fs = [System.IO.File]::OpenRead($path)
        try {
            if ($fs.Length -lt 1024) { return $false }
            $br = New-Object System.IO.BinaryReader($fs)
            [void]$br.ReadUInt32()
            $count = $br.ReadUInt32()
            return ($count -gt 100 -and $count -lt 1000000 -and (8 + [int64]$count * 17) -lt $fs.Length)
        } finally { $fs.Dispose() }
    } catch { return $false }
}

function Format-Size([int64]$b) { '{0:N0} MB' -f ($b / 1MB) }

function Get-PakPath {
    if (Test-Path -LiteralPath $PakDest) { return $PakDest }
    if (Test-Path -LiteralPath $RootPak) { return $RootPak }
    return $null
}

# ---------------------------------------------------------------- UI

$C_BG    = [System.Drawing.Color]::FromArgb(30, 32, 24)
$C_PANEL = [System.Drawing.Color]::FromArgb(44, 46, 36)
$C_GOLD  = [System.Drawing.Color]::FromArgb(214, 176, 67)
$C_TEXT  = [System.Drawing.Color]::FromArgb(226, 220, 200)
$C_OK    = [System.Drawing.Color]::FromArgb(130, 200, 110)
$C_WARN  = [System.Drawing.Color]::FromArgb(230, 170, 80)
$C_ERR   = [System.Drawing.Color]::FromArgb(235, 110, 90)

$form = New-Object System.Windows.Forms.Form
$form.Text = 'Pathway to Glory: Reforged - Launcher'
foreach ($iconSource in @($env:PTG_LAUNCHER_EXE, (Join-Path $Root 'Launcher.exe'), $GameExe)) {
    if ($iconSource -and (Test-Path -LiteralPath $iconSource)) {
        try { $form.Icon = [System.Drawing.Icon]::ExtractAssociatedIcon($iconSource); break } catch { }
    }
}
$form.ClientSize = New-Object System.Drawing.Size(780, 640)
$form.StartPosition = 'CenterScreen'
$form.FormBorderStyle = 'FixedSingle'
$form.MaximizeBox = $false
$form.BackColor = $C_BG
$form.ForeColor = $C_TEXT
$form.Font = New-Object System.Drawing.Font('Segoe UI', 9.5)

$title = New-Object System.Windows.Forms.Label
$title.Text = 'PATHWAY TO GLORY: REFORGED'
$title.Font = New-Object System.Drawing.Font('Segoe UI', 18, [System.Drawing.FontStyle]::Bold)
$title.ForeColor = $C_GOLD
$title.AutoSize = $true
$title.Location = New-Object System.Drawing.Point(20, 14)
$form.Controls.Add($title)

$subtitle = New-Object System.Windows.Forms.Label
$subtitle.Text = 'Set up the game from your own copy of the original N-Gage files. Everything stays on this PC.'
$subtitle.AutoSize = $true
$subtitle.Location = New-Object System.Drawing.Point(23, 52)
$form.Controls.Add($subtitle)

function New-Step([int]$y, [string]$heading, [string]$hint) {
    $p = New-Object System.Windows.Forms.Panel
    $p.Location = New-Object System.Drawing.Point(20, $y)
    $p.Size = New-Object System.Drawing.Size(740, 82)
    $p.BackColor = $C_PANEL
    $h = New-Object System.Windows.Forms.Label
    $h.Text = $heading
    $h.Font = New-Object System.Drawing.Font('Segoe UI', 11, [System.Drawing.FontStyle]::Bold)
    $h.ForeColor = $C_GOLD
    $h.AutoSize = $true
    $h.Location = New-Object System.Drawing.Point(12, 8)
    $p.Controls.Add($h)
    $d = New-Object System.Windows.Forms.Label
    $d.Text = $hint
    $d.AutoSize = $false
    $d.Size = New-Object System.Drawing.Size(500, 20)
    $d.Location = New-Object System.Drawing.Point(14, 33)
    $p.Controls.Add($d)
    $s = New-Object System.Windows.Forms.Label
    $s.AutoSize = $false
    $s.Size = New-Object System.Drawing.Size(500, 20)
    $s.Location = New-Object System.Drawing.Point(14, 55)
    $p.Controls.Add($s)
    $form.Controls.Add($p)
    return @{ Panel = $p; Status = $s }
}

function New-Button($panel, [string]$text, [int]$x, [int]$w) {
    $b = New-Object System.Windows.Forms.Button
    $b.Text = $text
    $b.Location = New-Object System.Drawing.Point($x, 22)
    $b.Size = New-Object System.Drawing.Size($w, 38)
    $b.FlatStyle = 'Flat'
    $b.FlatAppearance.BorderColor = $C_GOLD
    $b.BackColor = [System.Drawing.Color]::FromArgb(62, 60, 44)
    $b.ForeColor = $C_TEXT
    $panel.Controls.Add($b)
    return $b
}

$s1 = New-Step 86  '1. Original game files' 'Your data.pak, a folder that contains it (e.g. an N-Gage card backup) or a .zip.'
$s2 = New-Step 176 '2. Build the game' 'Compiles the engine from source with Rust (first build takes a few minutes).'
$s3 = New-Step 266 '3. HD textures (optional)' 'Real-ESRGAN 4x: ~15-30 min on mid-range GPUs, hours on integrated graphics.'
$s4 = New-Step 356 '4. Play' 'Starts the game. Saves are kept in the game folder.'

$btnPak    = New-Button $s1.Panel 'Choose file...'   520 100
$btnFolder = New-Button $s1.Panel 'Choose folder...' 626 104
$btnBuild  = New-Button $s2.Panel 'Build'            626 104
$btnHd     = New-Button $s3.Panel 'Generate'         520 100
$btnStop   = New-Button $s3.Panel 'Stop'             626 104
$btnPlay   = New-Button $s4.Panel 'PLAY'             626 104
$btnPlay.Font = New-Object System.Drawing.Font('Segoe UI', 11, [System.Drawing.FontStyle]::Bold)
$btnPlay.ForeColor = $C_GOLD
$btnStop.Enabled = $false
if (-not $HasSource) {
    $btnBuild.Visible = $false
    $s2.Panel.Controls[0].Text = '2. Game executable'
    $s2.Panel.Controls[1].Text = 'The game comes already compiled in this download; nothing to build.'
}

$progress = New-Object System.Windows.Forms.ProgressBar
$progress.Location = New-Object System.Drawing.Point(20, 448)
$progress.Size = New-Object System.Drawing.Size(740, 14)
$form.Controls.Add($progress)

$log = New-Object System.Windows.Forms.TextBox
$log.Multiline = $true
$log.ReadOnly = $true
$log.ScrollBars = 'Vertical'
$log.Location = New-Object System.Drawing.Point(20, 470)
$log.Size = New-Object System.Drawing.Size(740, 150)
$log.BackColor = [System.Drawing.Color]::FromArgb(18, 19, 14)
$log.ForeColor = $C_TEXT
$log.Font = New-Object System.Drawing.Font('Consolas', 8.5)
$form.Controls.Add($log)

function Write-Log([string]$line) {
    $log.AppendText($line + [Environment]::NewLine)
}

function Set-Status($step, [string]$text, $color) {
    $step.Status.Text = $text
    $step.Status.ForeColor = $color
}

# ---------------------------------------------------------------- background tasks
# One task at a time: a hidden cmd.exe writes to $LogFile; a timer tails it into the log box.

$script:task = $null
$script:taskOffset = 0
$script:taskDone = $null
$script:taskLine = $null

function Start-Task([string]$label, [string]$workDir, [string]$commandLine, [scriptblock]$onLine, [scriptblock]$onDone) {
    if ($script:task) { return }
    Set-Content -Path $LogFile -Value '' -Encoding ASCII
    $script:taskOffset = 0
    $script:taskLine = $onLine
    $script:taskDone = $onDone
    Write-Log ">> $label"
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $env:ComSpec
    $psi.Arguments = '/d /c "' + $commandLine + ' >> "' + $LogFile + '" 2>&1"'
    $psi.WorkingDirectory = $workDir
    $psi.UseShellExecute = $false
    $psi.CreateNoWindow = $true
    $script:task = [System.Diagnostics.Process]::Start($psi)
    Update-Buttons
}

function Read-TaskOutput {
    if (-not (Test-Path $LogFile)) { return }
    $fs = New-Object System.IO.FileStream($LogFile, 'Open', 'Read', 'ReadWrite')
    try {
        if ($fs.Length -le $script:taskOffset) { return }
        [void]$fs.Seek($script:taskOffset, 'Begin')
        $sr = New-Object System.IO.StreamReader($fs)
        $text = $sr.ReadToEnd()
        $cut = $text.LastIndexOf("`n")
        if ($cut -lt 0) { return }
        $chunk = $text.Substring(0, $cut + 1)
        $script:taskOffset += [System.Text.Encoding]::UTF8.GetByteCount($chunk)
        foreach ($raw in $chunk -split "`r?`n") {
            $line = $raw.TrimEnd()
            if ($line -eq '') { continue }
            $handled = $false
            if ($script:taskLine) { $handled = & $script:taskLine $line }
            if (-not $handled) { Write-Log $line }
        }
    } finally { $fs.Dispose() }
}

function Format-Remaining([double]$seconds) {
    if ($seconds -lt 60) { return 'less than a minute left' }
    $min = [int][Math]::Ceiling($seconds / 60)
    if ($min -lt 60) { return "about $min min left" }
    $h = [int][Math]::Floor($min / 60); $m = $min - 60 * $h
    if ($m -eq 0) { return "about $h h left" }
    return "about $h h $m min left"
}

# HD generation status: "Generating: done / total images (pct%) - <time estimate>". The estimate is
# recomputed after each batch from the Real-ESRGAN work done so far, and counts down in between.
function Update-HdStatus {
    if (-not $script:hdRunning -or -not $script:hdBase) { return }
    $tail = 'estimating time left...'
    if ($script:hdEtaEnd) {
        $tail = Format-Remaining (($script:hdEtaEnd - (Get-Date)).TotalSeconds)
    }
    Set-Status $s3 ($script:hdBase + ' - ' + $tail) $C_WARN
}

$timer = New-Object System.Windows.Forms.Timer
$timer.Interval = 400
$timer.Add_Tick({
    if (-not $script:task) { return }
    Read-TaskOutput
    Update-HdStatus
    if ($script:task.HasExited) {
        Read-TaskOutput
        $code = $script:task.ExitCode
        $done = $script:taskDone
        $script:task = $null
        $script:taskLine = $null
        $script:taskDone = $null
        if ($done) { & $done $code }
        Update-Buttons
    }
})
$timer.Start()

# ---------------------------------------------------------------- state

function Update-State {
    $pak = Get-PakPath
    if ($pak) {
        Set-Status $s1 ("Ready: " + $pak.Substring($Root.Length + 1) + " (" + (Format-Size (Get-Item -LiteralPath $pak).Length) + ")") $C_OK
    } else {
        Set-Status $s1 'Not set up yet.' $C_WARN
    }
    $cargo = Get-CargoPath
    if (-not $HasSource) {
        if (Test-Path $GameExe) { Set-Status $s2 'Included in this download (prebuilt).' $C_OK }
        else { Set-Status $s2 'Missing game\PathwayToGloryReforged.exe - please download the release again.' $C_ERR }
    } elseif (Test-Path $GameExe) {
        Set-Status $s2 ('Built: ' + (Get-Item $GameExe).LastWriteTime.ToString('yyyy-MM-dd HH:mm')) $C_OK
    } elseif ($cargo) {
        Set-Status $s2 'Not built yet. Rust is installed.' $C_WARN
    } else {
        Set-Status $s2 'Not built yet. Rust is not installed (the launcher can install it).' $C_WARN
    }
    if (Test-Path $HdDir) {
        $n = @(Get-ChildItem -Path $HdDir -Recurse -Filter *.png -ErrorAction SilentlyContinue).Count
        Set-Status $s3 ("$n HD images present (press Generate to complete or update).") $C_OK
    } else {
        Set-Status $s3 'Not generated. The game also runs without them (classic look).' $C_TEXT
    }
    if ((Test-Path $GameExe) -and (Get-PakPath)) {
        Set-Status $s4 'Ready.' $C_OK
    } else {
        if ($HasSource) { Set-Status $s4 'Complete steps 1 and 2 first.' $C_TEXT }
        else { Set-Status $s4 'Complete step 1 first.' $C_TEXT }
    }
}

function Update-Buttons {
    $busy = [bool]$script:task
    $btnPak.Enabled = -not $busy
    $btnFolder.Enabled = -not $busy
    $btnBuild.Enabled = -not $busy
    $btnHd.Enabled = (-not $busy) -and (Test-Path $GameExe) -and [bool](Get-PakPath)
    $btnStop.Enabled = $busy -and ($script:hdRunning)
    $btnPlay.Enabled = (-not $busy) -and (Test-Path $GameExe) -and [bool](Get-PakPath)
    $form.Cursor = if ($busy) { [System.Windows.Forms.Cursors]::AppStarting } else { [System.Windows.Forms.Cursors]::Default }
}
$script:hdRunning = $false

# ---------------------------------------------------------------- step 1: game data

function Test-DataWithGame([string]$path) {
    # Full check (archive readable, 14 missions, 26 maps) when the game is already built.
    if (-not (Test-Path $GameExe)) { return $true }
    $out = & $GameExe --check-data $path 2>&1 | Out-String
    Write-Log $out.Trim()
    return ($LASTEXITCODE -eq 0)
}

function Install-Pak([string]$source) {
    if (-not (Test-PakHeader $source)) {
        [System.Windows.Forms.MessageBox]::Show("This file is not a Pathway to Glory data.pak:`n$source", 'Game files', 'OK', 'Warning') | Out-Null
        return
    }
    if (-not (Test-DataWithGame $source)) {
        [System.Windows.Forms.MessageBox]::Show("This data.pak could not be read by the game (see the log).", 'Game files', 'OK', 'Warning') | Out-Null
        return
    }
    New-Item -ItemType Directory -Force -Path (Split-Path $PakDest) | Out-Null
    if ((Resolve-Path -LiteralPath $source).Path -ne $PakDest) {
        Write-Log "Copying $source -> $PakDest"
        Copy-Item -LiteralPath $source -Destination $PakDest -Force
    }
    Write-Log 'Game files ready.'
    Update-State; Update-Buttons
}

function Install-PakFromZip([string]$zipPath) {
    $zip = [System.IO.Compression.ZipFile]::OpenRead($zipPath)
    try {
        $entry = $zip.Entries | Where-Object { $_.Name -ieq 'data.pak' } |
            Sort-Object { if ($_.FullName -imatch '6r72[\\/]data\.pak$') { 0 } else { 1 } } | Select-Object -First 1
        if (-not $entry) {
            [System.Windows.Forms.MessageBox]::Show('No data.pak was found inside this .zip.', 'Game files', 'OK', 'Warning') | Out-Null
            return
        }
        $tmp = Join-Path $env:TEMP 'ptg_reforged_data.pak'
        Write-Log ("Extracting " + $entry.FullName + " from the backup...")
        [System.IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $tmp, $true)
    } finally { $zip.Dispose() }
    try { Install-Pak $tmp } finally { Remove-Item -LiteralPath $tmp -ErrorAction SilentlyContinue }
}

$btnPak.Add_Click({
    $dlg = New-Object System.Windows.Forms.OpenFileDialog
    $dlg.Title = 'Select data.pak (or a .zip backup that contains it)'
    $dlg.Filter = 'Pathway to Glory data (data.pak, *.zip)|data.pak;*.pak;*.zip|All files (*.*)|*.*'
    if ($dlg.ShowDialog($form) -ne 'OK') { return }
    if ($dlg.FileName -imatch '\.zip$') { Install-PakFromZip $dlg.FileName } else { Install-Pak $dlg.FileName }
})

$btnFolder.Add_Click({
    $dlg = New-Object System.Windows.Forms.FolderBrowserDialog
    $dlg.Description = 'Select the folder of your game backup (it is searched for system\apps\6r72\data.pak)'
    if ($dlg.ShowDialog($form) -ne 'OK') { return }
    Write-Log ("Searching " + $dlg.SelectedPath + " ...")
    $form.Cursor = [System.Windows.Forms.Cursors]::WaitCursor
    $found = Get-ChildItem -LiteralPath $dlg.SelectedPath -Recurse -Filter 'data.pak' -File -ErrorAction SilentlyContinue |
        Sort-Object { if ($_.FullName -imatch '6r72\\data\.pak$') { 0 } else { 1 } } | Select-Object -First 1
    $form.Cursor = [System.Windows.Forms.Cursors]::Default
    if (-not $found) {
        [System.Windows.Forms.MessageBox]::Show('No data.pak was found in that folder.', 'Game files', 'OK', 'Warning') | Out-Null
        return
    }
    Install-Pak $found.FullName
})

# ---------------------------------------------------------------- step 2: build

function Install-Rust {
    $answer = [System.Windows.Forms.MessageBox]::Show(
        "Rust is needed to build the game and is not installed.`n`nDownload and run the official installer (rustup) now?`nIt opens in its own window; if Visual Studio C++ build tools are missing, accept its offer to install them.",
        'Install Rust', 'YesNo', 'Question')
    if ($answer -ne 'Yes') { return $false }
    $setup = Join-Path $env:TEMP 'rustup-init.exe'
    Write-Log "Downloading $RustupUrl ..."
    try { Invoke-WebRequest -Uri $RustupUrl -OutFile $setup -UseBasicParsing }
    catch { Write-Log ("Download failed: " + $_.Exception.Message); return $false }
    Write-Log 'Running the Rust installer (follow the prompts in its window)...'
    $p = Start-Process -FilePath $setup -ArgumentList '--default-toolchain', 'stable', '--profile', 'minimal' -PassThru -Wait
    Write-Log ("Rust installer finished (exit code " + $p.ExitCode + ").")
    return [bool](Get-CargoPath)
}

$btnBuild.Add_Click({
    $cargo = Get-CargoPath
    if (-not $cargo) {
        if (-not (Install-Rust)) { Update-State; return }
        $cargo = Get-CargoPath
    }
    $progress.Style = 'Marquee'
    Start-Task 'Building the game (cargo build --release)...' $SrcDir ('"' + $cargo + '" build --release --color never') $null {
        param($code)
        $progress.Style = 'Blocks'; $progress.Value = 0
        $built = Join-Path $SrcDir 'target\release\ptg_reforged.exe'
        if ($code -eq 0 -and (Test-Path $built)) {
            New-Item -ItemType Directory -Force -Path $GameDir | Out-Null
            Copy-Item -LiteralPath $built -Destination $GameExe -Force
            $builtLauncher = Join-Path $SrcDir 'target\release\launcher.exe'
            if (Test-Path $builtLauncher) {
                try { Copy-Item -LiteralPath $builtLauncher -Destination (Join-Path $Root 'Launcher.exe') -Force } catch { }
            }
            Write-Log "Build finished: $GameExe"
            Write-Log 'Next time you can open the launcher with Launcher.exe.'
            $pak = Get-PakPath
            if ($pak) { [void](Test-DataWithGame $pak) }
        } else {
            Write-Log "Build failed (exit code $code). If the error mentions link.exe, install the Visual Studio C++ build tools and try again."
        }
        Update-State
    }
})

# ---------------------------------------------------------------- step 3: HD textures

function Install-RealEsrgan {
    if (Test-Path $EsrExe) { return $true }
    $zip = Join-Path $env:TEMP 'realesrgan-ncnn-vulkan.zip'
    Write-Log "Downloading Real-ESRGAN ncnn-vulkan (45 MB) from GitHub..."
    $form.Cursor = [System.Windows.Forms.Cursors]::WaitCursor
    try {
        Invoke-WebRequest -Uri $EsrUrl -OutFile $zip -UseBasicParsing
        $hash = (Get-FileHash -Path $zip -Algorithm SHA256).Hash
        if ($hash -ne $EsrSha256) { throw "checksum mismatch ($hash)" }
        New-Item -ItemType Directory -Force -Path $EsrDir | Out-Null
        $archive = [System.IO.Compression.ZipFile]::OpenRead($zip)
        try {
            foreach ($e in $archive.Entries) {
                if ($e.Name -eq '') { continue }
                $dest = Join-Path $EsrDir $e.FullName
                New-Item -ItemType Directory -Force -Path (Split-Path $dest) | Out-Null
                [System.IO.Compression.ZipFileExtensions]::ExtractToFile($e, $dest, $true)
            }
        } finally { $archive.Dispose() }
        Write-Log 'Real-ESRGAN ready.'
        return (Test-Path $EsrExe)
    } catch {
        Write-Log ("Real-ESRGAN download failed: " + $_.Exception.Message)
        return $false
    } finally {
        $form.Cursor = [System.Windows.Forms.Cursors]::Default
        Remove-Item -LiteralPath $zip -ErrorAction SilentlyContinue
    }
}

$btnHd.Add_Click({
    if (-not (Install-RealEsrgan)) { return }
    $script:hdRunning = $true
    $script:hdStart = Get-Date
    $script:hdBase = $null
    $script:hdEtaEnd = $null
    $script:hdWork0 = $null
    $progress.Style = 'Blocks'; $progress.Value = 0
    $cmd = '"' + $GameExe + '" --generate-hd --realesrgan "' + $EsrDir + '" --out "' + $HdDir + '"'
    Start-Task 'Generating HD textures (can be stopped and resumed at any time)...' $GameDir $cmd {
        param($line)
        if ($line -match '^PROGRESS (\d+) (\d+)(?: (\d+) (\d+))?$') {
            $done = [int]$Matches[1]; $total = [int]$Matches[2]
            $workDone = [double]$done; $workTotal = [double]$total
            if ($Matches[3]) { $workDone = [double]$Matches[3]; $workTotal = [double]$Matches[4] }
            if ($total -gt 0 -and $workTotal -gt 0) {
                $progress.Value = [Math]::Min(100, [int](100 * $workDone / $workTotal))
                $script:hdBase = "Generating: $done / $total images (" + $progress.Value + '%)'
                $now = Get-Date
                if ($null -eq $script:hdWork0) {
                    # First line: what was already done before this run (resume); time starts here.
                    $script:hdWork0 = $workDone; $script:hdT0 = $now
                } else {
                    $elapsed = ($now - $script:hdT0).TotalSeconds
                    $rate = ($workDone - $script:hdWork0) / [Math]::Max(1, $elapsed)
                    if ($rate -gt 0) { $script:hdEtaEnd = $now.AddSeconds(($workTotal - $workDone) / $rate) }
                }
                Update-HdStatus
            }
            return $true
        }
        return ($line -match '^HD pipeline:')
    } {
        param($code)
        $script:hdRunning = $false
        if ($code -eq 0) { $progress.Value = 100; Write-Log 'HD textures complete.' }
        else { Write-Log "HD generation stopped (exit code $code). Press Generate to resume." }
        Update-State
    }
})

$btnStop.Add_Click({
    if ($script:task -and -not $script:task.HasExited) {
        Write-Log 'Stopping... (finished images are kept)'
        Start-Process -FilePath 'taskkill.exe' -ArgumentList '/PID', $script:task.Id, '/T', '/F' -WindowStyle Hidden -Wait
    }
})

# ---------------------------------------------------------------- step 4: play

$btnPlay.Add_Click({
    Start-Process -FilePath $GameExe -WorkingDirectory $GameDir
})

$form.Add_FormClosing({
    param($sender, $e)
    if ($script:task -and -not $script:task.HasExited) {
        $r = [System.Windows.Forms.MessageBox]::Show('A task is still running. Stop it and close?', 'Launcher', 'YesNo', 'Question')
        if ($r -ne 'Yes') { $e.Cancel = $true; return }
        Start-Process -FilePath 'taskkill.exe' -ArgumentList '/PID', $script:task.Id, '/T', '/F' -WindowStyle Hidden -Wait
    }
})

Update-State
Update-Buttons
Write-Log "Game folder: $GameDir"
if ($env:PTG_LAUNCHER_AUTO) {
    # Dev: press the given step buttons in order (e.g. "build,hd"), wait for each, save the log and exit.
    $form.Show()
    foreach ($step in $env:PTG_LAUNCHER_AUTO.Split(',')) {
        switch ($step) { 'build' { $btnBuild.PerformClick() } 'hd' { $btnHd.PerformClick() } }
        do { [System.Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 100 } while ($script:task)
        [System.Windows.Forms.Application]::DoEvents()
    }
    if ($env:PTG_LAUNCHER_AUTOLOG) { Set-Content -Path $env:PTG_LAUNCHER_AUTOLOG -Value $log.Text -Encoding UTF8 }
}
if ($env:PTG_LAUNCHER_SNAPSHOT) {
    # Dev: render the window to a PNG and exit (used for docs and checks).
    $form.Show()
    [System.Windows.Forms.Application]::DoEvents()
    $bmp = New-Object System.Drawing.Bitmap($form.Width, $form.Height)
    $form.DrawToBitmap($bmp, (New-Object System.Drawing.Rectangle(0, 0, $form.Width, $form.Height)))
    $bmp.Save($env:PTG_LAUNCHER_SNAPSHOT, [System.Drawing.Imaging.ImageFormat]::Png)
    $form.Close()
    return
}
[void]$form.ShowDialog()
