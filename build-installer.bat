@echo off
setlocal EnableExtensions
chcp 65001 >nul
cd /d "%~dp0"
title DEMusic Installer Builder

echo ========================================
echo       DEMusic Installer Builder
echo ========================================
echo.

where.exe node.exe >nul 2>&1
if errorlevel 1 goto node_missing

where.exe cargo.exe >nul 2>&1
if errorlevel 1 goto rust_missing

echo [1/2] Installing project dependencies...
call npm.cmd install
if errorlevel 1 goto build_error

echo.
echo [2/2] Building DEMusic and NSIS installer...
call npm.cmd run tauri build
if errorlevel 1 goto build_error

echo.
echo [DONE] DEMusic installer was created successfully.
set "INSTALLER_DIR=%~dp0src-tauri\target\release\bundle\nsis"
if exist "%INSTALLER_DIR%" start "" "%INSTALLER_DIR%"
echo Installer folder:
echo %INSTALLER_DIR%
echo.
pause
exit /b 0

:node_missing
echo [ERROR] Node.js was not found.
echo Install Node.js from https://nodejs.org/
echo Restart this file after installation.
echo.
pause
exit /b 1

:rust_missing
echo [ERROR] Rust and Cargo were not found.
echo Install Rust from https://rustup.rs/
echo Restart this file after installation.
echo.
pause
exit /b 1

:build_error
echo.
echo [ERROR] The installer build failed.
echo Read the error messages above this line.
echo.
pause
exit /b 1
