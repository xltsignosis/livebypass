$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
if (!(Test-Path vendor/mingw64/bin/dlltool.exe)) {
    $winlibs = Get-ChildItem vendor/WinLibs*.zip -ErrorAction SilentlyContinue | Sort-Object LastWriteTime -Descending | Select-Object -First 1
    if ($winlibs) {
        tar -xf $winlibs.FullName -C vendor 'mingw64/bin/as.exe' 'mingw64/bin/dlltool.exe' 'mingw64/bin/*.dll'
        if ($LASTEXITCODE) {exit $LASTEXITCODE}
        Copy-Item vendor/mingw64/bin/as.exe vendor/mingw64/bin/x86_64-w64-mingw32-as.exe
    } elseif (!(Get-Command dlltool.exe -ErrorAction SilentlyContinue)) {
        throw 'Falta WinLibs. Consulta README.md para preparar vendor/.'
    }
}
$env:Path="$PSScriptRoot\vendor\mingw64\bin;$env:Path"
cargo +stable-x86_64-pc-windows-gnu build --release --locked
if ($LASTEXITCODE) {exit $LASTEXITCODE}
if (!(Test-Path target/release/ffmpeg.exe)) {
    $ffmpeg = Get-ChildItem vendor/FFmpeg*.zip -ErrorAction SilentlyContinue | Sort-Object LastWriteTime -Descending | Select-Object -First 1
    if (!$ffmpeg) {throw 'Falta el ZIP de FFmpeg en vendor/. Consulta README.md.'}
    tar -xf $ffmpeg.FullName -C target/release --strip-components 2 "*/bin/ffmpeg.exe"
    if ($LASTEXITCODE) {exit $LASTEXITCODE}
}
New-Item -ItemType Directory -Force Studio | Out-Null
if (!(Test-Path Studio/RustStudio.exe) -or (Get-FileHash target/release/rust-obs.exe).Hash -ne (Get-FileHash Studio/RustStudio.exe).Hash) {
    Copy-Item target/release/rust-obs.exe Studio/RustStudio.exe
}
if (!(Test-Path Studio/ffmpeg.exe) -or (Get-FileHash target/release/ffmpeg.exe).Hash -ne (Get-FileHash Studio/ffmpeg.exe).Hash) {
    Copy-Item target/release/ffmpeg.exe Studio/ffmpeg.exe
}
