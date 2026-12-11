@echo off
setlocal
cd /d "%~dp0"

where git >nul 2>&1 || (echo [ERROR] git not found. & pause & exit /b 1)
where gh  >nul 2>&1 || (echo [ERROR] gh not found. Run: winget install GitHub.cli & pause & exit /b 1)

if exist .repo_url goto :load_url

set /p URL="Enter GitHub Repository URL: "
if "%URL%"=="" (
  echo [ERROR] URL cannot be empty.
  pause
  exit /b 1
)
call echo %%URL%%>.repo_url

:load_url
set /p REPO=<.repo_url

if not exist .git (
  git init
  git branch -M main
)

git remote get-url origin >nul 2>&1
if errorlevel 1 (
  git remote add origin "%REPO%"
) else (
  git remote set-url origin "%REPO%"
)

git add -A
git commit -m "VROS v3" >nul 2>&1

git push -u origin main
if errorlevel 1 (
  echo [ERROR] git push failed. Check repository URL and permissions.
  pause
  exit /b 1
)

echo Waiting for GitHub Actions build to start...
timeout /t 10 /nobreak >nul

set "RID="
for /f "delims=" %%i in ('gh run list -R "%REPO%" --limit 1 --json databaseId --jq ".[0].databaseId"') do set "RID=%%i"

if "%RID%"=="" (
  echo [ERROR] Could not get workflow run ID.
  echo Check if .github/workflows/*.yml exists and you are logged in with 'gh auth login'.
  pause
  exit /b 1
)

echo Watching build ID: %RID%...
gh run watch %RID% -R "%REPO%" --exit-status
if errorlevel 1 (
  echo [ERROR] Build failed. Run: gh run view %RID% -R "%REPO%" --log-failed
  pause
  exit /b 1
)

if exist artifacts rmdir /s /q artifacts
gh run download %RID% -R "%REPO%" -D artifacts

echo.
echo Done! Check the 'artifacts' folder for vros_v3.ipa and vros_host_v3.zip.
explorer artifacts
pause
