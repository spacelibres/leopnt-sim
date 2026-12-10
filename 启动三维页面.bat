@echo off
setlocal
cd /d "%~dp0"

set "PORT=8769"
set "DIR=viewer\web"
rem Default full-simulation (Ku passive positioning). Use view=joint for joint navigation. Append hardware=1 for real input.
set "URL=http://127.0.0.1:%PORT%/?view=flight"
set "PY=C:\Users\win11\AppData\Local\Programs\Python\Python313\python.exe"
if not exist "%PY%" set "PY=python"

netstat -ano | findstr /r /c:":%PORT% .*LISTENING" >nul
if not errorlevel 1 (
  echo [%PORT%] server already running - opening page...
  start "" "%URL%"
  exit /b 0
)

echo Starting 3D viewer : %URL%
echo root : %DIR%    port : %PORT%
echo (close this window to stop the server)
start "" "%URL%"
"%PY%" -m http.server %PORT% -d "%DIR%"
echo.
echo server stopped.
pause
