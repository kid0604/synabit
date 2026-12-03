# Safe — trình quản lý secret

Safe giữ mật khẩu, token, khoá SSH và mã 2FA của người dùng, trong vault, mã hoá từng item. Cùng một kho phục vụ
người dùng và Syn; Syn dùng được secret mà không bao giờ cầm giá trị. Code ở `src-tauri/src/safe/`, lệnh Tauri ở
`src-tauri/src/commands/safe.rs`, giao diện ở `src/mini-apps/safe/` và `src/SafeQuick.vue`.

Tên là **Safe**, không phải "vault": trong Synabit *vault* là thư mục ghi chú, và "vault key" là khoá sync E2EE. Safe
Key không bao giờ dẫn xuất từ khoá sync hay từ bất cứ thứ gì nằm trong keychain không cần mật khẩu.

Tài liệu liên quan: [`../architecture.md`](../architecture.md), [`../data-model.md`](../data-model.md),
[`../syn/connectors.md`](../syn/connectors.md) (connector, gate, consent),
[`../ops/android-release.md`](../ops/android-release.md).

---

## 1. Mô hình mối đe doạ (tóm tắt)

| Kẻ tấn công | Có gì | Safe chặn bằng | Giới hạn |
| --- | --- | --- | --- |
| Sync server, git remote, backup | Mọi file `Safe/`, mãi mãi | Mã hoá theo item + Secret Key 128 bit: brute-force mật khẩu vô ích nếu thiếu nó | Thấy số item và lúc sửa |
| Peer sync độc, server phát lại bản cũ | File cũ hợp lệ, header giả | Header nằm trong AAD; luật đồng bộ §8 (replay, `MAX_JUMP`) | Máy mới chưa có `seen.json` tin bản đầu tiên nó nhận |
| Người cầm máy đang mở, Safe đã khoá | Phiên OS, keychain | Cần master password; Secret Key một mình vô dụng | — |
| Kẻ trộm đĩa + keychain đã mở | Blob + Secret Key | Argon2id (§2.3) | Master password yếu |
| Nội dung độc inject Syn | Lời trong context model | Syn không có giá trị; đích đến gắn vào item; consent; scrub (§10) | Người dùng tự gắn secret với đích độc |
| Provider model cloud | Mọi thứ trong prompt | Giá trị không vào prompt; leak guard (§10.7) | Metadata item `Listed` có vào prompt |
| Malware cùng user khi Safe mở | Bộ nhớ tiến trình | Thu nhỏ cửa sổ phơi (§6.4) | Ngoài phạm vi |

Giả định: kernel và phần cứng không bị chiếm, `getrandom` của OS tốt, người dùng giữ Emergency Kit.

## 2. Mật mã

### 2.1 Primitive

Ba thuật toán, đều đã có trong binary cho sync và app lock (`safe/crypto.rs`):

| Vai trò | Thuật toán | Crate |
| --- | --- | --- |
| AEAD | XChaCha20-Poly1305 (nonce 192 bit, sinh ngẫu nhiên, không cần bộ đếm giữa các máy) | `chacha20poly1305` |
| KDF mật khẩu | Argon2id v0x13 (RFC 9106) | `argon2` |
| Dẫn xuất subkey, keyed hash, key check | BLAKE3 `derive_key` / `keyed_hash` | `blake3` |
| Ngẫu nhiên | `rand::rngs::OsRng` trực tiếp (`crypto::random_bytes`) | `rand` |
| Xoá bộ nhớ | `zeroize` | `zeroize` |

Không có mật mã khoá công khai: mọi khoá là đối xứng 256 bit, nên kho kháng lượng tử mà không phải chọn thuật toán hậu
lượng tử. Mọi hàm nhận nonce và khoá làm đối số, để vector đóng băng được (§18).

Hằng số: `KEY_LEN = 32`, `NONCE_LEN = 24`, `TAG_LEN = 16`, `SALT_LEN = 32`, `SECRET_KEY_LEN = 16`,
`WRAPPED_KEY_LEN = 48`, `PAD_BLOCK = 256`, `PAD_MIN = 512`.

### 2.2 Cây khoá

```
 master password ──Argon2id(salt, m, t, p)──► P (32 B)
 Secret Key (16 B) ─────────────────────────┐ │
                                            ▼ ▼
                       AUK = BLAKE3.derive_key(ctx::AUK, P ‖ SecretKey)        crypto::derive_auk
                         │
          ┌──────────────┼──────────────────────────────┐
          ▼              ▼                              ▼
   key_check =     KEK_sk = subkey(WRAP_SAFE_KEY, AUK)
   derive(KEY_CHECK, AUK)   │ unwrap
   (lưu trong keyset)       ▼
                     Safe Key (32 B ngẫu nhiên)
                       ├─► KEK_item = subkey(WRAP_ITEM_KEY, SafeKey) ─ unwrap ─► Item Key ─► body
                       ├─► subkey(FINGERPRINT, SafeKey)  — leak guard (§10.7)
                       └─► (EXPORT dùng cho .safe-export, §11.2)
```

- Đổi master password chỉ wrap lại Safe Key: ghi lại một file `keyset.safe`, không item nào mã hoá lại.
- **Item Key mới mỗi lần ghi** (không cố định theo item): chưa có chia sẻ, khoá cố định không mua được gì.
- **Key commitment:** Poly1305 không commit khoá, nên khoá đến từ mật khẩu mở đường cho partitioning oracle.
  `Keyset::open` so `key_check` (constant-time) **trước** khi giải mã; nhờ đó "sai mật khẩu"
  (`OpenError::WrongPassword`) và "file hỏng" (`OpenError::Corrupt`) là hai lỗi khác nhau. Item Key là ngẫu nhiên nên
  tầng item không cần.

### 2.3 Tham số Argon2id

`KdfParams { m_kib, t, p }` lưu trong keyset.

| Hằng | Giá trị | Ý nghĩa |
| --- | --- | --- |
| `KdfParams::STARTING` | 256 MiB, t=3, p=4 | Điểm bắt đầu hiệu chỉnh |
| `KdfParams::FLOOR` | 64 MiB, t=3, p=1 | Thấp nhất được tạo hay mở; keyset dưới sàn bị từ chối (`KeysetError::BelowFloor`) |
| `KdfParams::CEILING` | 4 GiB, t=64, p=16 | Cao nhất một file được đòi; vượt là `FormatError::BadKdfParams`, kiểm trước khi Argon2 chạy |

`keyset::calibrate` đo trên máy tạo Safe, nhắm `TARGET` = 0,5–1,0 s: quá nhanh thì tăng `t` (tối đa `MAX_T = 12`),
quá chậm hoặc không cấp phát được thì giảm nửa `m`, không bao giờ dưới sàn. Mọi máy dùng chung tham số vì cùng mở một
keyset. Master password: tối thiểu `MIN_PASSWORD_CHARS = 10` ký tự và zxcvbn ≥ 3/4, kiểm ở Rust
(`commands::safe::strong_enough`), không chỉ ở thước đo trên màn hình.

### 2.4 Chuỗi tách miền (`crypto::ctx`)

Không bao giờ sửa một chuỗi đã phát hành; mục đích mới dùng chuỗi mới.

