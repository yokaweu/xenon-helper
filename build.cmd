@echo off
setlocal
cd /d "%~dp0"
where cargo >nul 2>nul || set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
cargo build --release || exit /b 1
if not exist dist mkdir dist
copy /y target\release\XenonHelper.exe "dist\Xenon Helper.exe" >nul
echo Done: dist\Xenon Helper.exe
