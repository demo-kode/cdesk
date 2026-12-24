$ErrorActionPreference = 'Stop'
$env:LOCALAPPDATA = Join-Path $env:RUNNER_TEMP 'Test local settings'
$dir = Join-Path $env:LOCALAPPDATA 'Microsoft\Windows Terminal'
New-Item -Path $dir -ItemType Directory -Force | Out-Null
$settings = Join-Path $dir 'settings.json'
$original = '{"keybindings":[{"id":"Terminal.PasteFromClipboard","keys":"ctrl+v"},{"id":"Terminal.ToggleFullscreen","keys":"alt+enter"},{"id":"Terminal.CopyToClipboard","keys":"ctrl+shift+c"}]}'
[IO.File]::WriteAllText($settings,$original)
cdesk --setup-terminal
if ($LASTEXITCODE) {throw 'Setup failed'}
cdesk --check-terminal
if ($LASTEXITCODE) {throw 'Terminal settings check failed'}
$updated = [IO.File]::ReadAllText($settings)
if (!$updated.Contains('ctrl+shift+c') -or $updated -eq $original) {throw 'Shortcut mismatch'}
cdesk --setup-terminal
if ($LASTEXITCODE -or [IO.File]::ReadAllText($settings) -ne $updated) {throw 'Repeat setup failed'}
$backup = @(Get-ChildItem -Path $dir -Filter 'settings.json.cdesk-*.bak')
if ($backup.Count -ne 1 -or [IO.File]::ReadAllText($backup[0].FullName) -cne $original) {throw 'Backup mismatch'}
Copy-Item -LiteralPath $backup[0].FullName -Destination $settings -Force
if ([IO.File]::ReadAllText($settings) -cne $original) {throw 'Restore failed'}
Write-Host 'PASS Terminal settings, repeated setup and exact backup and restore'