| Hằng | Chuỗi | Dùng ở |
| --- | --- | --- |
| `AUK` | `synabit safe 2026-09 account unlock key` | `derive_auk` |
| `KEY_CHECK` | `synabit safe 2026-09 key check` | `key_check` |
| `WRAP_SAFE_KEY` | `synabit safe 2026-09 wrap safe key` | `Keyset::seal/open` |
| `WRAP_ITEM_KEY` | `synabit safe 2026-09 wrap item key` | `ItemFile::seal/open` |
| `FINGERPRINT` | `synabit safe 2026-09 leak guard fingerprint` | `guard::Fingerprints` |
| `EXPORT` | `synabit safe 2026-09 export archive` | `exchange::export_key` |
| `AUDIT` | `synabit safe 2026-09 audit log` | dành sẵn, chưa dùng |
| `LOCAL` | `synabit safe 2026-09 device local state` | dành sẵn, chưa dùng |
| `BIOMETRIC` | `synabit safe 2026-09 biometric wrap` | dành sẵn, chưa dùng |

## 3. Định dạng trên đĩa

### 3.1 Bố cục

```
{vault}/
  Safe/                              đồng bộ; không bao giờ vào index (§3.5)
    keyset.safe                      §3.2
    items/<item_id hex>.safe         §3.3, một file mỗi item, tên là id ngẫu nhiên 16 byte
    items/ffff…ff.safe               KEYS_ID: các Safe Key đã thay (§9), không phải item
    conflicts/<stem>.<tag16>[.over].safe   bản để sang bên khi sync, chỉ trên máy này (§8)
  .synabit/safe/                     không đồng bộ (dotdir), theo thiết bị
    seen.json                        mốc revision và băm phiên bản đã giữ (§8.1)
    settings.json                    `session::Settings` (§6.3)
```

**Một file mỗi item, không SQLCipher:** Synabit đồng bộ từng file, và một DB nhị phân sửa trên hai máy là xung đột cả
kho; hai máy sửa hai item khác nhau thì ở đây không xung đột gì. SQLCipher còn đụng symbol với `rusqlite` `bundled` của
cả app, kéo OpenSSL vào build Android, và dùng PBKDF2. Tên file chỉ là id; nhìn thư mục không biết gì ngoài số lượng. Mọi file ghi qua `store::write_atomic`: file tạm cùng
thư mục, `fsync`, rename, quyền 0600 trên Unix từ lúc tạo. Tạo keyset dùng `keyset::write_new` (hard link, thất bại
nếu đã có). Một file không đọc được thì được báo (`store::Unreadable`) và **không bao giờ bị sửa hay xoá**.

Nguyên tắc chung của hai định dạng (`safe/format.rs`): nhị phân offset cố định, little-endian, **mọi thứ không phải
ciphertext là AAD**. Sửa một byte cleartext (tham số KDF, id, revision, cờ) là lần giải mã sau thất bại.

### 3.2 `keyset.safe` — `KEYSET_LEN = 182` byte

| Offset | Len | Trường |
| ---: | ---: | --- |
| 0 | 4 | `KEYSET_MAGIC` = `SFK1` |
| 4 | 2 | `FORMAT_VERSION` u16 = 1 |
| 6 | 2 | flags u16 = 0 (khác 0 là `UnknownFlags`) |
| 8 | 16 | `safe_id` |
| 24 | 4 | `key_epoch` u32 — tăng khi thay Safe Key |
| 28 | 8 | `keyset_revision` u64 — tăng mỗi lần ghi lại keyset |
| 36 | 1 | kdf_alg = `KDF_ARGON2ID` (1) |
| 37 | 4 | `m_kib` u32 |
| 41 | 4 | `t` u32 |
| 45 | 1 | `p` u8 |
| 46 | 32 | `kdf_salt` |
| 78 | 32 | `key_check` |
| 110 | 24 | wrap nonce |
| 134 | 48 | Safe Key đã wrap (32 + tag) |

AAD của bản wrap = byte `0..110` (`KEYSET_AAD_LEN`), gồm cả `key_check`.

### 3.3 `items/<id>.safe`

| Offset | Len | Trường |
| ---: | ---: | --- |
| 0 | 4 | `ITEM_MAGIC` = `SFI1` |
| 4 | 2 | `FORMAT_VERSION` = 1 |
| 6 | 2 | flags: bit 0 = `FLAG_TOMBSTONE`; bit khác là lỗi |
| 8 | 16 | `safe_id` |
| 24 | 16 | `item_id` |
| 40 | 8 | `revision` u64 |
| 48 | 4 | `key_epoch` u32 |
| 52 | 4 | reserved = 0 (khác 0 là `ReservedSet`) |
| 56 | 24 | nonce của Item Key |
| 80 | 48 | Item Key wrap dưới `KEK_item` |
| 128 | 24 | nonce của body |
| 152 | n | body: XChaCha20-Poly1305(Item Key, padded JSON) |

- Header 56 byte (`ITEM_HEADER_LEN`) là AAD của **cả hai** lớp. `ITEM_BODY_OFFSET = 152`; file ngắn nhất là 168 byte.
- `ItemFile::open` kiểm `safe_id` (`WrongSafe`) và `item_id == tên file` (`Misplaced`) trước khi giải mã.
- **Tombstone:** item xoá hẳn giữ file, bật cờ, revision tăng; body là tag của chuỗi rỗng, không đệm. Không giả được,
  và vì cờ nằm trong AAD nên không bật cờ được lên một item còn sống.
- **Đệm** (`crypto::pad`): `u32_le(len) ‖ body ‖ 0x00…`, làm tròn lên bội 256, tối thiểu 512. `unpad` chặt: chỉ nhận
  đúng một cách mã hoá, mọi byte đệm phải 0.

### 3.4 Body: JSON, không phải postcard

Nội dung đã giải mã là JSON của `item::ItemBody` (§4). JSON với `#[serde(default)]` đọc được bản cũ, và
`#[serde(flatten)] unknown` mang nguyên field của bản mới hơn đi tiếp khi ghi lại — postcard không tự mô tả, nên hai máy
lệch một phiên bản sẽ xoá field của nhau. Chênh lệch kích thước biến mất trong phần đệm.

### 3.5 Không gì khác đọc `Safe/`

`commands::nodes::is_in_unscanned_dir` loại `Safe/` ở gốc vault (không phải `Projects/Safe/`) khỏi việc quét vault, nên
không file nào dưới đó thành node, kết quả tìm kiếm, mục Nexus hay thứ Syn mở được — kể cả một `.json` lạc vào. Test
cạnh hàm ghim điều này. Syn chỉ chạm Safe qua `safe::bridge` (§10).

## 4. Mô hình item (`safe/item.rs`)

`ItemBody` — cả item, chỉ sống trong Rust:

