@echo off
setlocal
set "PORT=8769"
for /f "tokens=5" %%a in ('netstat -ano ^| findstr /r /c:":%PORT% .*LISTENING"') do (
  taskkill /F /PID %%a >nul 2>nul
)
echo [%PORT%] viewer server stopped.
