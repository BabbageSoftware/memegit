<#
.SYNOPSIS
    GitPerseus's Windows bench: reports the prerequisites, then checks, lints, tests and builds
    the workspace one step at a time, and writes everything to one log file.

.DESCRIPTION
    Run it from the repository root (or from any folder, with the script's path):

        powershell -ExecutionPolicy Bypass -File scripts\windows\check.ps1

    Every step runs even when an earlier one failed, so one run tells as much as it can. A
    step is skipped only when it cannot run at all (cargo missing, node_modules missing): its
    line then says "skipped: needs ...". The full output of every step goes to
    target\windows-check.log (UTF-8); the console shows one line per step and a summary at
    the end with each step's result and time, the test counts, and the log's path.

    Steps, in order (the name is what -Only takes):
      prerequisites      Windows, Git, Rust, the MSVC linker, Node and npm, WebView2, disk,
                         long paths, line endings, the app icon. Reported, never fatal.
      npm-ci             npm ci (only when node_modules is missing, or with -Install)
      check-askpass      cargo check --locked --keep-going -p perseus-askpass
      check-core         cargo check --locked --keep-going -p perseus-core
      check-app          cargo check --locked --keep-going -p perseus
      check-all-targets  cargo check --locked --keep-going --workspace --all-targets
      clippy             cargo clippy --locked --keep-going --workspace --all-targets -- -D warnings
      tsc                node node_modules\typescript\bin\tsc --noEmit
      vitest             node node_modules\vitest\vitest.mjs run
      vite-build         node node_modules\vite\bin\vite.js build
      test-core          cargo test --locked --workspace --exclude perseus --no-fail-fast
      test-app           cargo test --locked -p perseus --no-fail-fast
      build-app          cargo build --locked -p perseus
      bundle             node node_modules\@tauri-apps\cli\tauri.js build (only with -Bundle)
                         then node scripts\check-windows-exe.mjs on the built perseus.exe

    The three last cargo steps print compiler messages in the short form: the check steps
    before them have already printed any error in full. The interface tools run through node
    with the file that node_modules\.bin's shims run, so no .cmd shim is involved.

    The script needs no administrator rights and changes no Git or system setting. While it
    runs it sets CARGO_TERM_COLOR=never, NO_COLOR=1, RUST_BACKTRACE=1 and
    RUSTUP_AUTO_INSTALL=0 (a missing toolchain is reported instead of downloaded), and puts
    their old values back at the end. Run it only with the -File line above; do not
    dot-source it. It contacts nothing itself; cargo and npm fetch from crates.io and npm's
    registry. Only -Bundle reaches further: tauri build downloads NSIS and Tauri's NSIS
    plugin (nsis_tauri_utils) from GitHub when they are missing (NSIS_PATH or PATH). The
    previous log is kept as target\windows-check.prev.log (when it cannot be moved, this run
    writes target\windows-check.<date-time>.log and says so). A step's start and end lines in
    the log carry the clock time; watch a run with
    Get-Content target\windows-check.log -Wait -Tail 20 in a second window. It writes only
    under target\, and through the tools it runs:
    npm ci replaces node_modules\, vite build writes dist\, the app's build script writes
    src-tauri\binaries\ and src-tauri\gen\.

    Ctrl+C still prints the summary of the steps that ran. Exit status: 0 when every step
    that ran passed and none was skipped for a missing tool; 1 otherwise; 2 for an unknown
    -Only name, when the script is not run as a file, or when the log could not be opened
    (the run then goes on with everything on the console).

.PARAMETER Install
    Run npm ci even when node_modules exists.

.PARAMETER SkipTests
    Leave out test-core and test-app.

.PARAMETER Bundle
    Also run tauri build, which builds the NSIS installer, print the installer's path, and
    check the built perseus.exe's stack (scripts\check-windows-exe.mjs): a failure fails the
    bundle step.

.PARAMETER Only
    Run the prerequisites and this one step.
#>
[CmdletBinding()]
param(
    [switch]$Install,
    [switch]$SkipTests,
    [switch]$Bundle,
    [string]$Only = ''
)

# Native programs write to stderr in normal operation (cargo's progress lines): with 'Stop',
# PowerShell 5.1 would turn the first such line into a terminating error.
$ErrorActionPreference = 'Continue'

# Pasted into a console, or run by a host that sets no $PSScriptRoot: no root to work from.
if (-not $PSScriptRoot) {
    [Console]::WriteLine('check.ps1: run it as a file: powershell -ExecutionPolicy Bypass -File scripts\windows\check.ps1')
    exit 2
}

$Root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$TargetDir = Join-Path $Root 'target'
$LogPath = Join-Path $TargetDir 'windows-check.log'
$StepNames = @(
    'prerequisites', 'npm-ci', 'check-askpass', 'check-core', 'check-app', 'check-all-targets',
    'clippy', 'tsc', 'vitest', 'vite-build', 'test-core', 'test-app', 'build-app', 'bundle'
)

if (($Only -ne '') -and ($StepNames -notcontains $Only)) {
    [Console]::WriteLine(("check.ps1: unknown step '{0}'. Steps: {1}" -f $Only, ($StepNames -join ', ')))
    exit 2
}

if (-not (Test-Path -LiteralPath $TargetDir)) {
    New-Item -ItemType Directory -Path $TargetDir | Out-Null
}
# One generation of the previous log is kept, so an -Only rerun does not erase a full run.
# When the previous log cannot be moved (held open by another program), this run writes a
# time-stamped log instead, and says which. When no log can be opened at all (a read-only
# folder), the run goes on with everything on the console, and exits 2.
# Everything the script prints goes through [Console]::WriteLine, which, unlike Write-Host,
# does not depend on the pipeline: it still prints while Ctrl+C stops the run.
$Utf8NoBom = New-Object System.Text.UTF8Encoding -ArgumentList $false
$script:Log = $null
$script:LogError = $null
$script:LogNote = $null
try {
    if (Test-Path -LiteralPath $LogPath) {
        Move-Item -LiteralPath $LogPath -Destination (Join-Path $TargetDir 'windows-check.prev.log') -Force -ErrorAction Stop
    }
} catch {
    $script:LogNote = 'the previous log could not be kept ({0}), so this run wrote a new file' -f $_.Exception.Message
    $LogPath = Join-Path $TargetDir ('windows-check.{0}.log' -f (Get-Date -Format 'yyyyMMdd-HHmmss'))
    [Console]::WriteLine(('check.ps1: {0}: {1}' -f $script:LogNote, $LogPath))
}
try {
    $script:Log = New-Object System.IO.StreamWriter -ArgumentList $LogPath, $false, $Utf8NoBom
    $script:Log.AutoFlush = $true
} catch {
    $script:Log = $null
    $script:LogError = $_.Exception.Message
    [Console]::WriteLine(('check.ps1: could not open the log {0}: {1}' -f $LogPath, $script:LogError))
    [Console]::WriteLine('check.ps1: everything goes to the console instead; copy it from there.')
}
$script:Summarised = $false
$script:ExitCode = 0

$script:Results = New-Object System.Collections.Generic.List[object]
$script:CargoResults = New-Object System.Collections.Generic.List[string]
$script:VitestResults = New-Object System.Collections.Generic.List[string]
$script:PrereqProblems = 0
$script:Have = @{ cargo = $false; node = $false; npm = $false; node_modules = $false }

# What a step that cannot run says it needs, by the name in its Needs list.
$NeedText = @{
    cargo        = 'cargo (see prerequisites)'
    node         = 'node (see prerequisites)'
    npm          = 'npm (see prerequisites)'
    node_modules = 'npm-ci (node_modules is missing)'
}

# ---------------------------------------------------------------------------------------
# Output

# Writes one line to the log only (to the console when the log could not be opened).
function Write-Log {
    param([string]$Text)
    if ($null -ne $script:Log) {
        $script:Log.WriteLine($Text)
    } else {
        [Console]::WriteLine($Text)
    }
}

# Writes one line to the log, then to the console.
function Write-Both {
    param([string]$Text)
    if ($null -ne $script:Log) {
        $script:Log.WriteLine($Text)
    }
    [Console]::WriteLine($Text)
}

# The text of one item of a native program's merged output: a stderr line arrives as an
# ErrorRecord, whose message is the line.
function ConvertTo-Line {
    param($Item)
    if ($Item -is [System.Management.Automation.ErrorRecord]) {
        return $Item.Exception.Message
    }
    return [string]$Item
}

# ---------------------------------------------------------------------------------------
# Running programs

# The full path of a program found on PATH, or $null.
function Find-Program {
    param([string]$Name)
    $found = Get-Command -Name $Name -CommandType Application -ErrorAction SilentlyContinue |
        Select-Object -First 1
    if ($null -eq $found) {
        return $null
    }
    return $found.Path
}

# Runs a program and returns its exit code and its whole output (stdout and stderr) as one
# trimmed string; exit code -1 when it could not be started.
function Invoke-Capture {
    param([string]$Exe, [string[]]$Arguments)
    $lines = New-Object System.Collections.Generic.List[string]
    $code = -1
    try {
        & $Exe @Arguments 2>&1 | ForEach-Object { $lines.Add((ConvertTo-Line $_)) }
        $code = $LASTEXITCODE
    } catch {
        $lines.Add($_.Exception.Message)
    }
    $text = ($lines -join "`n").Trim()
    return New-Object PSObject -Property @{ Code = $code; Text = $text }
}

# The first line of a string ('' for none).
function Get-FirstLine {
    param([string]$Text)
    if ($null -eq $Text) {
        return ''
    }
    return ($Text -split "`n")[0].Trim()
}

# Runs a program with its output (stdout and stderr) written line by line to the log, and
# collects cargo's and vitest's test count lines. Returns the exit code, -1 when it could
# not be started.
function Invoke-Logged {
    param([string]$Exe, [string[]]$Arguments)
    $code = -1
    try {
        & $Exe @Arguments 2>&1 | ForEach-Object {
            $line = ConvertTo-Line $_
            Write-Log $line
            if ($line -match '^test result: ') {
                $script:CargoResults.Add($line)
            } elseif ($line -match '^\s*(Test Files|Tests)\s') {
                $script:VitestResults.Add($line.Trim())
            }
        }
        $code = $LASTEXITCODE
    } catch {
        Write-Log ('check.ps1: could not run {0}: {1}' -f $Exe, $_.Exception.Message)
        $code = -1
    }
    return $code
}

# Records one row of the summary. Failed rows make the exit status 1.
function Add-Result {
    param([string]$Name, [string]$Result, [double]$Seconds, [bool]$Failed)
    $row = New-Object PSObject -Property @{
        Name = $Name; Result = $Result; Seconds = $Seconds; Failed = $Failed
    }
    $script:Results.Add($row)
}

# ---------------------------------------------------------------------------------------
# Prerequisites

# Writes one prerequisite line. Any status but ok and info counts as a problem.
function Write-Prereq {
    param([string]$Status, [string]$What, [string]$Detail)
    Write-Both ('  {0,-9} {1,-20} {2}' -f $Status, $What, $Detail)
    if (($Status -ne 'ok') -and ($Status -ne 'info')) {
        $script:PrereqProblems = $script:PrereqProblems + 1
    }
}

# True when version $Have (three numbers) is at least $Need.
function Test-AtLeast {
    param([int[]]$Have, [int[]]$Need)
    for ($i = 0; $i -lt 3; $i++) {
        if ($Have[$i] -gt $Need[$i]) {
            return $true
        }
        if ($Have[$i] -lt $Need[$i]) {
            return $false
        }
    }
    return $true
}

# Whether Node version $Version (v1.2.3) meets $Range, a list of "^a.b.c" and ">=a.b.c"
# joined by "||": $true, $false, or $null when the range has another form.
function Test-NodeRange {
    param([string]$Version, [string]$Range)
    if ($Version -notmatch '^v?(\d+)\.(\d+)\.(\d+)') {
        return $null
    }
    $have = @([int]$Matches[1], [int]$Matches[2], [int]$Matches[3])
    foreach ($part in ($Range -split '\|\|')) {
        $p = $part.Trim()
        if ($p -match '^\^(\d+)\.(\d+)\.(\d+)$') {
            $need = @([int]$Matches[1], [int]$Matches[2], [int]$Matches[3])
            if (($have[0] -eq $need[0]) -and (Test-AtLeast $have $need)) {
                return $true
            }
        } elseif ($p -match '^>=\s*(\d+)\.(\d+)\.(\d+)$') {
            $need = @([int]$Matches[1], [int]$Matches[2], [int]$Matches[3])
            if (Test-AtLeast $have $need) {
                return $true
            }
        } else {
            return $null
        }
    }
    return $false
}

# The "engines.node" range of a package.json, or $null.
function Get-EnginesNode {
    param([string]$Path)
    if (-not (Test-Path -LiteralPath $Path)) {
        return $null
    }
    try {
        $json = Get-Content -LiteralPath $Path -Raw -Encoding UTF8 | ConvertFrom-Json
        return $json.engines.node
    } catch {
        return $null
    }
}

# A registry value, or $null.
function Get-RegistryValue {
    param([string]$Key, [string]$Name)
    $item = Get-ItemProperty -LiteralPath $Key -Name $Name -ErrorAction SilentlyContinue
    if ($null -eq $item) {
        return $null
    }
    return $item.$Name
}

# Cargo's target folder: CARGO_TARGET_DIR when set (a relative one is taken from the
# repository root, as cargo does from where it runs), else target\ in the repository.
function Get-CargoTargetDir {
    $dir = $env:CARGO_TARGET_DIR
    if (-not $dir) {
        return (Join-Path $Root 'target')
    }
    if (-not [System.IO.Path]::IsPathRooted($dir)) {
        return (Join-Path $Root $dir)
    }
    return $dir
}

# Runs one prerequisite probe; an error inside it is reported as one WARN line, and the
# other probes still run.
function Invoke-Probe {
    param([string]$What, [scriptblock]$Body)
    try {
        & $Body
    } catch {
        Write-Prereq 'WARN' $What ('check.ps1 error in this probe: ' + $_.Exception.Message)
    }
}

function Test-Prerequisites {
    Write-Both 'Prerequisites'

    # Windows and the processor.
    Invoke-Probe 'Windows' {
        $cv = 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion'
        $product = Get-RegistryValue $cv 'ProductName'
        $displayVersion = Get-RegistryValue $cv 'DisplayVersion'
        $buildText = Get-RegistryValue $cv 'CurrentBuild'
        $ubr = Get-RegistryValue $cv 'UBR'
        $build = 0
        if ($null -ne $buildText) {
            $build = [int]$buildText
        }
        $windows = '{0} {1}, build {2}.{3} (build 22000 or later is Windows 11)' -f $product, $displayVersion, $buildText, $ubr
        if ($build -ge 17763) {
            Write-Prereq 'ok' 'Windows' $windows
        } else {
            Write-Prereq 'TOO OLD' 'Windows' ($windows + '; GitPerseus needs Windows 10 1809 (build 17763) or later')
        }
        $arch = $env:PROCESSOR_ARCHITECTURE
        $archDetail = $arch
        if ($env:PROCESSOR_ARCHITEW6432) {
            $arch = $env:PROCESSOR_ARCHITEW6432
            $archDetail = $arch + ' (this PowerShell is 32-bit)'
        }
        if ($arch -eq 'AMD64') {
            Write-Prereq 'ok' 'processor' $archDetail
        } else {
            Write-Prereq 'WARN' 'processor' ($archDetail + '; GitPerseus is built for x64 (AMD64) first')
        }
        Write-Prereq 'info' 'PowerShell' ([string]$PSVersionTable.PSVersion)
    }

    # Git.
    Invoke-Probe 'git' {
        if ($null -eq (Find-Program 'git')) {
            Write-Prereq 'MISSING' 'git' 'install Git for Windows 2.35 or later'
        } else {
            $r = Invoke-Capture -Exe 'git' -Arguments @('--version')
            $line = Get-FirstLine $r.Text
            if ($line -match 'git version (\d+)\.(\d+)') {
                $major = [int]$Matches[1]
                $minor = [int]$Matches[2]
                if (($major -gt 2) -or (($major -eq 2) -and ($minor -ge 35))) {
                    Write-Prereq 'ok' 'git' ($line + ' (needs 2.35 or later)')
                } else {
                    Write-Prereq 'TOO OLD' 'git' ($line + ' (needs 2.35 or later)')
                }
            } else {
                Write-Prereq 'WARN' 'git' ('could not read the version: ' + $line)
            }
            $head = Invoke-Capture -Exe 'git' -Arguments @('log', '-1', '--format=%H %s')
            Write-Prereq 'info' 'checkout' (Get-FirstLine $head.Text)
            $status = Invoke-Capture -Exe 'git' -Arguments @('status', '--short')
            if ($status.Text -eq '') {
                Write-Prereq 'info' 'working tree' 'clean'
            } else {
                Write-Prereq 'info' 'working tree' 'has changes (listed in the log)'
                Write-Log $status.Text
            }
            $longGit = Invoke-Capture -Exe 'git' -Arguments @('config', '--get', 'core.longpaths')
            $autocrlf = Invoke-Capture -Exe 'git' -Arguments @('config', '--get', 'core.autocrlf')
            $longGitText = $longGit.Text
            if ($longGitText -eq '') {
                $longGitText = 'unset'
            }
            $autocrlfText = $autocrlf.Text
            if ($autocrlfText -eq '') {
                $autocrlfText = 'unset (false)'
            }
            Write-Prereq 'info' 'core.longpaths' $longGitText
            Write-Prereq 'info' 'core.autocrlf' ($autocrlfText + '; .gitattributes keeps LF in this checkout whatever it says')
        }
    }

    # Rust.
    Invoke-Probe 'Rust' {
        $toolchain = ''
        $toolchainFile = Join-Path $Root 'rust-toolchain.toml'
        if (Test-Path -LiteralPath $toolchainFile) {
            foreach ($l in (Get-Content -LiteralPath $toolchainFile)) {
                if ($l -match '^\s*channel\s*=\s*"([^"]+)"') {
                    $toolchain = $Matches[1]
                }
            }
        }
        if ($null -eq (Find-Program 'rustup')) {
            Write-Prereq 'MISSING' 'rustup' 'install Rust through rustup (https://rustup.rs)'
        } else {
            $r = Invoke-Capture -Exe 'rustup' -Arguments @('--version')
            if ($r.Code -eq 0) {
                Write-Prereq 'ok' 'rustup' (Get-FirstLine $r.Text)
            } else {
                Write-Prereq 'WARN' 'rustup' ('rustup --version failed: ' + (Get-FirstLine $r.Text))
            }
            Write-Log $r.Text
            $active = Invoke-Capture -Exe 'rustup' -Arguments @('show', 'active-toolchain')
            Write-Log ('rustup show active-toolchain: ' + $active.Text)
        }
        if ($null -eq (Find-Program 'cargo')) {
            Write-Prereq 'MISSING' 'cargo' 'install Rust through rustup (https://rustup.rs)'
        } else {
            $rustc = Invoke-Capture -Exe 'rustc' -Arguments @('-vV')
            $cargo = Invoke-Capture -Exe 'cargo' -Arguments @('-V')
            Write-Log ('rustc -vV:')
            Write-Log $rustc.Text
            if (($rustc.Code -eq 0) -and ($cargo.Code -eq 0)) {
                $script:Have['cargo'] = $true
                $rustcLine = Get-FirstLine $rustc.Text
                $hostTriple = ''
                foreach ($l in ($rustc.Text -split "`n")) {
                    if ($l -match '^host:\s*(\S+)') {
                        $hostTriple = $Matches[1]
                    }
                }
                $wanted = $rustcLine -match ('^rustc ' + [regex]::Escape($toolchain) + '\b')
                if ($wanted) {
                    Write-Prereq 'ok' 'rustc' ($rustcLine + ' (rust-toolchain.toml: ' + $toolchain + ')')
                } else {
                    Write-Prereq 'WARN' 'rustc' ($rustcLine + ' (rust-toolchain.toml asks for ' + $toolchain + ')')
                }
                Write-Prereq 'ok' 'cargo' (Get-FirstLine $cargo.Text)
                if ($hostTriple -like '*-pc-windows-msvc') {
                    Write-Prereq 'ok' 'Rust host' $hostTriple
                } else {
                    Write-Prereq 'WARN' 'Rust host' ($hostTriple + '; the build needs the MSVC host (x86_64-pc-windows-msvc)')
                }
                $targets = Invoke-Capture -Exe 'rustup' -Arguments @('target', 'list', '--installed')
                Write-Prereq 'info' 'Rust targets' (($targets.Text -split "`n") -join ', ')
                $components = Invoke-Capture -Exe 'rustup' -Arguments @('component', 'list', '--installed')
                foreach ($c in @('clippy', 'rustfmt')) {
                    if ($components.Text -match ('(?m)^' + $c + '-')) {
                        Write-Prereq 'ok' $c 'installed'
                    } else {
                        Write-Prereq 'MISSING' $c ('run: rustup component add ' + $c + ' --toolchain ' + $toolchain)
                    }
                }
            } else {
                $why = Get-FirstLine ($rustc.Text + "`n" + $cargo.Text)
                Write-Prereq 'MISSING' 'Rust toolchain' ($why + '; run: rustup toolchain install ' + $toolchain + ' --profile minimal --component clippy,rustfmt')
                Write-Log $cargo.Text
            }
        }
    }

    # The MSVC linker and the Windows SDK.
    Invoke-Probe 'MSVC linker' {
        $vswhere = $null
        $pf86 = ${env:ProgramFiles(x86)}
        if ($pf86) {
            $candidate = Join-Path $pf86 'Microsoft Visual Studio\Installer\vswhere.exe'
            if (Test-Path -LiteralPath $candidate) {
                $vswhere = $candidate
            }
        }
        $link = $null
        if ($null -ne $vswhere) {
            $vs = Invoke-Capture -Exe $vswhere -Arguments @(
                '-latest', '-products', '*',
                '-requires', 'Microsoft.VisualStudio.Component.VC.Tools.x86.x64',
                '-property', 'installationPath'
            )
            $vsPath = Get-FirstLine $vs.Text
            if (($vsPath -ne '') -and (Test-Path -LiteralPath $vsPath)) {
                $msvc = Join-Path $vsPath 'VC\Tools\MSVC'
                if (Test-Path -LiteralPath $msvc) {
                    $versions = Get-ChildItem -LiteralPath $msvc | Sort-Object Name -Descending
                    foreach ($v in $versions) {
                        $candidate = Join-Path $v.FullName 'bin\Hostx64\x64\link.exe'
                        if (($null -eq $link) -and (Test-Path -LiteralPath $candidate)) {
                            $link = $candidate
                        }
                    }
                }
            }
        }
        if ($null -ne $link) {
            Write-Prereq 'ok' 'MSVC linker' $link
        } elseif ($null -eq $vswhere) {
            Write-Prereq 'MISSING' 'MSVC linker' 'no Visual Studio Installer found; install the Build Tools with "Desktop development with C++"'
        } else {
            Write-Prereq 'MISSING' 'MSVC linker' 'no x64 C++ build tools found; add "Desktop development with C++" in the Visual Studio Installer'
        }
        $onPath = Get-Command -Name 'link.exe' -CommandType Application -All -ErrorAction SilentlyContinue
        foreach ($p in $onPath) {
            Write-Log ('  link.exe on PATH: ' + $p.Path)
        }
        $sdk = Get-RegistryValue 'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Microsoft SDKs\Windows\v10.0' 'ProductVersion'
        if ($null -eq $sdk) {
            $sdk = Get-RegistryValue 'HKLM:\SOFTWARE\Microsoft\Microsoft SDKs\Windows\v10.0' 'ProductVersion'
        }
        if ($null -ne $sdk) {
            Write-Prereq 'ok' 'Windows SDK' $sdk
        } else {
            Write-Prereq 'MISSING' 'Windows SDK' 'part of "Desktop development with C++"; add a Windows 10 or 11 SDK in the Visual Studio Installer'
        }
    }

    # Node and npm.
    Invoke-Probe 'node' {
        $range = Get-EnginesNode (Join-Path $Root 'package.json')
        $rangeFrom = 'package.json engines'
        if ($null -eq $range) {
            $range = Get-EnginesNode (Join-Path $Root 'node_modules\jsdom\package.json')
            $rangeFrom = 'jsdom, as README.md says'
        }
        if ($null -eq $range) {
            $range = '^22.22.2 || ^24.15.0 || >=26.0.0'
            $rangeFrom = 'README.md (the range jsdom asks for)'
        }
        if ($null -eq (Find-Program 'node')) {
            Write-Prereq 'MISSING' 'node' ('install Node.js ' + $range)
        } else {
            $r = Invoke-Capture -Exe 'node' -Arguments @('-v')
            $version = Get-FirstLine $r.Text
            $script:Have['node'] = ($r.Code -eq 0)
            $meets = Test-NodeRange $version $range
            $detail = '{0} (needs {1}, from {2})' -f $version, $range, $rangeFrom
            if ($meets -eq $true) {
                Write-Prereq 'ok' 'node' $detail
            } elseif ($meets -eq $false) {
                Write-Prereq 'TOO OLD' 'node' $detail
            } else {
                Write-Prereq 'WARN' 'node' ($detail + '; could not compare')
            }
        }
        if ($null -eq (Find-Program 'npm.cmd')) {
            Write-Prereq 'MISSING' 'npm' 'comes with Node.js'
        } else {
            $r = Invoke-Capture -Exe 'npm.cmd' -Arguments @('-v')
            $script:Have['npm'] = ($r.Code -eq 0)
            Write-Prereq 'ok' 'npm' (Get-FirstLine $r.Text)
        }
        if (Test-Path -LiteralPath (Join-Path $Root 'node_modules')) {
            Write-Prereq 'info' 'node_modules' 'present (npm-ci runs only with -Install)'
        } else {
            Write-Prereq 'info' 'node_modules' 'missing: npm-ci installs it'
        }
    }

    # WebView2: the keys Tauri's NSIS installer reads (webview2.nsh), value "pv".
    Invoke-Probe 'WebView2 runtime' {
        $guid = '{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}'
        $keys = @(
            ('HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\' + $guid),
            ('HKLM:\SOFTWARE\Microsoft\EdgeUpdate\Clients\' + $guid),
            ('HKCU:\SOFTWARE\Microsoft\EdgeUpdate\Clients\' + $guid)
        )
        $webview = $null
        foreach ($k in $keys) {
            $pv = Get-RegistryValue $k 'pv'
            if (($null -eq $webview) -and ($null -ne $pv) -and ($pv -ne '') -and ($pv -ne '0.0.0.0')) {
                $webview = $pv + ' (' + $k + ')'
            }
        }
        if ($null -ne $webview) {
            Write-Prereq 'ok' 'WebView2 runtime' $webview
        } else {
            Write-Prereq 'MISSING' 'WebView2 runtime' 'install the Evergreen WebView2 Runtime from Microsoft'
        }
    }

    # Disk space on the checkout's drive.
    Invoke-Probe 'free disk' {
        try {
            $drive = New-Object System.IO.DriveInfo -ArgumentList ([System.IO.Path]::GetPathRoot($Root))
            $freeGb = [math]::Round($drive.AvailableFreeSpace / 1GB, 1)
            if ($freeGb -ge 20) {
                Write-Prereq 'ok' 'free disk' ('{0} GB on {1}' -f $freeGb, $drive.Name)
            } else {
                Write-Prereq 'WARN' 'free disk' ('{0} GB on {1}; a full run can use 20 GB under target\' -f $freeGb, $drive.Name)
            }
        } catch {
            Write-Prereq 'WARN' 'free disk' ('could not read: ' + $_.Exception.Message)
        }
    }

    # Long paths.
    Invoke-Probe 'long paths' {
        $longPaths = Get-RegistryValue 'HKLM:\SYSTEM\CurrentControlSet\Control\FileSystem' 'LongPathsEnabled'
        $pathNote = 'checkout path is {0} characters: {1}' -f $Root.Length, $Root
        if ($longPaths -eq 1) {
            Write-Prereq 'ok' 'long paths' ('LongPathsEnabled = 1; ' + $pathNote)
        } else {
            Write-Prereq 'WARN' 'long paths' ('LongPathsEnabled is not 1: keep the checkout path short; ' + $pathNote)
        }
    }

    # Line endings of files that are compared byte for byte or run by bash.
    Invoke-Probe 'line endings' {
        $crlf = @()
        $lfFiles = @('src\ipc\bindings.ts', 'src-tauri\resources\THIRD-PARTY-NOTICES.txt', 'scripts\check.sh', 'Cargo.lock')
        foreach ($rel in $lfFiles) {
            $p = Join-Path $Root $rel
            if (Test-Path -LiteralPath $p) {
                try {
                    $bytes = [System.IO.File]::ReadAllBytes($p)
                    if ([System.Array]::IndexOf($bytes, [byte]13) -ge 0) {
                        $crlf += $rel
                    }
                } catch {
                    $crlf += ($rel + ' (unreadable: ' + $_.Exception.Message + ')')
                }
            }
        }
        if ($crlf.Count -eq 0) {
            Write-Prereq 'ok' 'line endings' 'LF in the checked files'
        } else {
            Write-Prereq 'WARN' 'line endings' ('CRLF in ' + ($crlf -join ', ') + '; see docs\develop\windows.md, "Line endings"')
        }
    }

    # The app's Windows icon, which tauri-build needs for the executable's resources.
    Invoke-Probe 'app icon' {
        if (Test-Path -LiteralPath (Join-Path $Root 'src-tauri\icons\icon.ico')) {
            Write-Prereq 'ok' 'app icon' 'src-tauri\icons\icon.ico'
        } else {
            Write-Prereq 'MISSING' 'app icon' 'src-tauri\icons\icon.ico: check-app and every later app step will fail'
        }
    }

    # NSIS, for -Bundle only.
    Invoke-Probe 'NSIS' {
        $makensis = Find-Program 'makensis'
        if ($null -ne $makensis) {
            Write-Prereq 'info' 'NSIS' $makensis
        } elseif ($env:NSIS_PATH) {
            Write-Prereq 'info' 'NSIS' ('NSIS_PATH = ' + $env:NSIS_PATH)
        } else {
            Write-Prereq 'info' 'NSIS' 'not found: with -Bundle, tauri build downloads NSIS and its plugin from GitHub'
        }
    }

    $script:Have['node_modules'] = Test-Path -LiteralPath (Join-Path $Root 'node_modules')
}

# ---------------------------------------------------------------------------------------
# Steps

# Runs one step: decides whether it runs, runs it with its output in the log, records the
# result. Steps that -Only does not name leave no row.
function Invoke-Step {
    param([hashtable]$Step)
    $name = $Step.Name
    if (($Only -ne '') -and ($Only -ne $name)) {
        return
    }
    $script:Have['node_modules'] = Test-Path -LiteralPath (Join-Path $Root 'node_modules')
    if ($Step.ContainsKey('When')) {
        $reason = & $Step.When
        if ($null -ne $reason) {
            Write-Both ('--- {0}: {1}' -f $name, $reason)
            Add-Result $name $reason 0 $false
            return
        }
    }
    foreach ($need in $Step.Needs) {
        if (-not $script:Have[$need]) {
            $reason = 'skipped: needs ' + $NeedText[$need]
            Write-Both ('--- {0}: {1}' -f $name, $reason)
            Add-Result $name $reason 0 $true
            return
        }
    }
    $display = $Step.Exe + ' ' + ($Step.Arguments -join ' ')
    $started = '==> {0} ({1}): {2}' -f $name, (Get-Date -Format 'HH:mm:ss'), $display
    [Console]::WriteLine($started)
    Write-Log ''
    Write-Log $started
    $watch = [System.Diagnostics.Stopwatch]::StartNew()
    $code = Invoke-Logged -Exe $Step.Exe -Arguments $Step.Arguments
    $watch.Stop()
    $seconds = $watch.Elapsed.TotalSeconds
    if ($code -eq 0) {
        $result = 'PASS'
    } else {
        $result = 'FAIL (exit {0})' -f $code
    }
    if (($name -eq 'bundle') -and ($code -eq 0)) {
        $nsisDir = Join-Path (Get-CargoTargetDir) 'release\bundle\nsis'
        # The Tauri CLI runs cargo from src-tauri\, so a relative CARGO_TARGET_DIR puts the
        # bundle under src-tauri\<dir> there.
        $relativeTarget = $env:CARGO_TARGET_DIR -and (-not [System.IO.Path]::IsPathRooted($env:CARGO_TARGET_DIR))
        if ($relativeTarget -and (-not (Test-Path -LiteralPath $nsisDir))) {
            $nsisDir = Join-Path (Join-Path (Join-Path $Root 'src-tauri') $env:CARGO_TARGET_DIR) 'release\bundle\nsis'
        }
        Write-Log ('bundle: looking for the installer in ' + $nsisDir)
        $installer = Get-ChildItem -LiteralPath $nsisDir -Filter '*.exe' -ErrorAction SilentlyContinue |
            Sort-Object LastWriteTime -Descending | Select-Object -First 1
        if ($null -eq $installer) {
            $result = 'FAIL (no .exe in ' + $nsisDir + ')'
            $code = 1
        } else {
            Write-Both ('    installer: ' + $installer.FullName)
            # The app's binary beside bundle\: its stack reserve and largest frames, as the
            # release workflow checks them (scripts\check-windows-exe.mjs).
            $exe = Join-Path (Split-Path -Parent (Split-Path -Parent $nsisDir)) 'perseus.exe'
            $checker = Join-Path $Root 'scripts\check-windows-exe.mjs'
            Write-Log ('bundle: node scripts\check-windows-exe.mjs ' + $exe)
            $exeCode = Invoke-Logged -Exe 'node' -Arguments @($checker, $exe)
            if ($exeCode -eq 0) {
                Write-Both '    exe check: passed (stack reserve and frames; details in the log)'
            } else {
                Write-Both ('    exe check: FAILED (exit {0}; details in the log)' -f $exeCode)
                $result = 'FAIL (check-windows-exe.mjs, exit ' + $exeCode + ')'
                $code = 1
            }
        }
    }
    Write-Log ('<== {0} ({1}): {2} in {3:N1}s' -f $name, (Get-Date -Format 'HH:mm:ss'), $result, $seconds)
    [Console]::WriteLine(('    {0} in {1:N1}s' -f $result, $seconds))
    Add-Result $name $result $seconds ($code -ne 0)
}

$Steps = @(
    @{
        Name = 'npm-ci'; Exe = 'npm.cmd'; Arguments = @('ci'); Needs = @('node', 'npm')
        When = {
            if ((-not $Install) -and ($Only -ne 'npm-ci') -and $script:Have['node_modules']) {
                'not run: node_modules is present (-Install runs it)'
            }
        }
    },
    @{
        Name = 'check-askpass'; Exe = 'cargo'; Needs = @('cargo')
        Arguments = @('check', '--locked', '--keep-going', '-p', 'perseus-askpass')
    },
    @{
        Name = 'check-core'; Exe = 'cargo'; Needs = @('cargo')
        Arguments = @('check', '--locked', '--keep-going', '-p', 'perseus-core')
    },
    @{
        Name = 'check-app'; Exe = 'cargo'; Needs = @('cargo')
        Arguments = @('check', '--locked', '--keep-going', '-p', 'perseus')
    },
    @{
        Name = 'check-all-targets'; Exe = 'cargo'; Needs = @('cargo')
        Arguments = @('check', '--locked', '--keep-going', '--workspace', '--all-targets')
    },
    @{
        Name = 'clippy'; Exe = 'cargo'; Needs = @('cargo')
        Arguments = @('clippy', '--locked', '--keep-going', '--workspace', '--all-targets', '--', '-D', 'warnings')
    },
    @{
        Name = 'tsc'; Exe = 'node'; Needs = @('node', 'node_modules')
        Arguments = @('node_modules\typescript\bin\tsc', '--noEmit')
    },
    @{
        Name = 'vitest'; Exe = 'node'; Needs = @('node', 'node_modules')
        Arguments = @('node_modules\vitest\vitest.mjs', 'run')
    },
    @{
        Name = 'vite-build'; Exe = 'node'; Needs = @('node', 'node_modules')
        Arguments = @('node_modules\vite\bin\vite.js', 'build')
    },
    @{
        Name = 'test-core'; Exe = 'cargo'; Needs = @('cargo')
        Arguments = @('test', '--locked', '--workspace', '--exclude', 'perseus', '--no-fail-fast', '--message-format', 'short')
        When = { if ($SkipTests) { 'left out: -SkipTests' } }
    },
    @{
        Name = 'test-app'; Exe = 'cargo'; Needs = @('cargo')
        Arguments = @('test', '--locked', '-p', 'perseus', '--no-fail-fast', '--message-format', 'short')
        When = { if ($SkipTests) { 'left out: -SkipTests' } }
    },
    @{
        Name = 'build-app'; Exe = 'cargo'; Needs = @('cargo')
        Arguments = @('build', '--locked', '-p', 'perseus', '--message-format', 'short')
    },
    @{
        Name = 'bundle'; Exe = 'node'; Needs = @('cargo', 'node', 'npm', 'node_modules')
        Arguments = @('node_modules\@tauri-apps\cli\tauri.js', 'build')
        When = { if ((-not $Bundle) -and ($Only -ne 'bundle')) { 'left out: pass -Bundle to build the installer' } }
    }
)

# ---------------------------------------------------------------------------------------
# The run

# Prints the summary once: each step's result and time, the test counts, the log's path.
# Called at the end of the run and, if the run was stopped (Ctrl+C) or failed before that,
# from the finally block, so the steps that ran are always summed up.
function Write-Summary {
    if ($script:Summarised) {
        return
    }
    $script:Summarised = $true
    Write-Both ''
    Write-Both 'Summary'
    Write-Both ('  {0,-18} {1,-46} {2,9}' -f 'step', 'result', 'time')
    foreach ($row in $script:Results) {
        Write-Both ('  {0,-18} {1,-46} {2,8:N1}s' -f $row.Name, $row.Result, $row.Seconds)
        if ($row.Failed) {
            $script:ExitCode = 1
        }
    }
    if ($script:CargoResults.Count -gt 0) {
        $passed = 0
        $failed = 0
        $ignored = 0
        foreach ($line in $script:CargoResults) {
            if ($line -match '(\d+) passed; (\d+) failed; (\d+) ignored') {
                $passed += [int]$Matches[1]
                $failed += [int]$Matches[2]
                $ignored += [int]$Matches[3]
            }
        }
        Write-Both ('  cargo tests: {0} passed, {1} failed, {2} ignored, over {3} test binaries' -f $passed, $failed, $ignored, $script:CargoResults.Count)
    }
    foreach ($line in $script:VitestResults) {
        Write-Both ('  vitest: ' + $line)
    }
    Write-Both ''
    if (-not $script:Finished) {
        Write-Both 'The run was stopped before its end; the summary covers the steps that ran.'
        $script:ExitCode = 1
    }
    if ($script:ExitCode -eq 0) {
        Write-Both 'Every step that ran passed.'
    } else {
        Write-Both 'Some steps failed or were skipped.'
    }
    if ($null -ne $script:Log) {
        Write-Both ('Log: ' + $LogPath)
        if ($null -ne $script:LogNote) {
            Write-Both ('(' + $script:LogNote + ')')
        }
        [Console]::WriteLine('Send this file back.')
    } else {
        [Console]::WriteLine(('No log: it could not be opened (' + $script:LogError + '). Send back the console output instead.'))
        $script:ExitCode = 2
    }
}

# The variables the script sets for its run, put back as they were at the end.
$OwnVariables = @('CARGO_TERM_COLOR', 'NO_COLOR', 'RUST_BACKTRACE', 'RUSTUP_AUTO_INSTALL')
# Variables that change what cargo, rustup or the bundler do: logged when set.
$Overrides = @(
    'CARGO_TARGET_DIR', 'CARGO_HOME', 'RUSTUP_HOME', 'RUSTUP_TOOLCHAIN', 'RUSTFLAGS',
    'CARGO_ENCODED_RUSTFLAGS', 'CARGO_BUILD_TARGET', 'RUSTC_WRAPPER', 'CARGO_INCREMENTAL', 'NSIS_PATH'
)
$savedEnv = @{}
foreach ($n in $OwnVariables) {
    $savedEnv[$n] = [Environment]::GetEnvironmentVariable($n, 'Process')
}
$script:Finished = $false
$savedEncoding = $null
Push-Location -LiteralPath $Root
try {
    # Cargo and node print UTF-8; PowerShell decodes native output with this encoding.
    try {
        $savedEncoding = [Console]::OutputEncoding
        [Console]::OutputEncoding = [System.Text.Encoding]::UTF8
    } catch {
        $savedEncoding = $null
    }
    $env:CARGO_TERM_COLOR = 'never'
    $env:NO_COLOR = '1'
    $env:RUST_BACKTRACE = '1'
    $env:RUSTUP_AUTO_INSTALL = '0'

    Write-Both ('GitPerseus Windows check, {0}' -f (Get-Date -Format 'yyyy-MM-dd HH:mm:ss zzz'))
    Write-Both ('repository: {0}' -f $Root)
    Write-Both ('switches: -Install:{0} -SkipTests:{1} -Bundle:{2} -Only:{3}' -f $Install, $SkipTests, $Bundle, $Only)
    foreach ($n in $Overrides) {
        $v = [Environment]::GetEnvironmentVariable($n, 'Process')
        if ($v) {
            Write-Both ('env: {0}={1}' -f $n, $v)
        }
    }
    Write-Both ''

    $watch = [System.Diagnostics.Stopwatch]::StartNew()
    try {
        Test-Prerequisites
    } catch {
        Write-Both ('  check.ps1 error in the prerequisites: ' + $_.Exception.Message)
        $script:PrereqProblems = $script:PrereqProblems + 1
    }
    $watch.Stop()
    if ($script:PrereqProblems -eq 0) {
        $prereqResult = 'PASS'
    } else {
        $prereqResult = 'WARN ({0} to look at)' -f $script:PrereqProblems
    }
    Add-Result 'prerequisites' $prereqResult $watch.Elapsed.TotalSeconds $false
    Write-Both ''

    foreach ($step in $Steps) {
        try {
            Invoke-Step $step
        } catch {
            Write-Both ('--- {0}: check.ps1 error: {1}' -f $step.Name, $_.Exception.Message)
            Add-Result $step.Name 'ERROR in check.ps1 (see log)' 0 $true
        }
    }
    $script:Finished = $true
    Write-Summary
} finally {
    # Each part on its own, so one that fails (Ctrl+C stopping the run) skips none of the rest.
    try {
        Write-Summary
    } catch {
    }
    try {
        Pop-Location
    } catch {
    }
    foreach ($n in $OwnVariables) {
        try {
            [Environment]::SetEnvironmentVariable($n, $savedEnv[$n], 'Process')
        } catch {
        }
    }
    if ($null -ne $savedEncoding) {
        try {
            [Console]::OutputEncoding = $savedEncoding
        } catch {
        }
    }
    if ($null -ne $script:Log) {
        try {
            $script:Log.Close()
        } catch {
        }
    }
}
exit $script:ExitCode
