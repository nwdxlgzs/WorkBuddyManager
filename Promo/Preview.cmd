@echo off
setlocal
cd /d "%~dp0Continuity"
set HF_CLI_TELEMETRY_DISABLED=1
set HYPERFRAMES_NO_TELEMETRY=1
call npx.cmd --yes --prefer-offline --package=hyperframes@0.10.67 --package=@ffmpeg-installer/win32-x64@4.1.0 --package=@ffprobe-installer/win32-x64@5.1.0 hyperframes preview --background --open
if errorlevel 1 pause
endlocal