| Trường | Kiểu | Ghi chú |
| --- | --- | --- |
| `schema` | u16 | mặc định 1 |
| `kind` | `ItemKind` | `login`, `api_key`, `ssh_key`, `card`, `secure_note`, `identity`, `wifi`, `other` (cả kind lạ) |
| `title` | String | |
| `handle` | `Option<String>` | tên cho Syn, `session::is_handle`: 2–40 ký tự `[a-z0-9-]`, không `--`, không bắt đầu/kết thúc bằng `-` |
| `fields` | `Vec<Field>` | `Field { id (8 byte hex, ổn định), label, kind, value: SecretString }` |
| `urls` | `Vec<UrlRule>` | `{ url, match: domain|host|exact|never }` |
| `tags`, `favorite` | | tag chuẩn hoá, bỏ `#`, không trùng |
| `notes` | `SecretString` | |
| `links` | `Vec<String>` | id node trong vault |
| `totp` | `Option<totp::Totp>` | `{ secret (base32), algorithm sha1|sha256|sha512, digits=6, period=30 }` |
| `ai` | `AiPolicy` | `{ level: hidden|listed|usable, destinations: ["connector:<id>"], fields: [field id] }` |
| `expires_at`, `created_at`, `updated_at`, `trashed_at` | unix giây | |
| `history` | `Vec<HistoryEntry>` | `{ field, value, replaced_at }`, tối đa `HISTORY_PER_FIELD = 20` mỗi field |
| `unknown` | JSON map | field của bản mới hơn |

`FieldKind`: `text`, `username`, `email`, `url`, `phone`, `date`, `multiline`, `password`, `concealed`, `pin`, và
`unknown` cho kind lạ. `is_concealed()` đúng với `password`, `concealed`, `pin`, `unknown` — không biết là gì thì không
biết là an toàn để hiện. `AiLevel::Unknown` được coi như `Hidden`.

Ba hình dạng trên đường tới màn hình:

- `ItemBody` — chỉ ở Rust.
- `ItemSummary` — một dòng danh sách: tiêu đề, subtitle, host, tag, `ai_level`, cờ sức khoẻ. Không có secret.
- `ItemView` — màn chi tiết: mọi field, nhưng field ẩn chỉ có `length_bucket` (8, 12, 16, 24, 32) và `empty`; giá
  trị phải xin riêng bằng `safe_reveal`.

Sửa item gửi `ItemEdit` với `FieldEdit.value: EditValue` — `Unchanged` cho field ẩn không đụng tới, nên trình sửa
không bao giờ cần nhận lại mật khẩu cũ (`ItemEditor.spec.ts` ghim: sửa không gọi `reveal`). Giá trị bị thay vào
`history`.

`ItemBody::absorb(other)` gộp hai phiên bản: bản có `(updated_at, băm JSON)` lớn hơn thắng; mọi giá trị ẩn của bản
thua mà bản thắng không có được đẩy vào `history`. Tất định — hai máy gộp cùng một cặp ra cùng một kết quả.

`SecretString`: tự `zeroize` khi drop, `Debug` in `‹redacted›`, không `Display`; đọc phải gọi `expose()` (grep được).

## 5. Bản đồ module

| File | Làm gì |
| --- | --- |
| `crypto.rs` | Primitive, `Key` (handle tới slot khoá trong bộ nhớ khoá), `SecretKey`, `KdfParams`, `pad`/`unpad` |
| `format.rs` | `Keyset`, `ItemHeader`, `ItemFile`: encode/decode/seal/open |
| `keyset.rs` | Tạo, mở khoá, đổi mật khẩu, đổi Secret Key, khôi phục keyset, xoay, hiệu chỉnh Argon2id |
| `store.rs` | Đọc/ghi item, `write_atomic`, tombstone (`bury`), file `KEYS_ID` |
| `session.rs` | `Unlocked` (Safe đang mở), `SafeSession` / `global()`, `Settings`, `SafeError`, tự khoá |
| `memory.rs` | Trang khoá `mlock`, `Slot`, tắt core dump (`harden`) |
| `sync.rs` | Luật đồng bộ (§8), `seen.json` |
| `clipboard.rs` | `SafeClipboard`: copy từ Rust, tự xoá |
| `generator.rs` | Mật khẩu, passphrase, PIN; `estimate_bits` |
| `health.rs` | Cờ sức khoẻ, zxcvbn, HIBP (§12) |
| `totp.rs` | RFC 6238, HMAC viết tay, `otpauth://` |
| `exchange.rs`, `kdbx.rs` | Nhập/xuất (§11) |
| `guard.rs` | Leak guard (§10.7) |
| `egress.rs` | Placeholder, điền giá trị vào bản sao đối số, scrub (§10.4) |
| `bridge.rs` | Chỗ Syn và connector hỏi Safe; lời từ chối viết cho model |
| `requests.rs` | `safe_request` của Syn (§10.6) |
| `approvals.rs` | Hỏi–đáp chung cho SSH agent và CLI (`WAIT` = 60 s, hết giờ là không) |
| `device.rs` | "Thiết bị này" (§15) |
| `ssh.rs`, `ssh_agent.rs` | SSH agent (§13) |
| `cli.rs`, `cli_server.rs`, `src-tauri/src/bin/synabit-safe.rs` | CLI (§14) |

`safe/` không phụ thuộc engine của Syn, nên test mật mã và định dạng chạy không cần dựng Syn. Chiều ngược lại có:
`syn` gọi `safe::bridge`, `safe::egress`, `safe::guard`.

## 6. Mở, khoá, keychain

### 6.1 Secret Key và Emergency Kit

- 128 bit ngẫu nhiên, sinh khi tạo Safe; hiển thị dạng **12 từ BIP39** (`words_of` / `secret_key_from_words`, có
  checksum bắt lỗi chép).
- Lưu trong keychain ở **mục riêng** `safe-secret-key-<safe_id hex>` qua `SecretManager::get_named` / `set_named`
  (`src-tauri/src/secrets.rs`), không trong blob `AppSecrets` chung: không chia chu trình đọc–sửa–ghi với các setter
  khác, và mỗi Safe một tên. Desktop dùng crate `keyring` (macOS Keychain, Windows Credential Manager, Linux keyutils
  trước Secret Service); Android dùng `SecureStore` qua JNI; iOS ghi file.
- Máy mới hoặc keychain bị xoá: `SafeError::NeedsSecretKey`, màn mở khoá hỏi 12 từ; mở thành công thì từ được lưu
  vào keychain.
- Setup bắt gõ lại 3 từ ngẫu nhiên. Emergency Kit là trang HTML (`safe_save_emergency_kit`, `emergency_kit`) gồm
  12 từ, id của Safe, ngày; lưu lại cần master password, trừ trong 30 phút sau khi từ vừa hiện
  (`words_shown_recently`).

### 6.2 Luồng mở khoá (`safe_unlock`)

1. Đọc `keyset.safe`; lấy Secret Key từ chỗ người dùng gõ, hoặc từ keychain.
2. `keyset::unlock` → Argon2id → AUK → `key_check` → Safe Key. Chạy trong `spawn_blocking`.
3. Sai mật khẩu mà có keyset để sang bên (§8.1) → `PasswordChangedElsewhere` thay vì "sai mật khẩu"; người dùng có
   thể chọn `previous = true` để mở keyset cũ bằng mật khẩu của mình và ghi nó lại ở revision cao hơn
   (`keyset::restore`).
4. `Unlocked::open`: gọi `memory::harden`, đọc mọi item (`store::load_all`), dựng `Entry` (summary, `AiPolicy`,
   handle — không giá trị), vân tay leak guard, đánh giá sức khoẻ, rồi gộp mọi bản để sang bên
   (`resolve_conflicts`). 12 từ Secret Key cũng được đưa vào leak guard (`guard_secret_key`).
