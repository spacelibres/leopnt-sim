@echo off
chcp 65001 >nul
setlocal
cd /d "%~dp0"
set "EXE=%~dp0target\release"

rem ============================================================
rem  Bridge launcher (hidden) for starlink flight navigation
rem    8772  attitude(COM4) + GNSS(COM3)   -  needed for GPS/Beidou trials
rem    8773  fly (drone WiFi 192.168.4.1:12354)
rem    8774  rc (USB serial console, auto-probe COM1-32)
rem    8775  aircraft serial(COM5)         -  aircraft's own USB serial link
rem  Edit the COM numbers on the lines below if you re-cable the modules.
rem  Every window is hidden; run the stop script in this folder to stop them.
rem ============================================================

rem Re-launch this script hidden, so no console window stays open.
if not "%~1"=="--hidden" (
    powershell -NoProfile -Command "Start-Process -WindowStyle Hidden -FilePath '%~f0' -ArgumentList '--hidden'"
    exit /b
)

rem Stop old bridges first (release COM ports).
taskkill /F /IM starlink-attitude.exe >nul 2>nul
taskkill /F /IM starlink-fly.exe      >nul 2>nul
taskkill /F /IM starlink-rc.exe       >nul 2>nul
rem wait ~4s (ping works even in non-interactive shells, timeout does not)
ping -n 5 127.0.0.1 >nul

rem Launch the three bridges hidden; Start-Process detaches them from this console.
powershell -NoProfile -Command "Start-Process -WindowStyle Hidden -FilePath '%EXE%\starlink-attitude.exe' -ArgumentList '--port','COM4','--gnss','COM3'"
powershell -NoProfile -Command "Start-Process -WindowStyle Hidden -FilePath '%EXE%\starlink-attitude.exe' -ArgumentList '--port','COM5','--http','8775'"
powershell -NoProfile -Command "Start-Process -WindowStyle Hidden -FilePath '%EXE%\starlink-fly.exe'"
powershell -NoProfile -Command "Start-Process -WindowStyle Hidden -FilePath '%EXE%\starlink-rc.exe'"

endlocal
