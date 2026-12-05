@echo off
REM EasyDroid AOSP 12 build progress - Windows entry point.
REM
REM Why this exists: many machines have PowerShell's execution policy set to
REM Restricted, so running a .ps1 directly fails with "running scripts is
REM disabled". -ExecutionPolicy Bypass applies to this one invocation only and
REM leaves the system setting alone, which is safer than Set-ExecutionPolicy.
REM
REM Usage:
REM   scripts\build-progress.cmd            show once
REM   scripts\build-progress.cmd -Watch     refresh every 15 seconds
REM
REM All arguments are passed through to build-progress.ps1 unchanged.
REM
REM NOTE: keep this file ASCII-only. cmd.exe reads a .cmd file in the OEM code
REM page, so a UTF-8 comment with non-ASCII text gets split into fragments that
REM it then tries to execute as commands.

setlocal
set "SCRIPT=%~dp0build-progress.ps1"

if not exist "%SCRIPT%" (
    echo [error] not found: "%SCRIPT%"
    exit /b 1
)

powershell -NoProfile -ExecutionPolicy Bypass -File "%SCRIPT%" %*
exit /b %ERRORLEVEL%
