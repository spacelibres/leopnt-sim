@echo off
chcp 65001 >nul
setlocal

rem ============================================================
rem  Stop the hidden bridges started by the launch script.
rem  8772 attitude+GNSS / 8775 aircraft-serial / 8773 fly / 8774 rc
rem ============================================================

taskkill /F /IM starlink-attitude.exe >nul 2>nul
taskkill /F /IM starlink-fly.exe      >nul 2>nul
taskkill /F /IM starlink-rc.exe       >nul 2>nul

echo.
echo Bridges stopped: 8772 / 8775 / 8773 / 8774.
echo.
pause
endlocal
