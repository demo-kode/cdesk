@echo off
setlocal DisableDelayedExpansion
set "NO_COLOR="
set "TERM=xterm-256color"
set "COLORTERM=truecolor"
set "DESK_TITLE=cdesk"
set "WT=%LOCALAPPDATA%\Microsoft\WindowsApps\wt.exe"
if not "%~1"=="" goto here
if not exist "%WT%" goto here
"%~dp0cdesk.exe" --prepare-terminal
if errorlevel 1 goto here
"%WT%" -w new --maximized new-tab --profile cdesk-contrast --title "%DESK_TITLE%" --suppressApplicationTitle -d "%CD%\." "%~dp0cdesk.exe" %*
if not errorlevel 1 exit /b 0
:here
title %DESK_TITLE%
"%~dp0cdesk.exe" %*
if errorlevel 1 pause
