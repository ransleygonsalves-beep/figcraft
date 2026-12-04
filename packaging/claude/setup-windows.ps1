# FigCraft for Claude: one-click setup for Windows.
#
# Gets figcraft-cli from the latest release (its checksum checked against the release's
# SHA256SUMS.txt), signs in to the team's server once (the password is typed in this window and
# never kept: the CLI keeps a 30-day token for agents, readable only by this user), and adds
# FigCraft to the Claude desktop app and to Claude Code, whichever are installed.
#
# Run it with FigCraft-for-Claude-Setup.cmd (double-click), or:
#   powershell -NoProfile -ExecutionPolicy Bypass -File setup-windows.ps1
# Safe to run again: it updates the CLI and the Claude settings in place.
#
# FIGCRAFT_SETUP_TEST=1 skips signing in and writes the Claude settings to a test folder.

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$Server = '@SERVER@'
$Repo = 'ransleygonsalves-beep/figcraft'
$Test = $env:FIGCRAFT_SETUP_TEST -eq '1'
$Root = Join-Path $env:LOCALAPPDATA 'FigCraft\claude'
$Cli = Join-Path $Root 'figcraft-cli.exe'

function Say($text) { Write-Host $text -ForegroundColor Cyan }
function Fail($text) { Write-Host ''; Write-Host "Setup stopped: $text" -ForegroundColor Red; exit 1 }

Write-Host ''
Write-Host 'FigCraft for Claude' -ForegroundColor White
Write-Host "Team server: $Server"
Write-Host ''

# 1. figcraft-cli from the latest release, checked against its SHA256SUMS.txt.
Say '1/4  Getting FigCraft for Claude...'
try {
    $release = Invoke-RestMethod "https://api.github.com/repos/$Repo/releases/latest" -Headers @{ 'User-Agent' = 'figcraft-setup' }
} catch { Fail "couldn't reach GitHub to find the latest FigCraft ($($_.Exception.Message))." }
$zipAsset = $release.assets | Where-Object { $_.name -like 'figcraft-*-windows-x64-portable.zip' } | Select-Object -First 1
$sumAsset = $release.assets | Where-Object { $_.name -eq 'SHA256SUMS.txt' } | Select-Object -First 1
if (-not $zipAsset -or -not $sumAsset) { Fail "the latest release ($($release.tag_name)) has no Windows build yet. Try again later." }