5. Keyset để sang bên mở được bằng cùng mật khẩu mà chứa Safe Key khác (hai máy xoay khoá cùng lúc) → khoá đó vào
   vòng khoá cũ (`remember_older_key`).
6. `SafeSession::install`, rồi connector được nối lại (`syn::connector::after_safe_unlocked`), socket SSH/CLI theo
   cài đặt (`sockets_follow`).

`SafeSession` là một cho cả tiến trình (`session::global()`), vì những nơi cần nó — gate của Syn, lời gọi connector —
nằm sâu trong code không có `AppHandle`. Một Safe mở gắn với đúng một vault: đổi vault là thấy nó khoá.
`with` đếm là dùng; `peek` / `peek_mut` / `peek_any` thì không (Syn, sync, leak guard không giữ Safe mở mãi).
Sync ghi vào `Safe/` thì `changed_on_disk` đánh dấu cũ; lần truy cập sau `reload` trước — không ghi gì từ một cái nhìn
cũ hơn đĩa.

### 6.3 Khoá và cài đặt

Mọi đường khoá (nút Khoá, tự khoá, thoát app, đổi vault, cài Safe của vault khác) đi qua `commands::safe::after_lock`:
huỷ mọi câu hỏi SSH/CLI đang chờ (`approvals::abandon_all`), xoá clipboard nếu còn là giá trị của Safe, phát
`safe://locked` (`LOCKED_EVENT`), ngắt connector đang cầm giá trị (`after_safe_locked`, `bridge::forget_settings`).
Drop `Unlocked` xoá Safe Key.

`start_auto_lock` chạy mỗi 10 s: khoá khi để yên quá `auto_lock_secs`, và khi đồng hồ nhảy quá 6 nhịp
(`session::slept` — máy vừa ngủ). Không bắt được khoá màn hình mà không ngủ; thời gian chờ lo phần đó. Lấy mã TOTP
không tính là dùng.

`Settings` (`.synabit/safe/settings.json`, theo máy, không đồng bộ):

| Trường | Mặc định | Giới hạn |
| --- | --- | --- |
| `auto_lock_secs` | 600 | 60 … `MAX_AUTO_LOCK_SECS` (8 giờ) |
| `clipboard_clear_secs` | 30 | 0 (không xoá) … 600 |
| `breach_check` | tắt | §12 |
| `ssh_agent` / `ssh_confirm` | tắt / bật | §13 |
| `cli` | tắt | §14 |

### 6.4 Bảo vệ khi đang dùng

- **Theo field, không theo kho.** Khi mở, RAM chỉ giữ Safe Key, các khoá cũ và metadata; giá trị ẩn được giải mã từ
  file lúc cần (`Unlocked::body`) rồi drop.
- **Bộ nhớ khoá** (`memory.rs`): mọi `Key` sống ở một slot cố định trong một trang 4 KiB `mlock` (128 slot), nên move
  `Key` chỉ move handle, không có bản sao. `mlock` bị từ chối (hoặc Windows, chưa gọi `VirtualLock`) thì rơi về heap
  thường, vẫn xoá khi drop, và ghi log lần đầu. `harden` đặt `RLIMIT_CORE = 0` (Unix).
- **Clipboard** (`clipboard.rs`, desktop, `arboard`): copy từ Rust nên giá trị không vào WebView; gắn cờ "đừng lưu
  lịch sử" (`exclude_from_history`: macOS `org.nspasteboard.ConcealedType`, Windows loại khỏi lịch sử/cloud, KDE
  `x-kde-passwordManagerHint`); tự xoá **chỉ khi clipboard vẫn còn đúng giá trị đó**, so bằng keyed BLAKE3 với khoá
  sinh mới mỗi lần chạy. Trên mobile `copy` trả lỗi.
- **WebView giữ ít nhất có thể:** không lệnh nào trả danh sách giá trị (§7).

## 7. IPC và cửa sổ

### 7.1 Luật của lệnh

**Không lệnh nào trả về danh sách giá trị.** Chỉ `safe_reveal` trả về một giá trị của một field, vì người dùng bấm
xem field đó; `safe_copy` / `safe_copy_primary` / `safe_copy_totp` không trả giá trị nào vì copy xảy ra ở Rust;
`safe_totp` trả mã hiện tại, không trả seed. Lỗi đi qua `AppError::Safe` với mã `SAFE:<code>` (`SafeError::code`) để
giao diện dịch; sai mật khẩu không ghi log như lỗi hệ thống.

Nhóm lệnh trong `commands/safe.rs`: vòng đời (`safe_status`, `safe_create`, `safe_unlock`, `safe_lock`,
`safe_change_password`, `safe_secret_key`, `safe_change_secret_key`, `safe_rotate_key`, `safe_save_emergency_kit`);
đọc (`safe_refresh`, `safe_overview`, `safe_list`, `safe_get`, `safe_reveal`, `safe_totp`); copy; sửa
(`safe_create_item`, `safe_update_item`, `safe_set_favorite`, `safe_set_trashed`, `safe_purge` — chỉ từ thùng rác,
thành tombstone); nhập/xuất (`safe_import`, `safe_export`, `safe_export_plain`); Syn (`safe_set_ai`,
`safe_destinations`, `safe_request_submit`); sức khoẻ (`safe_check_breaches`, `safe_estimate`); `safe_generate`;
thiết bị (`safe_device_secrets`, `safe_forget_device_secret`); cài đặt; SSH/CLI (`safe_ssh_status`,
`safe_cli_status`, `safe_ssh_answer`).

### 7.2 Ai được gọi

Hai lớp, cả hai phải đồng ý:

1. `app_shell::gate::may_call` theo **label webview**: `main` gọi được mọi thứ; `safe-quick` chỉ
   `SAFE_QUICK_MAY` = `safe_status`, `safe_list`, `safe_unlock`, `safe_copy_primary`; mọi label khác (kể cả trình
   duyệt của Syn, `quick-entry`) không có lệnh Safe nào. Test `safe_quick_calls_only_what_it_may` đối chiếu với
   `SafeQuick.vue`.
2. `commands::safe::gate` (`may_use_safe`): `main`, `safe-quick`, `node_*`. Lớp này giữ Safe đóng với một webview
   được thêm vào allowlist chung về sau.

Đường dẫn ghi (`safe_save_emergency_kit`, `safe_export`, `safe_export_plain`) phải là đường người dùng vừa chọn
trong hộp thoại (`CHOSEN_ARGS` của `app_shell::gate`).

### 7.3 Quick Access

`Cmd/Ctrl+Alt+\` (đăng ký trong `lib.rs`) mở cửa sổ `safe-quick` (`index.html#/safe-quick`, root riêng
`src/SafeQuick.vue`): ô tìm + kết quả, chỉ thấy `ItemSummary`. `Enter` copy mật khẩu, `Shift+Enter` username,
`Alt+Enter` mã 2FA, `Cmd/Ctrl+Enter` mở website, `Esc` ẩn. Safe khoá thì hiện ô mở khoá; ẩn cửa sổ thì xoá ô mật khẩu.
Đây là thứ thay browser extension.

