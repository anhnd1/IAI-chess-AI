@echo off
rem Builds Andy (UI and programs, so they always match) and starts it.
rem Arguments go to andy-app, e.g. play.cmd --lan (see play-lan.cmd).
cd /d "%~dp0"
tasklist /fi "imagename eq andy-app.exe" | find /i "andy-app.exe" >nul && (
  echo Andy is already running. Close the Andy window first, then run play.cmd again.
  pause
  exit /b 1
)
pushd app\ui
if not exist node_modules call npm install || goto :fail
call npm run build || goto :fail
popd
cargo build --release -p andy -p andy-app || goto :fail
target\release\andy-app.exe %*
exit /b

:fail
echo Build failed.
pause
exit /b 1
