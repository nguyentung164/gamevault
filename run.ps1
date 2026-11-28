$ErrorActionPreference = "Stop"
$rustBin = Join-Path $env:USERPROFILE ".rustup\toolchains\stable-x86_64-pc-windows-msvc\bin"
if (Test-Path $rustBin) {
    $env:PATH = "$rustBin;$env:PATH"
}
cargo run @args
