# Install a Vulkan loader beside the smoke-test copy of Ferrite, and point it at
# the runner's software ICD. The two DLLs serve different purposes. Neither is
# added to the release ZIP.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Package)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$version = '1.4.363.0'
$expected = [ordered]@{
    'Vulkan-Headers' = '262e4fabdcea0e13c18aac831b2ad6d99d17c83ae0e740d658792a5f48985befe128e9cd6e69309b21580eda17aecf564359379344300bf2a352a95830f9f944'
    'Vulkan-Loader' = 'dc1884b0af24b94c974aa4526e3534625a187effe21088adfebeda94179ebe5ee789e7839765f20a1b1a460aa05a64bf1247310dc5649e61ba90dcb8647915b9'
}
$roots = @(
    (Join-Path $env:ProgramFiles 'Google\Chrome\Application')
    (Join-Path ${env:ProgramFiles(x86)} 'Microsoft\Edge\Application')
) | Where-Object { Test-Path $_ }
$icd = Get-ChildItem -Path $roots -Recurse -Filter vk_swiftshader_icd.json |
    Sort-Object LastWriteTime -Descending | Select-Object -First 1
if (!$icd) { throw 'No Chrome or Edge SwiftShader Vulkan ICD found on the test runner.' }
$driver = Join-Path $icd.DirectoryName ((Get-Content -Raw $icd.FullName | ConvertFrom-Json).ICD.library_path)
if (!(Test-Path -PathType Leaf $driver)) { throw "Missing SwiftShader driver: $driver" }
$work = New-Item -ItemType Directory -Path (Join-Path $env:RUNNER_TEMP 'vulkan-smoke-loader')
$prefix = Join-Path $work 'installed'
foreach ($repo in $expected.Keys) {
    $tar = Join-Path $work "$repo.tar.gz"
    Invoke-WebRequest "https://github.com/KhronosGroup/$repo/archive/vulkan-sdk-$version.tar.gz" -OutFile $tar
    if ((Get-FileHash $tar -Algorithm SHA512).Hash -ne $expected[$repo]) { throw "Digest mismatch: $repo" }
    tar -C $work -xf $tar
    $src = Join-Path $work "$repo-vulkan-sdk-$version"
    $build = Join-Path $work "build-$repo"
    $opts = if ($repo -eq 'Vulkan-Headers') {
        @('-DVULKAN_HEADERS_ENABLE_TESTS=OFF', '-DVULKAN_HEADERS_ENABLE_MODULE=OFF')
    } else {
        @('-DBUILD_TESTS=OFF', '-DUPDATE_DEPS=OFF', "-DVULKAN_HEADERS_INSTALL_DIR=$prefix")
    }
    cmake -S $src -B $build -A x64 "-DCMAKE_INSTALL_PREFIX=$prefix" "-DCMAKE_PREFIX_PATH=$prefix" @opts
    cmake --build $build --config Release --target install --parallel 2
}
Copy-Item -LiteralPath (Join-Path $prefix 'bin/vulkan-1.dll') -Destination $Package
$env:VK_ICD_FILENAMES = $icd.FullName
$env:VK_DRIVER_FILES = $icd.FullName
Write-Host "Khronos Vulkan loader $version with SwiftShader ICD $($icd.FullName)"
