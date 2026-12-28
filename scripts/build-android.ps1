param(
    [string]$Target = "aarch64",
    [switch]$Release
)

$ErrorActionPreference = "Stop"
$cargoToml = Join-Path $PSScriptRoot "..\src-tauri\Cargo.toml"
$orig = Get-Content $cargoToml -Raw

# Force NDK API 26 linker so libaaudio.so resolves cleanly for cpal/Oboe
if ($env:NDK_HOME) {
    $llvmBin = Join-Path $env:NDK_HOME "toolchains\llvm\prebuilt\windows-x86_64\bin"
    $env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER = Join-Path $llvmBin "aarch64-linux-android26-clang.cmd"
    $env:CARGO_TARGET_ARMV7_LINUX_ANDROIDEABI_LINKER = Join-Path $llvmBin "armv7a-linux-androideabi26-clang.cmd"
}

try {
    $patched = $orig -replace 'crate-type = \["rlib"\]', 'crate-type = ["staticlib", "cdylib", "rlib"]'
    Set-Content -Path $cargoToml -Value $patched -NoNewline

    $argsList = @("tauri", "android", "build", "--apk", "--target", $Target)
    if (-not $Release) {
        $argsList += "--debug"
    }
    Write-Host "Running: npx $($argsList -join ' ')"
    & npx @argsList
    if ($LASTEXITCODE -ne 0) {
        exit $LASTEXITCODE
    }
} finally {
    Set-Content -Path $cargoToml -Value $orig -NoNewline
    Write-Host "Restored Windows-safe crate-type = [rlib] in src-tauri/Cargo.toml"
}