## 8. Đồng bộ (`safe/sync.rs`)

Sync mang `Safe/` như attachment — bytes mờ, mã hoá một lần bởi Safe và một lần nữa bởi sync E2EE. Luật chung của
attachment ("bản sau trong mailbox thắng, bản thua đổi tên bên cạnh") sai hai lần với Safe: peer có thể trả lại mật
khẩu tháng trước, và một bản đổi tên là item thứ hai cùng id. Nên `sync/core/asset_sync.rs` chuyển mọi đường
`is_safe_path` cho `safe::sync::decide` + `apply`, rồi gọi `session::global().changed_on_disk`. Lệnh xoá từ sync
không bao giờ áp vào `Safe/` (`sync/core/apply.rs`, `DeleteOutcome::RefusedForSafe`). `Safe/conflicts/` và file
`.tmp`/`.new` dưới `Safe/` là local-only (`is_local_only`).

### 8.1 Quyết định từ header cleartext

`decide` chỉ đọc header (Safe nào, item nào, revision nào) và `seen.json`, nên chạy được khi Safe khoá:

| Trường hợp | Kết quả |
| --- | --- |
| Không parse được, Safe khác, header lệch tên file, sai chỗ | Từ chối, file cục bộ giữ nguyên |
| Revision > cao nhất đã thấy + `MAX_JUMP` (1.000.000) | Từ chối — header giả ghim mốc ở `u64::MAX` |
| Đúng bytes đã có, hoặc bytes máy này từng giữ (băm trong `known`) | Từ chối — replay |
| Chưa có bản cục bộ | Ghi, trừ khi revision < mốc đã thấy (replay) |
| Bản cục bộ không parse được | Ghi bản đến; bản cục bộ để sang bên |
| Revision cao hơn | Ghi; **bản của mình để sang bên** với đuôi `.over` |
| Revision thấp hơn, chưa từng giữ (item) | Giữ bản mình; **bản đến để sang bên** |
| Revision thấp hơn (keyset) | Từ chối: đổi mật khẩu sau thắng |
| Bằng revision, khác bytes | Hai máy cùng giữ bản có băm BLAKE3 lớn hơn; bản kia để sang bên |

`seen.json`: `{ keyset: u64, items: { id: revision }, known: { id|"keyset": [băm 32 hex, ≤ KNOWN_PER_FILE = 64] } }`.
Dạng rõ, vì phải đọc khi Safe khoá; nó chỉ chứa id, revision và băm của những file đã mã hoá nằm cạnh. Mất nó là mất
bảo vệ rollback cho tới lần ghi/đọc kế.

### 8.2 Gộp khi mở khoá

`Unlocked::resolve_conflicts` mở từng bản trong `conflicts/`:

- Item sống + bản sống → `absorb`, ghi revision mới cao hơn cả hai; máy kia nhận và không thêm gì.
- Sống ở đây, đã xoá ở kia → giữ bản sửa. Đã xoá ở đây, bản kia làm mà chưa thấy lệnh xoá → item quay lại; bản `.over`
  (lệnh xoá đến sau bản sửa) → xoá thắng.
- File của chính item không mở được (hỏng, hoặc peer giả) → khôi phục từ bản để sang bên mở được.
- Bản của `KEYS_ID` → hợp hai danh sách khoá cũ.
- Bản không mở được → giữ nguyên, báo trong `Overview.unreadable`.

Revision mới luôn cao hơn bộ nhớ, đĩa và `seen` (`next_revision`). Revision đếm theo từng máy, nên "cao hơn" không có
nghĩa "sửa sau" — đó là lý do mọi nhánh đều để sang bên thay vì vứt.

Rollback không qua sync (khôi phục backup, ổ đám mây, git) được báo trên màn hình: `Overview.rolled_back` (item cũ hơn
mốc), `keyset_rolled_back`; `keyset_changed_elsewhere` báo mật khẩu vừa gõ là của máy khác.

## 9. Đổi mật khẩu, Secret Key, Safe Key

| Hành động | Làm gì |
| --- | --- |
| Đổi master password (`keyset::change_password`) | Salt mới, AUK mới, wrap lại Safe Key, `keyset_revision + 1` |
| Đổi Secret Key (`keyset::change_secret_key`) | Như trên với Secret Key mới; máy khác phải nhập 12 từ mới một lần |
| Thay Safe Key (`Unlocked::rotate_safe_key`) | Safe Key mới, `key_epoch + 1`; ghi `KEYS_ID` (khoá cũ, mã hoá dưới khoá mới) **trước**, rồi keyset, rồi mã hoá lại mọi item |

Thứ tự của thay Safe Key bảo đảm dừng giữa chừng vẫn mở được mọi file. Khoá cũ được giữ để mở file mã hoá trước đó (một
backup, một bản sửa offline của máy khác); `store::Keys` thử khoá hiện tại rồi lần lượt khoá cũ.

`Safe/` và `.synabit/` nằm trong archive vault của Android (`vault_archive.rs`) như mọi thư mục khác; file đã mã hoá
nên không cần gì thêm.

## 10. Syn và Safe

### 10.1 Năm nguyên tắc

1. Syn cầm **tên**, không cầm giá trị. Không tool nào trả giá trị; không có `safe_reveal`/`safe_update` cho Syn.
2. Giá trị chỉ được điền **ở cửa ra** của connector, trên một bản sao đối số. Placeholder ở chỗ khác (ghi chú, task,
   tin Telegram) vẫn là chữ.
3. Item quyết định nó được đi đâu (`AiPolicy.destinations`); model không được hỏi.
4. Mặc định là không biết: item mới `Hidden`.
5. Mỗi cặp (item, đích, tool) là một quyết định consent riêng.

| `AiLevel` | Syn thấy | Syn làm được |
| --- | --- | --- |
| `hidden` | Không gì | — |
| `listed` | handle, tiêu đề, kind, host, hạn | nhắc hạn, trả lời "tôi có token X không" |
| `usable` | như trên + đích đến | gửi tới đúng connector đã tick; bắt buộc ≥ 1 đích (`NoDestination`) |

Chỉ chỉnh ở màn Safe (`SynAccess.vue` → `safe_set_ai`). Danh sách đích là các connector đã cấu hình
(`safe_destinations`, dạng `connector:<id>`). `egress::Destination::Host` và chuỗi `host:<name>` được chấp nhận khi
lưu nhưng không đường nào của Syn điền giá trị cho một host.

### 10.2 Placeholder

`{{safe:<handle>}}` (field ở `AiPolicy.fields[0]`, không có thì field ẩn không rỗng đầu tiên) hoặc
`{{safe:<handle>.<nhãn field>}}`. Chỉ field ẩn được điền; username hay URL bị từ chối (`NoSuchField`). Hai item sống
cùng handle thì không item nào được gửi (`usable_by_handle`). Item `hidden`, `listed`, trong thùng rác, không tồn tại
hay trùng tên đều trả cùng một lỗi (`EgressError::Unknown`), để Syn không phân biệt được.

### 10.3 Luồng một lời gọi

