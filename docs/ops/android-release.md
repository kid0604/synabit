# Phát hành: Android và desktop

Hai đường phát hành, khác nhau hoàn toàn:

- **Android:** CI build một AAB đã ký trên mỗi lần push vào `main` (`.github/workflows/android.yml`); người phát hành
  tải artifact và upload lên Google Play Console bằng tay. Không có bước nào tự đẩy lên Play.
- **Desktop:** push một tag `v*` → `.github/workflows/release.yml` chạy toàn bộ checks, build bốn bộ cài, tạo một GitHub
  Release dạng **draft**; bấm Publish thì updater trong app mới thấy bản mới.

Tài liệu liên quan: [`../architecture.md`](../architecture.md), [`../features/safe.md`](../features/safe.md) (Safe
dùng `SecureStore` trên Android), chính sách WebView trong `CLAUDE.md`.

---

## 1. Phiên bản

### 1.1 Nơi ghi phiên bản

Một phiên bản `x.y.z` nằm ở năm file và đổi cùng nhau trong một commit "Version x.y.z":
`package.json`, `package-lock.json`, `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock`, `src-tauri/tauri.conf.json`.

### 1.2 `versionCode` của Android

Tauri CLI tính `versionCode = major × 1.000.000 + minor × 1.000 + patch` từ `version` của `tauri.conf.json` và ghi vào
`src-tauri/gen/android/app/tauri.properties` (`tauri.android.versionName`, `tauri.android.versionCode`) mỗi lần build.
`app/build.gradle.kts` đọc hai khoá đó. File này do CLI sinh và bị gitignore; nội dung của nó trên đĩa chỉ là của lần
build gần nhất. Ví dụ: `0.9.43` → `9043`.

Hệ quả:

- Hậu tố prerelease bị bỏ qua: `0.9.7-1`, `0.9.7-2` cùng ra `9007`. Play từ chối upload trùng `versionCode`, nên muốn
  một bản Play mới thì tăng `patch` (hoặc pin `bundle.android.versionCode` trong `tauri.conf.json`, hiện không pin).
- `patch` và `minor` phải dưới 1.000.

## 2. Cấu hình build Android

### 2.1 File nào là của repo

`src-tauri/gen/android/` được track một phần. **Track:** `app/build.gradle.kts`, `app/proguard-rules.pro`,
`app/src/main/AndroidManifest.xml`, mã Kotlin/Java trong `app/src/main/java/com/synabit/app/`, `build.gradle.kts`,
`settings.gradle`, `buildSrc/`, Gradle wrapper, `gradle.properties`. **Do Tauri CLI sinh, gitignore:**
`tauri.settings.gradle`, `app/tauri.build.gradle.kts`, `app/proguard-tauri.pro`, `app/tauri.properties`, `jniLibs`,
`assets/tauri.conf.json`. Vì vậy trên một checkout sạch Gradle không chạy được cho tới khi `tauri android build` đã chạy
một lần; lint phải chạy sau bước build (§5).

### 2.2 Thông số

| Mục | Giá trị | Ở đâu |
| --- | --- | --- |
| `applicationId` / `namespace` | `com.synabit.app` | `app/build.gradle.kts` |
| `minSdk` | 24 | như trên; WebView hệ thống, xem `CLAUDE.md` |
| `targetSdk` / `compileSdk` | 36 | như trên |
| `ndkVersion` | `27.1.12297006`, pin cứng | như trên và `android.yml`; NDK khác cho căn trang 16 KB khác |
| AGP / Kotlin / Gradle | 8.11.0 / 1.9.25 / 8.14.3 | `build.gradle.kts`, `gradle-wrapper.properties` |
| JDK | 17 (Temurin trong CI) | `android.yml` |
| ABI cho Play | `aarch64` + `x86_64` | `npm run build:android:play` |
| Release Rust | `lto = "thin"`, `codegen-units = 1`, `strip = true` | `[profile.release]` của `src-tauri/Cargo.toml` |
| Cleartext | `usesCleartextTraffic = false` ở release, `true` ở debug | `manifestPlaceholders` |
| Backup | `android:allowBackup="false"` | `AndroidManifest.xml` |

Không có 32-bit: máy `armeabi-v7a` không được Play phục vụ. `minSdk 24` vẫn có nghĩa — máy 64-bit chạy Android 7 vẫn cài
được. `x86_64` là cho Chromebook và emulator của bên review. `allowBackup="false"` vì backup mặc định đẩy cả vault và
SQLite dạng rõ lên Google Drive; thay vào đó là archive vault do người dùng xuất (`vault_archive.rs`, Settings trên
mobile).

Build không cần biến môi trường hay credential nào (`src-tauri/build.rs` chỉ gọi `tauri_build::build()`).

