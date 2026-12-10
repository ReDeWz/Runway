@echo off
setlocal
cd /d "%~dp0"
if exist "target\release\devdock-app.exe" (
  start "" "target\release\devdock-app.exe"
) else (
  echo [Ranway] Release binary not found. Building first...
  cargo build --release -p devdock-app && start "" "target\release\devdock-app.exe"
)
endlocal