```
model ─► connector__jira__create_issue { "auth": "Bearer {{safe:jira-token}}" }
          │
gate::decide, bước 5½ (sau quyền của chính server)
          │  với mỗi placeholder: bridge::may_send(vault, tool, handle)
          │    • server qua HTTPS, stdio, hoặc http tới loopback (`carries_secrets_safely`)  — không thì từ chối
          │    • Safe mở, item usable, "connector:<id>" ∈ destinations                         — không thì lời của Safe
          │  Capability::UseSecret { item, destination, label, tool, item_id }
          │  consent::decide → Ask / Allow / Refuse
          ▼
connector::call ─► bridge::fill → egress::fill: điền vào BẢN SAO đối số
          │        (đối số được ghi lại — hội thoại, audit — vẫn giữ placeholder)
          ▼
server ─► kết quả ─► Injected::scrub_value ─► model / file run / hội thoại
```

- Consent: `scope_key` = `use_secret:<handle>:<item_id>:<destination>:<tool>`; "Luôn" sống
  `SECRET_ALWAYS_LASTS_DAYS = 30` ngày; grant nằm trong `.synabit/consent.json` (không đồng bộ), còn đích đến là thuộc
  tính của item (đồng bộ). Hội thoại đã đọc chữ của người ngoài (`untrusted_before`) thì "Luôn" bị hỏi lại. Helper run
  không hỏi được → từ chối. Run đã taint không tới connector nào, secret cũng vậy. `registry.rs` xếp `UseSecret` là
  `Reversal::Manual`. Bề mặt theo `Surface::offers`: trong app và trên Telegram, connector tool được đưa ra; routine chỉ
  được *đọc* qua connector. Thẻ hỏi về `UseSecret` chỉ hiện trong app (`gate` bước 5½): nút trên Telegram đi qua máy
  chủ của Telegram và người bấm có thể không phải người dùng, còn secret đã gửi thì không lấy lại được. Từ Telegram
  hay routine, secret chỉ đi với một "Luôn" còn hạn đã nói trong app, ở hội thoại chưa đọc chữ người ngoài; "cho tới
  khi xong" không tính; thiếu thì từ chối và bảo người dùng làm việc đó trong app.
- Lời từ chối (`bridge::said`) viết cho model và luôn có "đừng hỏi giá trị trong chat".

### 10.4 Scrub (`egress::Injected`)

Chỉ áp cho giá trị **vừa được điền** trong lời gọi đó (dài ≥ 6 ký tự), trên toàn bộ kết quả trước khi cắt ngắn. Biến
thể: nguyên văn, base64 chuẩn/url-safe có và không padding, base64 lồng trong chuỗi dài hơn (`hide_in_base64` giải mã
từng đoạn), percent-encoding (thường, hoa, `+`), hex, JSON-escaped, `\uXXXX`, HTML entity. Thay bằng `‹safe:<handle>›`.

### 10.5 Connector lấy header / env từ Safe

Giá trị cấu hình của connector có thể là `Bearer {{safe:linear-key}}`. `bridge::fill_setting` điền khi Safe mở, chỉ
cho đúng server và chỉ khi `carries_secrets_safely`; server kết nối lại khi Safe mở và bị ngắt khi Safe khoá. Giá trị đã
điền được nhớ trong `SETTINGS_SENT` để câu trả lời của server cũng được scrub.

### 10.6 `safe_request` — Syn xin secret mà không thấy nó

Tool `safe_request { title, handle, why, connectors }` (`syn/tools.rs::tool_safe_request`) mở một yêu cầu
(`requests::open`, id dùng một lần, sống `LIFETIME` = 30 phút) và phát `safe://request`. `SafeRequestCard.vue` (UI
của app, không phải nội dung model) cho người dùng sửa mọi gợi ý và gõ giá trị; `safe_request_submit` tạo item
`api_key` với field `token`, mức `usable` nếu còn đích được tick (chỉ trong số đích thẻ đã đề xuất), không thì `listed`.
Syn chỉ được báo tên. Safe khoá thì yêu cầu vẫn mở để gửi lại sau khi mở khoá.

### 10.7 Tool của Syn và leak guard

| Tool | Policy (`syn/policy.rs`) | Trả về |
| --- | --- | --- |
| `safe_list` | read | `AiItem`: handle, tiêu đề, kind, host, đích (nếu usable), hạn |
| `safe_health` | read | số đếm theo cờ; tên chỉ của item Syn đã biết |
| `safe_request` | write, được sau khi đọc chữ ngoài, chỉ trong app | thẻ §10.6 |

**Leak guard** (`safe/guard.rs`, gọi qua `bridge::redact`) chạy trên: mọi request tới mọi provider
(`syn/provider/guarded.rs`), hội thoại trước khi ghi (`syn/conversation.rs`), tin Telegram gửi đi
(`syn/telegram/api.rs`), stderr của connector stdio. Hai lớp:

1. **Vân tay** (khi Safe mở): mỗi giá trị ẩn ≥ `MIN_FINGERPRINTED` = 8 ký tự, giá trị TOTP, mọi giá trị trong lịch sử,
   và 12 từ Secret Key được giữ dưới dạng keyed BLAKE3 (khoá từ `ctx::FINGERPRINT`) cùng độ dài. Văn bản được dò mọi
   đoạn đúng độ dài bắt đầu ở đầu chuỗi hoặc sau một ký tự không phải chữ/số; lọc trước bằng (độ dài, byte đầu).
2. **Hình dạng** (luôn chạy): khối `PRIVATE KEY`, `sk-ant-`, `sk-`/`sk-proj-`, `gh[pousr]_`, `github_pat_`, `glpat-`,
   `xox[abprs]-`, `AKIA…`, `AIza…`, token bot Telegram, JWT, `otpauth://`.

Khớp → thay bằng `‹secret hidden›` trong bản gửi đi; file gốc không đổi. Thiên về che thừa.

### 10.8 Kiểm chứng

`src-tauri/src/syn/connector/tests.rs`:

- `mod secrets` — gate: Safe từ chối thì từ chối bằng lời của Safe; cặp được phép hỏi một lần rồi nhớ; "Luôn" chỉ cho
  một tool của một item; sau khi đọc chữ ngoài thì hỏi lại; `Never` là cuối; quyền server hỏi trước; run taint không
  gửi secret.
- `mod canary` — chim hoàng yến ở cửa ra thật: `CANARY-7f3a91-do-not-leak` tới server giả, server lặp lại nó; server
  nhận giá trị, model nhận `‹safe:jira-token›`; item gửi tới server không được phép thì không có request nào đi.

## 11. Nhập và xuất (`exchange.rs`, `kdbx.rs`)

Mọi file đọc/ghi ở Rust; WebView chỉ đưa đường dẫn và nhận số đếm. Nhập theo lô 50. Cảnh báo nêu cái bị bỏ và vì sao,
không bao giờ chứa giá trị. Mật khẩu và ghi chú không bị trim.

### 11.1 Nhập

