# Run from the extracted Windows ZIP. Use -Desktop to open and resize a window too.
[CmdletBinding()]
param([switch]$Desktop)
$ErrorActionPreference = 'Stop'
if ([Environment]::OSVersion.Platform -ne 'Win32NT') { throw 'Run this check on Windows.' }
$package = $PSScriptRoot
$out = Join-Path ([IO.Path]::GetTempPath()) ('ferrite-smoke-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $out | Out-Null
Write-Host "Evidence: $out"
function Run-FerriteTool([string]$name, [string[]]$argv, [string]$log) {
    # Start-Process requires one correctly quoted command line on Windows.
    $quoted = foreach ($arg in $argv) {
        if ($arg.Contains('"') -or $arg.EndsWith('\')) { throw "Unsupported smoke-test argument: $arg" }
        '"' + $arg + '"'
    }
    $proc = Start-Process -FilePath (Join-Path $package $name) -ArgumentList ($quoted -join ' ') -PassThru -WorkingDirectory $out -RedirectStandardOutput (Join-Path $out "$log.out") -RedirectStandardError (Join-Path $out "$log.err")
    if (-not $proc.WaitForExit(180000)) { $proc.Kill(); throw "$name timed out; see $out" }
    $proc.WaitForExit()
    if ($proc.ExitCode -ne 0) { throw "$name exited $($proc.ExitCode); see $out" }
}
Run-FerriteTool 'ferrite.exe' @('--test-llvm') 'llvm-engines'
Copy-Item -Recurse (Join-Path $package 'games') $out
foreach ($example in 'demo', 'demo-c', 'demo-bas') {
    Run-FerriteTool 'zxc.exe' @('build', (Join-Path $out "games\kit\$example")) "build-$example"
}
# A host-built tape and a tape built by the Windows compiler must agree.
$anthology = Join-Path $out 'games\anthology'
$projects = @(Get-ChildItem -LiteralPath $anthology -Filter 'ferrite-game.toml' -Recurse -File)
if ($projects.Count -ne 21) { throw "Expected twenty games and the alternative BASIC edition." }
$projects += Get-Item -LiteralPath (Join-Path $out 'games\cinder-convoy\ferrite-game.toml')
$projects += Get-Item -LiteralPath (Join-Path $out 'games\showcase\ferrite-game.toml')
foreach ($demo in 'lantern-signals', 'pocket-rhythm') {
    $projects += Get-Item -LiteralPath (Join-Path $out "games\examples\$demo\ferrite-game.toml")
}
foreach ($manifest in $projects) {
    $project = $manifest.DirectoryName
    $build = Join-Path $project 'build'
    $tapes = @(Get-ChildItem -LiteralPath $build -Filter '*.tap' -File)
    if ($tapes.Count -ne 1) { throw "Expected one TAP in $build" }
    $tapes += Get-Item -LiteralPath ([IO.Path]::ChangeExtension($tapes[0].FullName, 'fdbg'))
    if ($project -eq (Join-Path $out 'games\showcase')) {
        $tapes += Get-Item -LiteralPath (Join-Path $build 'glimmerwood.tzx')
    }
    $expected = @{}
    foreach ($tape in $tapes) {
        $expected[$tape.FullName] = (Get-FileHash -LiteralPath $tape.FullName -Algorithm SHA256).Hash
        Remove-Item -LiteralPath $tape.FullName
    }
    Run-FerriteTool 'zxc.exe' @('build', $project) ("rebuild-" + $tapes[0].BaseName)
    foreach ($path in $expected.Keys) {
        if ((Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -ne $expected[$path]) {
            throw "Rebuilt tape differs from the one in the ZIP: $path"
        }
    }
}
$tape = Join-Path $out 'games\kit\demo-c\build\kitdemoc.tap'
if (!(Test-Path $tape)) { throw "Expected tape is missing: $tape" }
$config = Join-Path $out 'smoke.toml'
Run-FerriteTool 'ferrite.exe' @('--config', $config, '--no-audio', '--model', '48k', '--headless', '--test-ui', '--frames', '200', '--size', '960x720', '--screenshot', 'screen.png', $tape) 'headless'
foreach ($image in 'screen.png', 'screen-gpu.png') {
    if (!(Test-Path (Join-Path $out $image))) { throw "Missing $image; inspect headless.err" }
}
if ($Desktop) {
    Run-FerriteTool 'ferrite.exe' @('--config', $config, '--no-audio', '--model', '48k', '--exit-after', '150', '--resize-test', $tape) 'desktop'
}
[Environment]::OSVersion.VersionString | Out-File (Join-Path $out 'windows-version.txt')
Write-Host "Passed. Logs and screenshots: $out"
