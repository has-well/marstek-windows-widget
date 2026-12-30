@echo off
rem Runs the tests and builds MarstekWidget-Setup.exe. Needs Rust and the C++ build tools of Visual Studio.
setlocal
cd /d "%~dp0"
cargo test --workspace || exit /b 1
cargo build --release --locked --package marstek-widget || exit /b 1
copy /y target\release\MarstekWidget.exe MarstekWidget-Setup.exe >nul || exit /b 1
echo Created MarstekWidget-Setup.exe