| Nguồn | File | Ghi chú |
| --- | --- | --- |
| 1Password | `.1pux` (zip, `export.data`) | section, TOTP; item lưu trữ được gắn tag |
| Bitwarden | `.json` không mã hoá | bản có mật khẩu bị từ chối (`EncryptedBitwarden`) |
| KeePass / KeePassXC | `.kdbx` 4 | mật khẩu database; mở trong bộ nhớ rồi đọc như XML |
| KeePass / KeePassXC | `.xml` | group thành tag; history và thùng rác bị bỏ qua |
| Chrome, Edge, Firefox, Safari, bất kỳ | `.csv` | cột nhận theo tên |
| Safe | `.safe-export` | cần mật khẩu xuất |

`kdbx.rs`: AES-256 hoặc ChaCha20 bên ngoài; Argon2d, Argon2id hoặc AES-KDF; gzip; luồng trong ChaCha20. Kiểm trước khi
giải mã: SHA-256 header (hỏng), HMAC header (sai mật khẩu), HMAC từng block (bị sửa). Từ chối kèm lý do: KDBX 3.1,
Twofish, key file, luồng Salsa20. Trần: Argon2 ≤ 2 GiB, công ≤ 64 GiB, ≤ 64 làn, AES-KDF ≤ 5·10⁸ vòng, XML ≤ 256 MiB.
AES-CBC viết trên crate `aes` (đã có trong build).

### 11.2 Xuất

- **`.safe-export`** (`seal_export` / `open_export`): `SFX1` ‖ version u16 = 1 ‖ `m_kib` u32 ‖ `t` u32 ‖ `p` u8 ‖ salt
  32 B (47 byte header, là AAD) ‖ nonce 24 B ‖ XChaCha20-Poly1305(JSON mảng `ItemBody`). Khoá =
  `subkey(EXPORT, derive_auk(mật khẩu xuất, salt, kdf, SecretKey 0×16))` — không cần Secret Key, mở được ở máy chưa từng
  thấy Safe này. Ghi với `KdfParams::FLOOR`; khi mở, tham số dưới sàn hoặc trên trần bị từ chối trước khi chạy Argon2.
- **CSV dạng rõ** (`safe_export_plain`, `to_csv`): cột theo thứ tự Chrome đọc; cần master password và từ xác nhận.
  Không chống công thức bảng tính — giữ đúng mật khẩu quan trọng hơn.

## 12. Sức khoẻ (`health.rs`)

| Cờ (`Flag`) | Khi nào |
| --- | --- |
| `weak` | zxcvbn < `STRONG_ENOUGH` = 3 (biết cả tiêu đề, username của item) |
| `reused` | cùng mật khẩu với một item sống khác (so bằng vân tay keyed, khoá mới mỗi phiên) |
| `old` | lần đổi gần nhất (đọc trong history) quá `OLD_DAYS` = 365 ngày |
| `expiring` / `expired` | `expires_at` trong `EXPIRING_DAYS` = 14 ngày / đã qua |
| `breached` | HIBP Pwned Passwords đã thấy |

Mỗi item được chấm một lần khi mở khoá và khi chính nó được ghi. zxcvbn chỉ có trên desktop (~1,3 MB); điện thoại dùng
`generator::estimate_bits` quy về cùng thang 0–4. **Kiểm tra lộ lọt** (`safe_check_breaches`): chỉ khi bật
`breach_check` và người dùng bấm; gửi 5 ký tự hex đầu của SHA-1 tới `https://api.pwnedpasswords.com/range/`, mỗi tiền
tố một lần, header `Add-Padding: true`, so khớp tại máy; kết quả chỉ giữ trong phiên. `HealthPanel.vue` hiện các nhóm;
`ItemDetail.vue` tạo task đổi mật khẩu mang tiêu đề item và liên kết `synabit://safe/<id>`.

Sinh mật khẩu (`generator.rs`): `Recipe::Random` (8–128 ký tự, bốn lớp, tuỳ chọn tránh ký tự dễ nhầm; mặc định 20 ký
tự đủ bốn lớp), `Passphrase` (3–12 từ BIP39 có sẵn trong binary, 11 bit/từ), `Pin`. Rejection sampling, không
`% len`; "ít nhất một mỗi lớp" bằng cách rút lại, không ép vị trí.

TOTP (`totp.rs`): RFC 6238, SHA-1/256/512; HMAC viết tay (crate `hmac` trong cây dùng `digest` 0.11, app dùng `sha2`
0.10), giữ bằng vector RFC 2202/4231 và bảng RFC 6238. Đọc `otpauth://totp/…` hoặc khoá base32. Màn hình chỉ nhận
`Code { code, remaining, period }`.

## 13. SSH agent (`ssh.rs`, `ssh_agent.rs`; macOS, Linux)

- Socket `ssh-agent.sock` trong thư mục dữ liệu app (`socket_path`), 0600, chỉ nhận peer cùng UID. Một socket còn
  người trả lời (Synabit khác) không bị chiếm.
- Giao thức draft-miller-ssh-agent: liệt kê khoá, ký. Thêm/xoá/khoá qua socket bị từ chối. Tin tối đa
  `MAX_MESSAGE` = 1 MiB.
- Khoá lấy từ mọi field ẩn của item sống chứa `-----BEGIN OPENSSH PRIVATE KEY-----` (`Unlocked::ssh_keys`). Chỉ
  Ed25519; RSA/ECDSA bị bỏ qua có lý do; khoá có passphrase bị từ chối. Safe khoá thì không liệt kê gì.
- `ssh_confirm` (mặc định bật): mỗi lần ký chờ thẻ `SshApproveCard.vue` (`safe://ssh-approve`), nêu khoá và user
  đăng nhập; 60 s không trả lời là từ chối. Mỗi lần ký đều có thông báo hệ thống. Yêu cầu đang chờ bị huỷ khi Safe khoá
  hay agent tắt.

## 14. CLI `synabit-safe run` (macOS, Linux)

```
GITHUB_TOKEN=safe:github-token synabit-safe run -- gh repo list
synabit-safe run --env AWS_SECRET_ACCESS_KEY=safe:aws.secret -- terraform plan
```

- Binary nhỏ riêng `src-tauri/src/bin/synabit-safe.rs`, dựng từ `safe/cli.rs` (`#[path]`, chỉ std + serde); thư viện
  cũng dùng `cli.rs` cho kiểu của giao thức. Test thật: `src-tauri/tests/safe_cli.rs` (CI chạy `cargo test --lib
  --tests`). Chưa đóng gói vào bộ cài: tự `cargo build --release --bin synabit-safe`.
- Socket `safe-cli.sock` (`SOCKET_NAME`) cạnh dữ liệu app (`~/Library/Application Support/com.synabit.app/` trên macOS,
  `$XDG_DATA_HOME` hoặc `~/.local/share` trên Linux), hoặc `$SYNABIT_SAFE_SOCK`. 0600, cùng UID, một yêu cầu mỗi kết
  nối, `MAX_REQUEST` = 64 KiB. Tắt cho tới khi bật `cli`.
- Thẻ `CliApproveCard.vue` (`safe://cli-approve`) nêu lệnh đầy đủ có quote, thư mục, từng biến ← item và field thật;
  nút mặc định là Từ chối; 60 s là từ chối. Không trả lời gì trước khi người dùng trả lời; giá trị đọc **sau** khi được
  cho phép và chỉ nếu Safe còn mở.
