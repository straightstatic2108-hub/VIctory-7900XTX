param(
    [Parameter(Mandatory)]
    [string]$Exe
)

$ErrorActionPreference = 'Stop'
$title = Get-Item -LiteralPath $Exe
if ($title.PSIsContainer) {
    throw 'Pass the full path to the title executable.'
}

$build = Join-Path $PSScriptRoot '..\target\diag'
$victory = Join-Path $build 'victory.exe'
if (!(Test-Path -LiteralPath $victory -PathType Leaf)) {
    throw 'The VIctory diagnostics build is missing.'
}

$settings = @{
    VICTORY_GAME_DIR = $title.DirectoryName
    VICTORY_LOG = 'warn'
    VICTORY_LATE_WAIT = '3'
    VICTORY_RECORD = $null
    VICTORY_TIMELINE = $null
    VICTORY_CAPTURE = $null
    VICTORY_PRESENT_PLANE = $null
    VICTORY_KEYS = $null
}
$previous = @{}
Push-Location -LiteralPath $build
try {
    foreach ($name in $settings.Keys) {
        $previous[$name] = [Environment]::GetEnvironmentVariable($name, 'Process')
        [Environment]::SetEnvironmentVariable($name, $settings[$name], 'Process')
    }
    & $victory run $title.FullName --execute --console series-x
} finally {
    foreach ($name in $previous.Keys) {
        [Environment]::SetEnvironmentVariable($name, $previous[$name], 'Process')
    }
    Pop-Location
}
