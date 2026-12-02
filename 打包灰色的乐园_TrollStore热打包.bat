@chcp 65001 >nul
@echo off
setlocal EnableExtensions

set "REPO_DIR=%~dp0"
set "GODOT_EXE=U:\anti\yz\tools\godot\Godot_v4.3-stable_win64_console.exe"
set "LDID_EXE=U:\anti\yz\tools\ldid.exe"
set "BUILD_DIR=%REPO_DIR%build\ios"
set "SHELL_ZIP=%BUILD_DIR%\Grisaia3_Shell.zip"
set "OUT_PCK=%BUILD_DIR%\Grisaia3_iOS.pck"
set "OUT_IPA=%BUILD_DIR%\Grisaia3_TrollStore.ipa"
set "REPORT_JSON=%REPO_DIR%reports\ipa_report_g3.json"
set "ENT_PLIST=%REPO_DIR%Entitlements_TrollStore.plist"

if not exist "%GODOT_EXE%" (
    echo [ERROR] 未找到 Godot 4.3 可执行文件: %GODOT_EXE%
    pause
    exit /b 2
)

if not exist "%SHELL_ZIP%" (
    echo [ERROR] 未找到云端编译母包壳: %SHELL_ZIP%
    echo 请先从 GitHub Actions Artifacts 下载 Grisaia3_Shell.zip 并放置到 build\ios\ 目录下。
    pause
    exit /b 3
)

if not exist "%BUILD_DIR%" mkdir "%BUILD_DIR%"

echo ============================================================
echo  《灰色的乐园》Windows 本地 3 秒热打包 (TrollStore .ipa)
echo  母包壳 : %SHELL_ZIP%
echo  输出包 : %OUT_IPA%
echo ============================================================

echo [1/3] 导出最新 Godot 4.3 PCK ...
python "%REPO_DIR%tools\package_trollstore_ipa.py" export-pck --godot "%GODOT_EXE%" --project "%REPO_DIR%project" --preset "iOS_Grisaia3" --profile grisaia3 --output "%OUT_PCK%"
if errorlevel 1 (
    echo [FAIL] export-pck 失败！
    pause
    exit /b 10
)

echo [2/3] 注入最新 PCK 并重签生成 TrollStore IPA ...
set "SYNC_ARG="
if exist "%BUILD_DIR%\Grisaia3_iOS.app\Info.plist" set SYNC_ARG=--sync-app-dir "%BUILD_DIR%\Grisaia3_iOS.app"
set "LDID_ARG="
if exist "%LDID_EXE%" set LDID_ARG=--ldid "%LDID_EXE%"
python "%REPO_DIR%tools\package_trollstore_ipa.py" package --app-shell "%SHELL_ZIP%" --pck "%OUT_PCK%" --output "%OUT_IPA%" --profile grisaia3 --entitlements "%ENT_PLIST%" %LDID_ARG% %SYNC_ARG%
if errorlevel 1 (
    echo [FAIL] package 失败！
    pause
    exit /b 11
)

echo [3/3] 全项验真 TrollStore IPA ...
python "%REPO_DIR%tools\package_trollstore_ipa.py" verify-ipa --ipa "%OUT_IPA%" --profile grisaia3 --report "%REPORT_JSON%"
if errorlevel 1 (
    echo [FAIL] verify-ipa 未通过！详情请见 %REPORT_JSON%
    pause
    exit /b 12
)

echo ============================================================
echo  [SUCCESS] 热打包与全项验真全部通过！
echo  成品路径: %OUT_IPA%
echo  验真报告: %REPORT_JSON%
echo ============================================================
exit /b 0