## 3. Ký

- Upload keystore: `src-tauri/synabit-release-key.jks`. Mật khẩu và alias: `src-tauri/gen/android/keystore.properties`
  với các khoá `storeFile`, `storePassword`, `keyAlias`, `keyPassword`. `storeFile` tương đối với
  `src-tauri/gen/android/` (`rootProject`), nên ở máy dev là `../../synabit-release-key.jks`.
- Cả hai bị gitignore (`*.jks`, `keystore.properties` ở `.gitignore` gốc). Sao lưu cả hai ra ngoài máy: mất upload key là
  phải xin Google reset.
- `app/build.gradle.kts` chỉ gắn `signingConfig` khi `keystore.properties` tồn tại (`hasKeystore`). Không có thì bundle
  **không ký** thay vì build thất bại sau mười mấy phút biên dịch Rust; R8 vẫn chạy nên bản không ký vẫn chứng minh
  code biên dịch và keep rule còn.
- CI dựng lại keystore từ bốn secret của repo GitHub: `ANDROID_KEYSTORE_BASE64` (file `.jks` đã base64, không xuống
  dòng), `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS`, `ANDROID_KEY_PASSWORD`; ghi `gen/android/release.jks` và một
  `keystore.properties` với `storeFile=release.jks`. Thiếu secret (fork, PR từ fork) thì chỉ cảnh báo.
- Play App Signing giữ khoá ký thật; khoá trong repo là upload key.

## 4. R8 và keep rule

Release build luôn chạy R8 (`isMinifyEnabled = true`; mọi `*.pro` trong `app/` cộng
`proguard-android-optimize.txt`). R8 không thấy lời gọi JNI từ Rust, nên mọi lớp Rust gọi theo tên phải được giữ bằng
tay trong `app/proguard-rules.pro`:

| Rule | Vì sao |
| --- | --- |
| `-keep class com.synabit.app.SecureStore { *; }` | `secrets.rs` gọi `SecureStore.saveSecret/getSecret` (Java static, không phải `native`) qua JNI để đọc/ghi blob secret, gồm khoá E2EE và Secret Key của Safe. Rule sinh sẵn `proguard-wry.pro` chỉ giữ method `native`; thiếu rule này thì release không đọc được khoá của chính nó. Giữ **mọi** member — hẹp hơn là đúng cách đã làm hỏng nó |
| `-keep class com.synabit.app.SynDeviceBridge { *; }` | `syn/connector/device.rs` gọi `notificationAccess` / `openNotificationAccess` qua JNI |
| `-dontwarn javax.annotation.Nullable`, `-dontwarn javax.annotation.concurrent.GuardedBy` | Tink (qua `androidx.security:security-crypto`, nền của `SecureStore`) tham chiếu annotation JSR-305 chỉ có lúc biên dịch; R8 coi lớp thiếu là lỗi |

`proguard-tauri.pro` (giữ `TauriActivity.getPluginManager`) do CLI sinh. Thêm một lớp Kotlin/Java mà Rust gọi theo tên
là phải thêm một dòng `-keep` ở đây; bản debug chạy được không chứng minh gì vì R8 chỉ chạy ở release.

Rust tìm lớp qua **class loader của app** (thread do Rust attach không thấy lớp của app qua system class loader), xoá
JNI exception đang treo sau mỗi lỗi, và không panic.

## 5. CI Android (`.github/workflows/android.yml`)

Chạy trên push vào `main` và pull request chạm `src/**`, `src-tauri/**`, `sync-server/**`, `contracts/**`,
`package*.json` hoặc hai workflow; và bằng tay (`workflow_dispatch`). Lý do chạy mọi lần chứ không chỉ khi gắn tag: lỗi
R8 chỉ hiện ở release build, nên một build chỉ chạy lúc phát hành không bắt được nó.

1. Job `checks` — gọi `checks.yml` (§9).
2. Job `aab` (`Signed release AAB`), sau `checks`:
   - Node 20, JDK 17, Android SDK, `sdkmanager --install "ndk;27.1.12297006"`, Rust với
     `aarch64-linux-android,x86_64-linux-android`; `NDK_HOME` trỏ vào NDK đã pin.
   - Dựng keystore (§3), rồi `npm run build:android:play`.
   - `./gradlew :app:lintUniversalRelease --continue` với `continue-on-error` — phát hiện của lint không chặn, nhưng
     lint hỏng thì thấy được.
   - Thu `mapping.txt` (`find … -ipath '*release*'`; thư mục AGP là `universalRelease`).
   - **Verify the keep rule survived:** không có mapping là lỗi; `com.synabit.app.SecureStore`, `getSecret`,
     `saveSecret` phải có trong mapping.
   - `build-info.txt`: commit, giờ build, bundle có ký không, `sha256sum` của `.aab`.
   - Artifact `android-release` (giữ 90 ngày): `.aab`, `mapping.txt`, `build-info.txt`, `lint/`.

