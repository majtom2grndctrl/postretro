# Record one take. Run from the workspace root, with the patched engine built:
#   tools/video-capture-prototype/take.ps1 -Name fp -OutDir takes `
#     -Vars @{ TMP_VIDEO_FROM = 1.6; TMP_VIDEO_FIRE = 2.2; TMP_VIDEO_TO = 5.0 }
# Each take gets its own `--app-name`, so it never touches real settings or saves.
# Delete `%APPDATA%\postretro-video-tmp-<Name>` afterwards.
param(
    [Parameter(Mandatory)][string]$Name,
    [Parameter(Mandatory)][string]$OutDir,
    [hashtable]$Vars = @{},
    [string]$Map = 'content/dev/maps/movement-feel.prl',
    [int]$TimeoutMs = 90000
)
$root = (Get-Location).Path
$out = (New-Item -ItemType Directory -Force $OutDir).FullName
$app = "postretro-video-tmp-$Name"
$cfg = "$env:APPDATA\$app\config"
New-Item -ItemType Directory -Force $cfg | Out-Null
Copy-Item "$env:APPDATA\postretro\config\settings.toml" "$cfg\settings.toml"

$psi = [Diagnostics.ProcessStartInfo]::new("$root\target\debug\postretro-engine.exe")
$psi.WorkingDirectory = $root
$psi.UseShellExecute = $false
$psi.CreateNoWindow = $true
$psi.RedirectStandardError = $true
foreach ($a in '--app-name', $app, '--windowed', $Map) { $psi.ArgumentList.Add($a) }
$psi.Environment['TMP_VIDEO_OUT'] = "$out\$Name.mp4"
$psi.Environment['RUST_LOG'] = 'warn'
foreach ($k in $Vars.Keys) { $psi.Environment[$k] = [string]$Vars[$k] }

$p = [Diagnostics.Process]::Start($psi)
$err = $p.StandardError.ReadToEndAsync()
if (-not $p.WaitForExit($TimeoutMs)) { $p.Kill(); "$Name timed out, stopped" } else { "$Name exit $($p.ExitCode)" }
[IO.File]::WriteAllText("$out\$Name.err", $err.Result)