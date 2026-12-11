@echo off
chcp 65001 >nul
net session >nul 2>&1
if errorlevel 1 (
  echo 管理者として実行してください。右クリックから「管理者として実行」を選びます。
  pause
  exit /b 1
)
netsh advfirewall firewall delete rule name="VROS host" >nul 2>&1
netsh advfirewall firewall add rule name="VROS host" dir=in action=allow protocol=UDP localport=9000 profile=private,domain
echo UDP 9000 を許可しました (プライベートネットワークのみ)。
pause