- Tham chiếu (`Unlocked::cli_value`): handle hoặc tiêu đề (không phân biệt hoa thường; trùng thì từ chối), thêm
  `.<nhãn field>`. Item trong thùng rác không được đưa ra. Mức AI không áp dụng: đây là người dùng, và mỗi lần đều hỏi.
- Client chỉ đặt đúng biến nó hỏi từ câu trả lời (không lọt `PATH`/`LD_PRELOAD`), rồi `exec` lệnh, nên mã thoát và tín
  hiệu là của lệnh. Giá trị không bao giờ in ra.
- Giới hạn thừa nhận: lệnh và thư mục là lời của bên hỏi; chương trình cùng user có thể khai `npm run deploy` và giữ giá
  trị. Thẻ là lớp phòng thủ.

## 15. "Thiết bị này" (`device.rs`)

Secret phải chạy khi Safe khoá — khoá sync E2EE, hash PIN app lock, khoá API provider, token Telegram, secret của
connector — ở lại blob keychain `AppSecrets`. Safe liệt kê chúng **theo tên** (`safe_device_secrets`,
`DeviceSecrets.vue`), không bao giờ giá trị; quên được khoá provider và secret connector
(`safe_forget_device_secret`, `may_forget`); khoá sync và PIN có màn riêng. `AppSecrets` được đọc–sửa–ghi dưới một
`Mutex` (`SecretManager::update_secrets`) và không ghi gì nếu bước đọc thất bại (`try_load_secrets`), để một lần đọc
lỗi không xoá cả blob.

## 16. Giao diện (`src/mini-apps/safe/`)

- Mục `safe` trong `src/shared/appRegistry.ts` (icon `KeyRound`). Safe có trong `SELF_LOCKING_APPS`: App Lock không
  liệt kê nó, để không ai tưởng một PIN 4 số đang bảo vệ Safe.
- `SafeApp.vue` chọn màn theo `safe_status` (hỏi lại mỗi lần app hiện): chưa có → `SafeSetup.vue`; khoá →
  `SafeUnlock.vue` (hỏi Secret Key khi máy chưa có, báo "đổi ở máy khác"); mở → `SafeMain.vue` (bộ lọc, danh sách,
  chi tiết). `ItemDetail.vue`, `ItemEditor.vue`, `PasswordGenerator.vue`, `PasswordStrength.vue`, `SafeSettings.vue`,
  `HealthPanel.vue`, `DeviceSecrets.vue`, `SynAccess.vue`. `api.ts` bọc lệnh; `useSafeError.ts` dịch mã `SAFE:`.
- Thẻ toàn cục trong `App.vue`: `SafeRequestCard`, `SshApproveCard`, `CliApproveCard`; hàng đợi chung
  `useApprovalQueue.ts`; thẻ bị gỡ khi hết hạn và khi Safe khoá.
- Liên kết từ ghi chú: `synabit://safe/<id>` — chỉ id, không tiêu đề; `App.vue` mở item, mở khoá trước nếu cần.
- Thẻ consent `UseSecret` ở `useSynConsent.ts`.

## 17. Nền tảng

| Nền tảng | Trạng thái |
| --- | --- |
| macOS, Linux | Đầy đủ: keychain, `mlock`, clipboard, Quick Access, SSH agent, CLI |
| Windows | Safe, clipboard, Quick Access. Không `VirtualLock` (khoá nằm trên heap thường, vẫn xoá); không SSH agent, không CLI (`cfg(all(desktop, unix))`) |
| Android | Code biên dịch (zxcvbn bị loại, ước lượng cũ thay). Secret Key qua `SecureStore`. **Không có màn Safe**: `safe` không có trong `MOBILE_APPS` (`src/shared/platformScope.ts`), copy trả lỗi. `Safe/` vẫn đồng bộ qua máy như blob |
| iOS | Chưa phát hành; Secret Key lưu ở file |

## 18. Test

- `safe/tests.rs`: offset bố cục khớp §3; lật từng bit của keyset và item đều bị phát hiện; sai mật khẩu ≠ file hỏng;
  tráo file, sửa header, bật cờ tombstone, Safe khác; đệm; context khác nhau và có ngày; sàn và trần KDF; parser không
  panic trên bytes ngẫu nhiên; `sync::decide` không panic trên mọi thứ peer gửi.
- `safe/testdata/vectors.json` đóng băng mọi đầu ra cho đầu vào cố định (`frozen_vectors_are_what_this_build_computes`,
  `frozen_files_still_open`). Bless lại chỉ bằng `SAFE_BLESS_VECTORS=1`, và làm vậy là đổi định dạng dữ liệu đã nằm
  trong vault người dùng.
- `safe/testdata/verify_vectors.py`: cài đặt thứ hai viết từ đặc tả §2–§3 (libsodium, argon2-cffi, blake3), khớp từng
  byte với vector. Không chạy trong CI; cách chạy ở đầu file.
- `safe/testdata/kdbx/`: database do pykeepass ghi, mỗi loại cipher/KDF một file.
- `sync/scenarios.rs`: hai máy qua coordinator thật — sửa khác revision, phiên cũ, sửa-cùng-xoá, xoá-sau-sửa,
  replay, file giả được khôi phục, keyset bị thay quay lại được, xoay khoá rồi bản sửa offline từ epoch cũ vẫn gộp.
- `commands/safe.rs` tests: Emergency Kit đủ từ đúng thứ tự, chỉ cửa sổ của app dùng được Safe, Secret Key khứ hồi
  qua 12 từ và bắt lỗi chép. `src-tauri/tests/safe_cli.rs`. Giao diện: `__tests__/ItemEditor.spec.ts`,
  `SafeMain.spec.ts`, `ItemDetailDelete.spec.ts`, `useApprovalQueue.spec.ts`.
- Syn: §10.8.

## 19. Chưa làm

- Mở khoá bằng sinh trắc (Secure Enclave, Windows Hello, Android BiometricPrompt); `ctx::BIOMETRIC` và mục keychain
  riêng của Secret Key đã chừa chỗ.
- Safe trên Android: màn điện thoại, clipboard qua JNI với cờ nhạy cảm, `FLAG_SECURE`, thêm vào `MOBILE_APPS`.
- Autofill Android (`AutofillService`, khớp theo `UrlRule`).
- Quét QR: mã TOTP từ ảnh, và chuyển Secret Key sang máy mới.
- Windows: SSH agent qua named pipe, CLI, `VirtualLock`.
- Đóng gói `synabit-safe` vào bộ cài (sidecar) và đặt vào `PATH`.
- Nhật ký dùng secret riêng của Safe, mã hoá bằng `ctx::AUDIT` (hiện chỉ có audit của Syn, với placeholder).
- Test compile-fail chứng minh giá trị không in/serialize được ngoài `safe/`.
- Chim hoàng yến qua cả engine (provider giả + trang có prompt injection), không chỉ ở cửa ra.
- Cảnh báo ngay trong ô soạn tin khi người dùng dán một secret (hiện chỉ bị che trước khi tới model và trước khi lưu).
- Chặn chụp màn hình khi ở màn Safe.
- Dọn tombstone cũ.
- Đính kèm file trong item.
- Chip `synabit://safe/` hiện tiêu đề trong editor khi Safe mở.
- Audit mật mã bởi bên thứ ba trước 1.0.