**Giữ `mapping.txt` chừng nào bản build còn trên máy ai đó** — R8 đổi tên mỗi lần build, thiếu file này thì crash
report của Play không đọc được; artifact CI hết hạn sau 90 ngày. Upload nó vào Play Console cùng bản build (App bundle
explorer, file deobfuscation / ReTrace mapping) và cất một bản ở nơi an toàn.

## 6. Build tại máy

```bash
npm run build:android:play     # tauri android build --aab --target aarch64 --target x86_64 — bản cho Play
npm run build:android          # tauri android build --aab — cả bốn ABI, cần cả Rust target 32-bit
npm run tauri android dev      # chạy debug trên máy/emulator
```

Cần: Android SDK, NDK `27.1.12297006`, JDK 17, Rust target tương ứng, `NDK_HOME`. Đầu ra:
`src-tauri/gen/android/app/build/outputs/bundle/universalRelease/app-universal-release.aab`; mapping ở
`app/build/outputs/mapping/universalRelease/mapping.txt`.

AAB không cài thẳng được. Để thử bản đã ký trên emulator:

```bash
bundletool build-apks --bundle=app-universal-release.aab --output=app.apks \
  --ks=src-tauri/synabit-release-key.jks --ks-key-alias=<keyAlias>
bundletool install-apks --apks=app.apks
```

Emulator đang giữ bản debug (ký khác key) phải wipe trước, nếu không sẽ báo signature mismatch.

## 7. Kiểm thử bản release trước khi upload

Trên AVD sạch, cài từ AAB đã ký (§6). Đây là bài test duy nhất cho đường JNI dưới R8.

- [ ] Cold start không crash; cold start ở light mode không nháy màn đen.
- [ ] Tạo vault, viết note, kill từ Recents, mở lại → note còn.
- [ ] Bật E2EE → tắt app → mở lại → khoá vẫn đọc được (**bài test R8/`SecureStore`**).
- [ ] Share text từ Chrome / chọn văn bản → "Lưu vào Synabit" → cap xuất hiện trong QuickCap.
- [ ] Gõ trả lời trong notification → cap xuất hiện; quick settings tile và widget mở ô soạn.
- [ ] Bật notification access cho Syn từ thẻ trong app (**bài test R8/`SynDeviceBridge`**).
- [ ] Xoay màn hình ở mọi mini-app có trên điện thoại.
- [ ] Developer options → "Don't keep activities" → process death → quay lại.
- [ ] Xuất và nhập lại archive vault.

## 8. Google Play Console

Trạng thái của Play Console không nằm trong repo; đây là quy trình.

1. **Tạo app** (một lần): Create app → tên, ngôn ngữ mặc định, App, Free, hai khai báo chính sách. Test and release →
   Setup → App integrity → bật **Play App Signing**.
2. **Upload:** Testing → Internal testing → Create release → upload `.aab` từ artifact CI (đã ký bằng upload key), kèm
   `mapping.txt`. Kiểm `versionCode` mới hơn mọi bản đã upload (§1.2). Internal testing không qua review.
3. **App content** (Policy → App content): privacy policy URL công khai (nội dung từ `legal/PRIVACY_POLICY.md`), Data
   safety, content rating, target audience, ads (không có), data deletion.
4. **Closed testing**, rồi **Production**. Tài khoản developer cá nhân tạo sau 13/11/2023 phải có closed testing với
   12 tester trong 14 ngày liên tục trước khi được xin production access — đếm từ ngày mở closed test.

Dữ kiện cho Data safety, lấy từ `AndroidManifest.xml`: quyền `INTERNET`, `ACCESS_NETWORK_STATE`, `RECORD_AUDIO`,
`MODIFY_AUDIO_SETTINGS` (ghi âm trong WebView, `src/mini-apps/quickcap/useAudioCapture.ts`; file ở lại vault, không
upload); `RECEIVE_BOOT_COMPLETED` đến từ manifest
của plugin notification; service `SynNotificationListener` (`BIND_NOTIFICATION_LISTENER_SERVICE`, chỉ chạy khi người
dùng bật notification access; giữ thông báo của các app họ chọn); `CaptureTileService`, `QuickCapWidgetProvider`,
`CaptureReplyReceiver`, `FileProvider` (không export, ba thư mục của app). Không quyền storage, không
`QUERY_ALL_PACKAGES`, không foreground service, không quảng cáo, không telemetry. Dữ liệu ra mạng: sync relay (E2EE)
và provider model mà người dùng tự cấu hình cho Syn.

