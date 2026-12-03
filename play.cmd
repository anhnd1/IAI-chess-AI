@echo off
rem Builds (if needed) and starts Andy, then opens the game in your browser.
cd /d "%~dp0"
if not exist app\ui\dist\index.html (
  pushd app\ui
  if not exist node_modules call npm install || goto :fail
  call npm run build || goto :fail
  popd
)
cargo build --release -p andy -p andy-app || goto :fail
target\release\andy-app.exe
exit /b

:fail
echo Build failed.
pause
exit /b 1
