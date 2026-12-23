# IntercomMonitor

Android端末のカメラ映像を家庭内LAN上のLinuxモニターに表示します。Android 9以降とLinux Mintを対象とします。

## 使い方

1. Linux Mint（64ビットIntel/AMD）では、Releaseの `.deb` をダウンロードし、ソフトウェアマネージャーで開くか、`sudo apt install ./intercom-monitor_1.3_amd64.deb` のように実際のファイル名を指定してインストールします。アプリケーションメニューの「インターホンモニター」または `intercom-monitor` コマンドから起動できます。単体実行ファイルを使う場合は、ユーザーが書き込めるディレクトリに置き、`chmod +x intercom-monitor-linux` で実行権限を付けてから起動します。ファイアウォールでUDP 50000とTCP 50001を家庭内LANに限って許可してください。
2. AndroidにAPKをインストールし、アプリを開いてカメラを許可します。Android 13以降では常駐通知も許可してください。画面には撮影状態とLinuxへの接続状態が表示されます。端末の電池最適化を解除し、電源を接続した状態でカメラを設置します。
3. 端末同士が接続されると映像と状態が表示されます。設定パネルの値は、`.deb` 版では `${XDG_CONFIG_HOME:-$HOME/.config}/intercom-monitor/config.toml`、単体実行ファイル版では実行ファイルの隣の `config.toml` に保存されます。両者の設定は別々です。F11で全画面を切り替え、Escで解除できます。矢印キーでパン、プラス・マイナスでズームできます。

通信に認証・暗号化はありません。信頼できる隔離されたLAN以外では使用しないでください。公開ネットワークやインターネットにポートを開放しないでください。

Androidは通知付きのフォアグラウンドサービスとして動作します。再起動後は端末をロック解除し、アプリを開いてください。長時間給電する端末は発熱・バッテリーの劣化や膨張がないか確認してください。

## 映像が表示されない場合

1. Linuxモニターを起動し、Androidと同じLANに接続してください。ゲストWi-Fiや端末間通信を遮断する設定は使用できません。
2. Androidで「Linuxを自動探索中」のままの場合は、Linuxの端末で `hostname -I` を実行し、Androidと同じLANのIPv4アドレスをAndroidの接続先欄に入力して「接続先を設定」を押してください。空欄にして設定すると自動検出に戻ります。
3. Linuxで `ss -lnt | grep ':50001'` を実行し、TCP 50001が待受中か確認してください。表示されない場合はLinuxモニターの起動状態を確認してください。Androidに「Linuxから応答がありません」と表示される場合は、指定先IPとファイアウォールも確認してください。
4. Linuxのファイアウォールが有効な場合、信頼できるLANに限ってUDP 50000（自動検出）とTCP 50001（映像）を許可してください。IP指定でもTCP 50001は必要です。例えばUFWでLANが `192.168.1.0/24` の場合は、実際のLANに置き換えて `sudo ufw allow from 192.168.1.0/24 to any port 50000 proto udp`、`sudo ufw allow from 192.168.1.0/24 to any port 50001 proto tcp` を実行します。
5. Androidで「カメラで撮影中」と「Linuxへ映像を送信中」の両方を確認してください。接続やカメラのエラーも同じ画面に表示されます。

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

Linuxの単体実行ファイル版は起動時または「更新確認」で公開済み最新Releaseを確認し、新しい `intercom-monitor-linux` をダウンロードして再起動します。実行ファイルのディレクトリへの書き込み権限が必要です。`.deb` 版は新しいReleaseを通知しますが、自動的には置き換えません。新しい `.deb` をダウンロードし、初回と同じ手順でインストールして更新してください。Androidは起動時と1日ごとに `intercom-camera.apk` を確認し、同じ署名の新しいAPKをダウンロードします。Androidアプリの「更新を適用」を押し、OSのインストーラーで更新してください。初回は不明なアプリのインストール許可が必要です。

Release公開時のGitHub Actionsはテスト後にLinuxバイナリ、Linux Mint向けamd64 `.deb`、署名済みAndroid APKをReleaseに追加します。Actions画面からタグを指定して手動実行すると、Releaseへのアップロードなしでビルドを検証できます。Androidの署名鍵を継続して安全に保管し、リポジトリには登録しないでください。Actionsには `ANDROID_KEYSTORE_BASE64`、`ANDROID_STORE_PASSWORD`、`ANDROID_KEY_ALIAS`、`ANDROID_KEY_PASSWORD` のSecretsが必要です。

Releaseタグは `Version1.3`、`Version1.10` のように指定します。Actionsは公開イベントのタグから両アプリのバージョンを設定します。AndroidのversionCodeは `メジャー × 1000 + マイナー` で、通信の16ビット制限によりマイナーは0〜999、versionCodeは65535以下です。`1.10` は `1.2` より新しいバージョンとして扱われます。ローカルビルドの既定は1.2です。

公開済みReleaseの再実行では元のタグのコミットが使われます。修正を含むコミットを公開し、そのコミットを対象に新しいReleaseを作成してください。古いLinux版は `Version1.2` タグを解釈できないため、1.2への初回更新はバイナリを手動で置き換えてください。