## 9. Cổng kích thước Android

Mọi crate Rust tới được build Android và mọi package npm trong `dependencies` phải có trong danh sách đã review:
`REVIEWED_CRATES` và `REVIEWED_PACKAGES` trong `src-tauri/src/timeline/media.rs`, giữ bởi test
`nothing_reaches_the_android_build_without_a_size_review` (đọc `[dependencies]` và `[target.'cfg(…)'.dependencies]`
của `src-tauri/Cargo.toml`, trừ bảng chỉ cho desktop). Test đỏ là yêu cầu review, không phải test để sửa cho qua:
đo phần tăng của `libsynabit_lib.so` (arm64, release profile, stripped) và ghi số đo cùng ngày vào doc comment của danh
sách, như các mục `rhai`, `russh`, `usvg` đã làm. Dependency chỉ cho desktop (`zxcvbn`, `arboard`, …) đặt trong
`[target.'cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))'.dependencies]` thì không cần review
này.

## 10. Checks dùng chung (`.github/workflows/checks.yml`)

Gọi bởi `android.yml` trên mỗi thay đổi và bởi `release.yml` trước mọi build desktop.

Job `checks` (Ubuntu): `npm ci`; `npm run type-check`; `npx eslint 'src/**/*.{ts,vue}' --max-warnings 200`;
`npx vitest run`; `npm audit --omit=dev --audit-level=high`; cài WebKitGTK và `libdbus-1-dev` (Tauri không biên dịch trên
Linux thiếu chúng); `cargo-deny` theo `src-tauri/deny.toml`; `cargo test --lib --tests` trong `src-tauri` (`--tests` để
chạy `tests/safe_cli.rs`, dùng binary `synabit-safe` thật); `cargo test -p synabit-protocol` và `cargo test` trong
`sync-server`. Job `rust-macos`: `cargo test --lib --tests` trên macOS (keychain, flush file, đường dẫn có nhánh Apple).

## 11. Desktop qua CI tag (`.github/workflows/release.yml`)

```bash
# sau commit "Version x.y.z" (§1.1)
git tag vx.y.z
git push origin vx.y.z
```

Hoặc `workflow_dispatch` với input `tag`.

1. Job `checks` chạy `checks.yml` trên đúng commit của tag; không build gì nếu đỏ.
2. Job `build`, ma trận bốn mục: `aarch64-apple-darwin` và `x86_64-apple-darwin` (cả hai trên `macos-latest`),
   `x86_64-pc-windows-msvc` (`windows-latest`), `x86_64-unknown-linux-gnu` (`ubuntu-22.04`, cài WebKitGTK, appindicator,
   rsvg, dbus, `patchelf`). Node 22, `npm ci`, rồi `tauri-apps/tauri-action@v0`.
3. `tauri-action` tạo GitHub Release **draft** `Synabit vx.y.z` với các bộ cài và, vì `createUpdaterArtifacts: true`,
   file cập nhật ký bằng `TAURI_SIGNING_PRIVATE_KEY` / `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` (secret của repo) cùng
   `latest.json`.
4. Kiểm file đính kèm rồi bấm **Publish**. Chỉ khi đó
   `https://github.com/kid0604/synabit/releases/latest/download/latest.json` (endpoint trong `plugins.updater` của
   `tauri.conf.json`) trỏ tới bản mới; updater kiểm chữ ký bằng `pubkey` trong cùng file.

Bản macOS chưa ký Developer ID, chưa notarize (workflow không có secret Apple nào): lần mở đầu người dùng phải chuột
phải → Open. `bundle.macOS.minimumSystemVersion = 14.4` (Safari 17.4, sàn của pdf.js; xem `CLAUDE.md`). Updater chỉ có
trên desktop: quyền `updater:default` nằm trong `src-tauri/capabilities/desktop.json`.

Build tay để thử: `npm run build:desktop` (`tauri build`) → `src-tauri/target/release/bundle/`.

## 12. Bẫy đã biết

- Bản debug chạy được không nói gì về bản release: R8 chỉ chạy ở release (§4, §7).
- `versionCode` bỏ qua hậu tố `-N` (§1.2).
- Lint trên checkout sạch hỏng vì file Gradle do CLI sinh chưa có; chạy sau `tauri android build` (§2.1).
- NDK không pin thì runner khác cho binary khác, và căn trang 16 KB (Play bắt buộc) có thể sai (§2.2).
- Thiếu `mapping.txt` là crash report vô dụng (§5).

## 13. Chưa làm

- Ký Developer ID và notarize bản macOS trong `release.yml`.
- Bước "verify keep rule" của CI chưa kiểm `SynDeviceBridge` (mới chỉ `SecureStore`).