$work = Join-Path ([IO.Path]::GetTempPath()) ("figcraft-setup-" + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Force $work | Out-Null
try {
    $zip = Join-Path $work $zipAsset.name
    Invoke-WebRequest $zipAsset.browser_download_url -OutFile $zip -UseBasicParsing
    $sums = (Invoke-WebRequest $sumAsset.browser_download_url -UseBasicParsing).Content
    if ($sums -is [byte[]]) { $sums = [Text.Encoding]::UTF8.GetString($sums) }
    $want = ($sums -split "`n" | Where-Object { $_ -match "\s\*?$([regex]::Escape($zipAsset.name))\s*$" } | Select-Object -First 1)
    if (-not $want) { Fail "SHA256SUMS.txt doesn't list $($zipAsset.name)." }
    $want = ($want -split '\s+')[0].ToLowerInvariant()
    $got = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($got -ne $want) { Fail "the download doesn't match its checksum (expected $want, got $got). Nothing was installed." }

    Expand-Archive $zip -DestinationPath (Join-Path $work 'x') -Force
    $found = Get-ChildItem (Join-Path $work 'x') -Recurse -Filter 'figcraft-cli.exe' | Select-Object -First 1
    if (-not $found) { Fail "the release's zip has no figcraft-cli.exe." }
    New-Item -ItemType Directory -Force $Root | Out-Null
    Copy-Item $found.FullName $Cli -Force
    Unblock-File $Cli -ErrorAction SilentlyContinue
} finally {
    Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue
}
Write-Host "     Installed $($release.tag_name) at $Cli"

# 2. Sign in once: the CLI asks for the email and password here and keeps a token for agents.
Say '2/4  Signing in to your team''s FigCraft server...'
if ($Test) {
    Write-Host '     (test run: signing in skipped)'
} else {
    # Exit code 1: not signed in, or the token ended (30 days) or stopped working.
    & $Cli account status *> $null
    if ($LASTEXITCODE -ne 0) {
        Write-Host '     Use your FigCraft email and password (the password is not shown as you type).'
        & $Cli account login --server $Server
        if ($LASTEXITCODE -ne 0) { Fail "signing in didn't work. Check your email and password, then run this setup again." }
    } else {
        Write-Host '     Already signed in.'
    }
}

# 3. Remove background: the person's own consent (Claude can't turn the download on).
Say '3/4  One question'
$answer = if ($Test) { 'n' } else { Read-Host '     Let Claude remove image backgrounds? It downloads a 214 MB model once. [y/N]' }
$allow = $answer -match '^\s*(y|yes)\s*$'

# 4. Claude desktop app and Claude Code.
Say '4/4  Connecting Claude...'
$env_ = @{}
if ($allow) { $env_['FIGCRAFT_ALLOW_REMOVE_BACKGROUND'] = '1' }

function Set-DesktopConfig($dir) {
    $file = Join-Path $dir 'claude_desktop_config.json'
    $config = New-Object PSObject
    if (Test-Path $file) {
        Copy-Item $file "$file.before-figcraft" -Force
        $text = Get-Content $file -Raw
        if ($text -and $text.Trim()) { $config = $text | ConvertFrom-Json }
    }
    if (-not ($config.PSObject.Properties.Name -contains 'mcpServers')) {
        $config | Add-Member -NotePropertyName mcpServers -NotePropertyValue (New-Object PSObject)
    }
    $entry = [pscustomobject]@{ command = $Cli; args = @('mcp'); env = [pscustomobject]$env_ }
    if ($config.mcpServers.PSObject.Properties.Name -contains 'figcraft') {
        $config.mcpServers.figcraft = $entry
    } else {
        $config.mcpServers | Add-Member -NotePropertyName figcraft -NotePropertyValue $entry
    }
    New-Item -ItemType Directory -Force $dir | Out-Null
    [IO.File]::WriteAllText($file, ($config | ConvertTo-Json -Depth 20), (New-Object Text.UTF8Encoding $false))
    Write-Host "     Claude desktop app: added ($file)"
}

$desktopDirs = @()
if ($Test) {
    $desktopDirs += (Join-Path $env:TEMP 'figcraft-setup-test\Claude')
} else {
    $desktopDirs += (Join-Path $env:APPDATA 'Claude')
    # The Microsoft Store version keeps its settings in its package folder.
    Get-ChildItem (Join-Path $env:LOCALAPPDATA 'Packages') -Directory -Filter 'Claude_*' -ErrorAction SilentlyContinue | ForEach-Object {
        $desktopDirs += (Join-Path $_.FullName 'LocalCache\Roaming\Claude')
    }
}
$didDesktop = $false
foreach ($dir in $desktopDirs) {
    if ($Test -or (Test-Path $dir)) { Set-DesktopConfig $dir; $didDesktop = $true }
}
if (-not $didDesktop) { Write-Host '     Claude desktop app: not found (skipped).' }

$claude = Get-Command claude -ErrorAction SilentlyContinue
if ($claude -and -not $Test) {
    # Windows PowerShell turns a native command's error output into a stopping error under
    # ErrorActionPreference Stop, and "no MCP server named figcraft" (nothing to replace yet) is
    # such output: run Claude's commands with Continue.
    $ErrorActionPreference = 'Continue'
    & claude mcp remove figcraft -s user *> $null
    $args_ = @('mcp', 'add', 'figcraft', '-s', 'user')
    if ($allow) { $args_ += @('-e', 'FIGCRAFT_ALLOW_REMOVE_BACKGROUND=1') }
    $args_ += @('--', $Cli, 'mcp')
    & claude @args_ *> $null
    if ($LASTEXITCODE -eq 0) { Write-Host '     Claude Code: added (for all your projects).' } else { Write-Host ("     Claude Code: could not add it; run: claude mcp add figcraft -s user -- `"$Cli`" mcp") }
} elseif (-not $claude) {
    Write-Host '     Claude Code: not found (skipped).'
}

Write-Host ''
Write-Host 'Done. Quit and reopen Claude, then ask: "List my FigCraft files".' -ForegroundColor Green
Write-Host 'Your sign-in lasts 30 days; run this setup again to renew it or to update FigCraft.'
