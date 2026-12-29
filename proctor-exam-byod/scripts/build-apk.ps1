# Build Rust Core (.so) + Android APK (Windows PowerShell)
param(
    [ValidateSet("debug", "release")]
    [string]$BuildType = "debug"
)

$ErrorActionPreference = "Stop"
$RepoRoot = Split-Path -Parent $PSScriptRoot
$RustDir = Join-Path $RepoRoot "rust-core"
$AndroidDir = Join-Path $RepoRoot "android"
$JniLibsDir = Join-Path $AndroidDir "app\src\main\jniLibs"

# Auto-detect portable toolchain if environment variables are not set
if (-not $env:JAVA_HOME) {
    $portableJdkRoot = Join-Path $env:LOCALAPPDATA "Tools\jdk17"
    if (Test-Path $portableJdkRoot) {
        $jdkSub = Get-ChildItem $portableJdkRoot -Directory | Select-Object -First 1
        if ($jdkSub) { $env:JAVA_HOME = $jdkSub.FullName }
    }
}
if (-not $env:ANDROID_HOME) {
    $defaultSdk = Join-Path $env:LOCALAPPDATA "Android\Sdk"
    if (Test-Path $defaultSdk) { $env:ANDROID_HOME = $defaultSdk }
}
if (-not $env:ANDROID_NDK_HOME -and $env:ANDROID_HOME) {
    $ndkParent = Join-Path $env:ANDROID_HOME "ndk"
    if (Test-Path $ndkParent) {
        $ndkSub = Get-ChildItem $ndkParent -Directory | Sort-Object Name -Descending | Select-Object -First 1
        if ($ndkSub) { $env:ANDROID_NDK_HOME = $ndkSub.FullName }
    }
}
if ($env:JAVA_HOME) {
    $env:PATH = "$($env:JAVA_HOME)\bin;$env:PATH"
}
$portableGradle = Join-Path $env:LOCALAPPDATA "Tools\gradle\gradle-8.11.1\bin"
if ((Test-Path $portableGradle) -and -not (Get-Command gradle -ErrorAction SilentlyContinue)) {
    $env:PATH = "$portableGradle;$env:PATH"
}

Write-Host "JAVA_HOME=$env:JAVA_HOME"
Write-Host "ANDROID_HOME=$env:ANDROID_HOME"
Write-Host "ANDROID_NDK_HOME=$env:ANDROID_NDK_HOME"

Write-Host "=== 1. Pastikan target Android Rust terpasang ===" -ForegroundColor Cyan
rustup target add aarch64-linux-android armv7-linux-androideabi

Write-Host "=== 2. Pastikan cargo-ndk terpasang ===" -ForegroundColor Cyan
if (-not (Get-Command cargo-ndk -ErrorAction SilentlyContinue)) {
    cargo install cargo-ndk --locked
}

Write-Host "=== 3. Compile Rust cdylib (arm64-v8a & armeabi-v7a) ===" -ForegroundColor Cyan
New-Item -ItemType Directory -Force -Path $JniLibsDir | Out-Null
Push-Location $RustDir
try {
    cargo ndk -t arm64-v8a -t armeabi-v7a -o $JniLibsDir build --release
} finally {
    Pop-Location
}

Write-Host "=== 4. Build Android APK ($BuildType) ===" -ForegroundColor Cyan
Push-Location $AndroidDir
try {
    $Task = if ($BuildType -eq "release") { "assembleRelease" } else { "assembleDebug" }
    if (Test-Path ".\gradlew.bat") {
        .\gradlew.bat $Task
    } else {
        gradle $Task
    }
} finally {
    Pop-Location
}

$ApkPath = Join-Path $AndroidDir "app\build\outputs\apk\$BuildType"
Write-Host "=== SELESAI! Cek APK di: $ApkPath ===" -ForegroundColor Green
