param(
    [switch]$Package,
    [switch]$Offline,
    [string]$MinGwBin,
    [string]$Python = 'python',
    [string]$CargoHome = (Join-Path $PSScriptRoot '.cargo'),
    [string]$TargetDir = (Join-Path $PSScriptRoot 'target'),
    [string]$OutputPath = (Join-Path $PSScriptRoot 'Refseek-Desktop.exe')
)
$ErrorActionPreference = 'Stop'
$previousFlags = $env:CARGO_ENCODED_RUSTFLAGS
Push-Location -LiteralPath $PSScriptRoot
try {
    if (-not $MinGwBin) {
        $compiler = Get-Command gcc.exe -ErrorAction SilentlyContinue
        if ($compiler) { $MinGwBin = Split-Path -Parent $compiler.Source }
        elseif (Test-Path -LiteralPath 'C:\msys64\mingw64\bin\gcc.exe') {
            $MinGwBin = 'C:\msys64\mingw64\bin'
        }
    }
    if (-not $MinGwBin -or -not (Test-Path -LiteralPath (Join-Path $MinGwBin 'gcc.exe'))) {
        throw 'MinGW-w64 GCC is required. Run with -MinGwBin pointing to its bin folder. See ../docs/NATIVE_BUILDING.md.'
    }
    $env:CARGO_HOME = [IO.Path]::GetFullPath($CargoHome)
    $env:CARGO_TARGET_DIR = [IO.Path]::GetFullPath($TargetDir)
    $env:Path = $MinGwBin + ';' + $env:Path
    # Keep absolute checkout, dependency and generated source paths out of Rust diagnostics.
    $flags = @('-C','target-feature=+crt-static')
    foreach ($entry in @(@($PSScriptRoot, 'refseek'), @($env:CARGO_HOME, 'cargo'), @($env:CARGO_TARGET_DIR, 'target'))) {
        $prefix = $entry[0].TrimEnd('\','/')
        $flags += "--remap-path-prefix=$prefix=$($entry[1])"
        $flags += "--remap-path-prefix=$($prefix.Replace('\','/'))=$($entry[1])"
    }
    $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]31
    $cargoArgs = @('+stable-x86_64-pc-windows-gnu', 'build', '--release', '--locked', '--no-default-features')
    if ($Offline) { $cargoArgs += '--offline' }
    & cargo @cargoArgs
    if ($LASTEXITCODE -ne 0) { throw 'Rust build failed' }
    if ($Package) {
        & $Python -B tooling/package.py --binary (Join-Path $env:CARGO_TARGET_DIR 'x86_64-pc-windows-gnu/release/semantic-search-native.exe') --output $OutputPath
        if ($LASTEXITCODE -ne 0) { throw 'Packaging failed; prepare the matching assets first.' }
    }
}
finally { $env:CARGO_ENCODED_RUSTFLAGS = $previousFlags; Pop-Location }
