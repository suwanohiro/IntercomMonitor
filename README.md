# IntercomMonitor

Android端末のカメラ映像を家庭内LAN上のLinuxモニターに表示します。Android 9以降とLinux Mintを対象とします。

## 使い方

1. Linuxでは実行ファイルをユーザーが書き込めるディレクトリに置き、実際のファイル名に合わせて `chmod +x intercom-monitor`（Release版は `intercom-monitor-linux`）で実行権限を付けてから起動します。ファイアウォールでUDP 50000とTCP 50001を家庭内LANに限って許可してください。
2. AndroidにAPKをインストールし、アプリを開いてカメラを許可します。Android 13以降では常駐通知も許可してください。端末の電池最適化を解除し、電源を接続した状態でカメラを設置します。
3. 端末同士が接続されると映像と状態が表示されます。設定パネルの値は実行ファイルの隣の `config.toml` に保存されます。F11で全画面を切り替え、Escで解除できます。矢印キーでパン、プラス・マイナスでズームできます。

通信に認証・暗号化はありません。信頼できる隔離されたLAN以外では使用しないでください。公開ネットワークやインターネットにポートを開放しないでください。

Androidは通知付きのフォアグラウンドサービスとして動作します。再起動後は端末をロック解除し、アプリを開いてください。長時間給電する端末は発熱・バッテリーの劣化や膨張がないか確認してください。

## ビルドとテスト

Linux:

```sh
sudo apt install build-essential pkg-config libx11-dev libxkbcommon-dev libwayland-dev libgl1-mesa-dev libxcb-shape0-dev libxcb-xfixes0-dev fonts-noto-cjk
cargo test --locked
cargo build --locked --release
```

AndroidにはJDK 17、Android SDK 35が必要です。

```sh
cd android
./gradlew testDebugUnitTest assembleDebug
```

デバッグAPKは `android/app/build/outputs/apk/debug/` に生成されます。デバッグ署名とリリース署名は異なるため、デバッグ版からリリース版への上書き更新はできません。

## 更新とリリース

Linuxは起動時または「更新確認」で公開済み最新Releaseを確認し、新しい `intercom-monitor-linux` をダウンロードして再起動します。実行ファイルのディレクトリへの書き込み権限が必要です。Androidは起動時と1日ごとに `intercom-camera.apk` を確認し、同じ署名の新しいAPKをダウンロードします。Androidアプリの「更新を適用」を押し、OSのインストーラーで更新してください。初回は不明なアプリのインストール許可が必要です。

Release公開時のGitHub Actionsはテスト後にLinuxバイナリと署名済みAndroid APKをReleaseに追加します。Androidの署名鍵を継続して安全に保管し、リポジトリには登録しないでください。Actionsには `ANDROID_KEYSTORE_BASE64`、`ANDROID_STORE_PASSWORD`、`ANDROID_KEY_ALIAS`、`ANDROID_KEY_PASSWORD` のSecretsが必要です。

次のReleaseタグは `Version1.2` です。以降は `Version1.3`、`Version1.10` のように指定します。Actionsは公開イベントのタグから両アプリのバージョンを設定します。AndroidのversionCodeは `メジャー × 1000 + マイナー` で、通信の16ビット制限によりマイナーは0〜999、versionCodeは65535以下です。`1.10` は `1.2` より新しいバージョンとして扱われます。ローカルビルドの既定は1.2です。

公開済みReleaseの再実行では元のタグのコミットが使われます。修正を含むコミットを公開し、そこを対象に `Version1.2` のReleaseを作成してください。古いLinux版は `Version1.2` タグを解釈できないため、1.2への初回更新はバイナリを手動で置き換えてください。