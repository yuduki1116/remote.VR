# VROS v3

iPhoneをゴーグルに入れて使う無線VR。重い処理は全部PCがやり、iPhoneは映像の受信と表示だけをします。

```
iPhone ──(頭の向き + カメラ映像)──▶ PC ──(ホーム画面 / SteamVR → H.264)──▶ iPhone
```

## 使い方
1. `upload.bat` を実行(初回だけGitHubリポジトリのURLを入力)。ビルドが終わると `artifacts` に次の2つが出ます。
   - `vros_v3.ipa` → Sideloadlyでiphoneに入れる
   - `vros_host_v3.zip` → PCで展開する
2. PC: `setup_firewall.bat` を管理者として1回実行 → `start_vros.bat` で起動。画面に出るIPをメモ。
3. iPhone: VROSを開いてPCのIPを入力 → 「VRを開始」→ ゴーグルに入れる。
4. 画面を3回タップで終了。長押しで遅延などの表示を切り替え。

## ゲームパッド(PCにUSB/Bluetoothで接続)
| 操作 | 動作 |
|---|---|
| 左スティック / A | カーソル / 決定 |
| 右スティック | スクロール |
| LB / RB | ページ切り替え |
| B | ホームへ |
| Y | パススルーのオン・オフ |
| Start | 正面リセット |
| Back | SteamVRモードの切り替え |

## マイクラVRなど (Quest互換)
1. SteamからSteamVRを入れる
2. `setup_steamvr.bat` を1回実行
3. ホームの「SteamVRモード」をオン(または Back ボタン)
4. SteamVRを起動 → Vivecraftなどを起動(座って遊ぶモード、キーボード/マウスで操作)

戻すときは `remove_steamvr.bat`。

## 調整
- 回転が逆: iPhoneアプリの「回転が逆のときはオン」
- レンズの歪み・中心位置: iPhoneアプリの「レンズ補正」
- IPD・視野角・ビットレート・エンコーダー: ホームの「設定」(`settings.json` に保存)
- 起動するアプリ: `apps.json` (name と target を編集)

## まだできていないこと / 未検証
- iPhoneアプリはXcodeでのビルドを私の環境で確認できていません(ビルドエラーが出たらログを貼ってください)。
- AMDエンコード(AMF)、SteamVRドライバー、画面キャプチャ(ddagrab)は実機で未検証です。ホームの描画・通信・H.264配信は疑似iPhoneで通しテスト済みです。
- VRコントローラーのエミュレートは未対応(座ってキーボード/マウスで遊ぶモードのみ)。
- ホーム画面のWebブラウザ、仮想タブレットは未実装。
