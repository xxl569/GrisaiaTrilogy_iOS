@chcp 65001 >nul
@echo off
setlocal EnableExtensions

set "REPO_DIR=%~dp0"
set "PROJECT_DIR=%REPO_DIR%project"
set "GODOT_EXE=U:\anti\yz\tools\godot\Godot_v4.3-stable_win64_console.exe"
set "ASSETS_DIR=U:\anti\yz\raw_games\乐园"
set "LOG_FILE=%REPO_DIR%godot_g3.log"

if not exist "%GODOT_EXE%" (
    echo [ERROR] 未找到 Godot 4.3 可执行文件: %GODOT_EXE%
    pause
    exit /b 2
)

if not exist "%PROJECT_DIR%\bin\grisaia_godot.dll" (
    echo [ERROR] 未找到 GDExtension 动态库: %PROJECT_DIR%\bin\grisaia_godot.dll
    pause
    exit /b 3
)

if not exist "%ASSETS_DIR%\image00.int" (
    echo [ERROR] 未找到纯净 iOS BYOA 资产目录或缺失 image00.int: %ASSETS_DIR%
    pause
    exit /b 4
)

if not exist "%ASSETS_DIR%\image01.int" (
    echo [ERROR] 缺失第三部双卷图像封包 image01.int: %ASSETS_DIR%
    pause
    exit /b 5
)

if not exist "%ASSETS_DIR%\scene.int" (
    echo [ERROR] 缺失第三部汉化剧本封包 scene.int: %ASSETS_DIR%
    pause
    exit /b 6
)

echo ============================================================
echo  灰色的乐园 - Godot 4.3 + Rust 原生引擎 iOS 单目录 1:1 试玩
echo  资产目录: %ASSETS_DIR%
echo  工程目录: %PROJECT_DIR%
echo  日志输出: %LOG_FILE%
echo ============================================================

"%GODOT_EXE%" --path "%PROJECT_DIR%" --resolution 1280x720 -- --profile grisaia3 --assets-dir "%ASSETS_DIR%" %* > "%LOG_FILE%" 2>&1
set "EXIT_CODE=%ERRORLEVEL%"
if not "%EXIT_CODE%"=="0" (
    echo [WARN] 进程退出码=%EXIT_CODE%，请查看日志: %LOG_FILE%
)
exit /b %EXIT_CODE%
