# Kiến trúc Synabit

Tài liệu sống: mô tả chương trình như nó đang có. Dữ liệu trên đĩa và trong SQLite ở
[`data-model.md`](data-model.md). Syn (trợ lý AI) ở [`syn/overview.md`](syn/overview.md). Cú pháp truy vấn ở
[`query-grammar.md`](query-grammar.md). Mục lục chung ở [`README.md`](README.md).

## 1. Tổng quan

Synabit là một ứng dụng Tauri 2: một process Rust (`src-tauri/`) giữ dữ liệu, cửa sổ và mọi việc chạm vào hệ
điều hành; một front end Vue 3 + TypeScript (`src/`) chạy trong WebView của hệ điều hành (xem `CLAUDE.md` về
engine trên từng nền tảng). Hai nửa nói chuyện qua IPC của Tauri: front end gọi command (`invoke`), Rust phát
event (`emit`).

```
           ┌──────────────── WebView (src/) ────────────────┐
           │ main.ts → App.vue | QuickEntry.vue | SafeQuick.vue │
           │ router ─ 14 mini-app ─ stores (Pinia) ─ composables │
           └───────────────┬──────────────────▲─────────────┘
                 invoke(cmd, args)            │ emit(event)
           ┌───────────────▼──────────────────┴─────────────┐
           │ app_shell::gate::check  (mọi command đi qua)     │
           │ commands/*  →  db/ · sync/ · syn/ · safe/ · ...  │
           └──┬───────────────┬───────────────┬──────────────┘
              │               │               │
        vault (thư mục)   app-data:        sync-server (iroh/QUIC)
        Markdown/JSON     vault_cache.db,  mailbox chỉ giữ blob
                          state.db,        đã mã hoá
                          timeline.db
```

Ba quyết định nền, vẫn đúng:

- **Vault là một thư mục file.** Markdown + YAML frontmatter và JSON. SQLite chỉ là chỉ mục dựng lại được từ thư
  mục, trừ vài thứ liệt kê ở [`data-model.md` §1](data-model.md#1-nguyên-tắc).
- **Một người dùng, nhiều thiết bị của chính họ.** Không có tài khoản, không có cộng tác. Sync là mã hoá đầu cuối
  qua một mailbox server không đọc được dữ liệu.
- **Rust là nơi quyết định.** Đường dẫn, vault đang mở, quyền gọi command đều được kiểm ở Rust, không tin lời
  WebView (§4).

## 2. Repository

| Thư mục | Là gì |
| --- | --- |
| `src-tauri/` | App Rust (crate `synabit_lib`, binary `synabit`, binary phụ `synabit-safe`), `tauri.conf.json`, `capabilities/`, `gen/android/` (project Gradle). |
| `src/` | Front end Vue 3. |
| `sync-server/` | Mailbox server (`synabit-sync-server`) và crate giao thức `sync-server/synabit-protocol`. Workspace Cargo riêng. |
| `coordinator-server/` | Dịch vụ ghép đôi thiết bị (axum, cổng 8090). Không được deploy, app không gọi tới (§9.4). |
| `contracts/` | JSON dùng chung cho Rust và TS (§11). |
| `e2e/` | Playwright, chạy front end với IPC giả (§12.3). |
| `deploy/` | `docker-compose.yml` production: traefik, `website`, `sync-server`. |
| `website/` | Trang giới thiệu và tài liệu (Nuxt 4 / Nuxt UI), deploy bằng Dockerfile. |
| `docs/` | Tài liệu này và các tài liệu anh em. |
| `legal/`, `THIRD_PARTY_LICENSES.md` | Giấy phép. |

## 3. Vỏ Tauri

### 3.1 Khởi động

`src-tauri/src/main.rs` chỉ gọi `synabit_lib::run()` (`lib.rs`). `run()`:

1. Cài `install_panic_logger` (panic ở mọi thread ghi vào log file).
2. Đăng ký plugin: updater, process, notification, os, deep-link, autostart (desktop; trên mobile ô đó là
   `tauri_plugin_os`), fs, dialog, opener, store, log (`Synabit.log`, 10 MB × 6 file; tắt bớt log của `loro` và
   `iroh`).
3. `manage` các state không cần DB: `watcher::WatcherState`, `files::ScanControl`, `watcher::SourceWatcherState`,
   `syn::browser::Waiting`, `syn::telegram::TelegramState`, `feeds::FeedSchedulerState`,
   `capture::QuickQuestion`, `invariants::Heartbeat`, `syn::visual::look::Looker`.
4. `setup`:
   - `invariants::watch` (theo dõi nhịp tim của trang, §12.5); trên macOS `commands::machine::setup`.
   - `DbBridge::init` mở `vault_cache.db` (gắn `state.db`); hỏng không cứu được thì `fail_startup_on_database`
     hiện hộp thoại rồi thoát. Sau đó `DbReadPool::open_beside` (3 connection chỉ đọc, `db::READERS`).
   - `app_shell::vault::restore` khôi phục vault đã mở lần trước (§4.2) và cấp quyền fs/asset cho nó
     (`watcher::grant_vault_access`).
   - Mở `timeline.db` (`TimelineStore`, `LedgerDb`); lỗi thì chạy trong bộ nhớ.
   - Desktop: dựng sẵn (ẩn) cửa sổ `quick-entry` và `safe-quick`, tray, phím tắt toàn cục.
   - Deep link: `commands::capture::capture_from_url` → `capture::enqueue` → event `capture-queued`.
   - Nếu kv `fts_needs_reindex = 1` thì `reindex_search()`.
   - `chat_engine::init_engine`, `calendar::scheduler::watch`, `syn::telegram::start` (desktop), `AppLockState`,
     `SafeClipboard`, `commands::safe::start_auto_lock`, `sync::P2pSyncState`.
5. `register_uri_scheme_protocol("synvisual", …)`: frame sandbox cho visual Syn vẽ.
6. `invoke_handler`: `tauri::generate_handler![…]` (khoảng 440 command) bọc trong `app_shell::gate::check`.
7. Vòng `run`: `ExitRequested` đi qua `quit::hold` (front end được báo `app:before-quit`, xong việc thì gọi
   `quit_ready`; quá `quit::WAIT` thì thoát luôn). `Exit` khoá Safe (`commands::safe::lock_now`) và dừng các
   phòng của Syn (macOS). `Reopen` (bấm Dock) đưa cửa sổ chính lên.

### 3.2 Cửa sổ và webview

| Label | Tạo ở | Nội dung | Ghi chú |
| --- | --- | --- | --- |
| `main` | `tauri.conf.json` | `index.html` → `App.vue` | Đóng thì ẩn (macOS ẩn cả app) để phím tắt còn sống; Quit ở tray là lối ra. |
| `quick-entry` | `build_quick_entry_window` | `#/quick-entry` → `QuickEntry.vue` | 620×148, không viền, luôn trên cùng. Cmd/Ctrl+Shift+Space. |
| `safe-quick` | `build_safe_quick_window` | `#/safe-quick` → `SafeQuick.vue` | Quick Access của Safe. Cmd+Alt+\ (macOS), Ctrl+Alt+\ (khác). Hiện lại thì phát `safe-quick://shown`. |
| `syn-browser` | `syn::pane` | trang web Syn duyệt | Webview riêng, có thể gắn vào cửa sổ `main`. Cookie ở `syn-browser-session`. |
| `node_<µs>` | `nodes::spawn_node_window` | `index.html?floatingNote=…` | Desktop. Xem §15. |

Vì `syn-browser` có thể nằm trong cửa sổ `main`, code lấy cửa sổ chính bằng `app_shell::app_window` chứ không
dùng `get_webview_window("main")` (hàm này trả `None` khi cửa sổ có hơn một webview).

### 3.3 Chỉ có trên desktop

Tray (`setup_tray`, nhãn dịch qua `set_tray_labels`; macOS có thêm "Stop all commands Syn is running"), phím tắt
(`register_capture_hotkey`), `hide_to_background`, autostart, cửa sổ phụ, Telegram bot, browsing pane, watcher
(§8.1), `open_local_file`/`reveal_in_file_manager`. Chi tiết nền tảng ở §14.

### 3.4 Binary `synabit-safe`

`src-tauri/src/bin/synabit-safe.rs` biên dịch riêng `safe/cli.rs`: `synabit-safe run -- <lệnh>` chạy lệnh với
secret từ Safe trong biến môi trường, hỏi app qua socket `safe-cli.sock` (Unix). Xem
[`features/safe.md`](features/safe.md).

## 4. `app_shell`: cửa ngõ của mọi command

`src-tauri/src/app_shell/` giữ những gì không thuộc mini-app nào: cửa sổ, vault đang mở, cổng kiểm command.

### 4.1 `gate`

Capability file của Tauri chỉ chi phối command của plugin; command của app không được ACL kiểm (repo không có
app ACL manifest). Vì vậy `gate::check` bọc quanh handler sinh ra trong `lib.rs`, nên command mới được che ngay
khi thêm vào. Ba câu hỏi, câu đầu tiên từ chối thì dừng:

1. **Webview này có được gọi command này không** (`may_call`, theo label của *webview*): `main` mọi thứ;
   `quick-entry` chỉ `QUICK_ENTRY_MAY` (`queue_capture`, `ask_syn_from_quick_entry`, `syn_get_settings`);
   `safe-quick` chỉ `SAFE_QUICK_MAY` (`safe_status`, `safe_list`, `safe_unlock`, `safe_copy_primary`);
   `syn-browser` chỉ `syn_browser_content`; label lạ: không gì cả.
2. **`vault_path` có phải vault đang mở không.** Mọi đối số tên `vault_path` phải trùng `app_shell::vault`.
3. **Đường dẫn ghi có do người dùng chọn trong hộp thoại không.** Với các command trong `CHOSEN_ARGS`
   (`export_table_xlsx`, `export_calendar_ics`, `export_contacts`, `safe_export`, …) đối số phải là đường dẫn mà
   `app_shell::dialogs` vừa đưa ra, và chỉ dùng được một lần.

Test trong `gate.rs` đọc `QuickEntry.vue`, `SafeQuick.vue`, `shared/syn/useSynEnabled.ts` để chắc chúng chỉ gọi
command trong danh sách; `e2e/windows.spec.ts` kiểm cùng điều đó lúc chạy.

### 4.2 `vault`

Vault đang mở là một static trong process (`ActiveVault`, `vault::global()`). Chỉ bốn đường được đặt nó:
`dialogs::pick_vault_folder` (desktop), `commands::vault::resolve_mobile_vault_path` (điện thoại:
`Documents/Synabit`, chuyển vault cũ từ `app_data_dir()/vault`), `restore` lúc khởi động, và
`watcher::start_vault_watcher` qua `claim` (chỉ nhận thư mục đã có `.synabit/`). Lúc khởi động `restore` thử kv
`vault_path` trong `state.db` trước, rồi `vaultPath` trong `settings.json` của plugin store
(`remembered_by_front_end`), và chỉ nhận thư mục trông như vault (`looks_like_vault`).

### 4.3 `dialogs`

Hộp thoại file mở từ Rust, để đường dẫn mà command ghi tới là đường dẫn người dùng chọn, không phải chuỗi một
script tự gõ.

## 5. Bản đồ module Rust

### 5.1 Module cấp cao (`src-tauri/src`)

| Module | Việc |
| --- | --- |
| `app_shell` | Cửa sổ, vault đang mở, cổng command (§4). |
| `commands` | Lớp `#[tauri::command]` mỏng, một file một nhóm (§5.2). |
| `db` | `DbBridge` (một writer sau `Mutex`, `DbState`), `DbReadPool`, schema, migration, truy vấn theo bảng. |
| `models` | Kiểu dùng chung: `NodeMetadata`, `NodeType`, `NodeSummary`, file, chat, nexus, Syn. |
| `utils` | Parser node (`node_parser`), link/graph (`graph_parser`), tag (`tag_grammar`), timestamp chuẩn, tên asset theo hash, `vault_doc` (JSON do app giữ trong vault), lưu trữ QuickCap/Finance. |
| `path_utils` | Đường dẫn tương đối kiểu `/`, `resolve_safe_path` (chặn thoát khỏi vault), `write_atomic`. |
| `error`, `refusal` | `AppError`; `Refused` mang mã `REFUSED:<name>` + đối số để front end dịch. |
| `search`, `search_fold`, `query`, `pipeline` | Tìm kiếm FTS5 và ngữ pháp truy vấn: parse, cây truy vấn, gấp `đ`→`d`, bước pipeline (`stats`, `seq`…). Xem [`query-grammar.md`](query-grammar.md). `search_gate` (chỉ test) so với golden file `search_gate.txt`. |
| `file_index`, `file_text` | Files app: danh tính file theo BLAKE3 nội dung (`Files/<hash>.md`), trích chữ từ PDF/Office để tìm. |
| `watcher` | Theo dõi vault và thư mục nguồn của Files (desktop), cấp quyền fs/asset theo thư mục (§8.1). |
| `calendar` | Luật thời gian: RRULE, lặp, múi giờ, ICS, nhắc việc, lịch đăng ký. Chỉ ở đây quyết định sự kiện rơi vào ngày nào. |
| `chat_engine` | Thông báo/tin nhắn hằng ngày `Messages/YYYY-MM-DD.json`, vòng nhắc việc, chạy routine của Syn. |
| `feed_engine` | RSS: tải, parse, readability, sanitize, ảnh cache, OPML, highlight, trạng thái đọc theo thiết bị. |
| `people` | Đọc/ghi danh bạ (vCard, CSV), gộp trùng, brief về một người, chuyển định dạng cũ. |
| `timeline` | Dòng thời gian từ dữ liệu vault, `timeline.db`. Xem [`features/timeline.md`](features/timeline.md). |
| `safe` | Trình quản lý mật khẩu, mã hoá riêng, SSH agent, CLI. Xem [`features/safe.md`](features/safe.md). |
| `secrets` | `SecretManager`: khoá E2EE và API key trong keychain ([`data-model.md` §10.5](data-model.md#105-lưu-khoá)). |
| `sync` | Sync E2EE qua mailbox (§9). |
| `syn` | Trợ lý AI. Xem [`syn/overview.md`](syn/overview.md). |
| `utilities` | Engine của mini-app Utilities (PDF, ảnh, âm thanh/video). Xem [`features/utilities.md`](features/utilities.md). |
| `vault_archive` | Đóng gói vault thành zip và mở lại ([`data-model.md` §9](data-model.md#9-vault-archive)). |
| `invariants` | Bất biến phía Rust, nhịp tim trang (§12.5). |
| `quit` | Giữ lệnh thoát cho front end ghi xong. |

### 5.2 Nhóm command (`src-tauri/src/commands`)

| File | Command cho |
| --- | --- |
| `nodes.rs` | Quét vault, đọc/ghi/đổi tên/xoá node, block và heading, lịch và task theo khoảng, daily note, asset, archive task xong. `write_node_inner` là đường duy nhất ghi node xuống đĩa. |
| `files.rs` | Files app: nguồn thư mục, quét, trích chữ, trang kết quả (`query_file_page`), tag hàng loạt, trùng lặp, bộ sưu tập, PDF có chú thích. |
| `nexus.rs` | Nexus: tìm kiếm, đồ thị, `run_node_query`, các loại node quan sát được. |
| `trash.rs` | `.trash/`: bỏ vào, liệt kê, khôi phục, xoá hẳn, dọn sau 30 ngày. |
| `versions.rs` | Lịch sử phiên bản note từ CRDT: liệt kê, đọc, diff, khôi phục. |
| `kept_copies.rs` | Bản sao do xung đột sync để lại: mô tả, bỏ bản giống hệt. |
| `vault_health.rs` | Tìm note trùng. |
| `rename_property.rs`, `tags.rs` | Sửa hàng loạt một khoá frontmatter, một tag, một loại node. |
| `migration.rs` | Đường ghi cho migration dữ liệu và cờ chạy-một-lần. |
| `capture.rs` | Hàng đợi capture (deep link, share sheet Android, phím tắt), câu hỏi từ quick-entry. |
| `whiteboards.rs` | Bảng trắng: tạo/sửa/xoá, lịch sử phiên bản riêng, thư viện hình. |
| `finance.rs` | Ghi một giao dịch mà không viết lại cả tháng. |
| `people.rs` | Nhập/xuất danh bạ, trùng lặp, quan hệ, brief. |
| `calendar_subs.rs` | Lịch đăng ký (ICS chỉ đọc). |
| `feeds.rs` | Feeds: nguồn (file trong vault), bài (SQLite), lịch tải. |
| `timeline.rs` | Đọc và trích dòng thời gian. |
| `tables.rs` | Xuất Rich Table ra `.xlsx` (desktop). |
| `thumbnails.rs` | Ảnh thu nhỏ cho thẻ QuickCap. |
| `vault.rs` | Vault trên điện thoại, mở file trong vault, xuất/nhập archive. |
| `sync.rs`, `e2ee.rs` | Kết nối mailbox, chạy sync, metric; tạo/khôi phục khoá E2EE. |
| `app_lock.rs` | PIN khoá app (Argon2id), danh sách app/note bị khoá. |
| `safe.rs` | Lớp mỏng trên `crate::safe`. |
| `syn.rs`, `connector.rs`, `telegram.rs`, `machine.rs` (macOS) | Syn: hội thoại, chạy, quyền, connector, Telegram, "phòng" trên máy. |
| `utilities.rs` | Utilities. |
| `chat.rs` | Đọc và đánh dấu đã đọc `Messages/`. |
| `diagnostics.rs` | Thông tin chẩn đoán, xuất log (không có telemetry). |
| `paste.rs`, `maps.rs` | Dán chữ thuần (macOS); giải link rút gọn Google Maps. |

## 6. Front end

### 6.1 Khởi động (`src/main.ts`)

Tạo `#app-toasts` trước khi mount (mọi toast `Teleport` vào đó). Chọn root theo hash: `#/quick-entry` →
`QuickEntry.vue`, `#/safe-quick` → `SafeQuick.vue`, còn lại `App.vue`; mỗi root là một `import()` riêng nên cửa
sổ nhỏ không tải cả app. Sau đó `installGlobalErrorLogging`, Pinia, router (chỉ cửa sổ chính), i18n (`en`, `vi`),
mount, rồi `watchPage` (§12.5). `App.vue` gọi `initEventBus()`, chọn vault, quét, kết nối sync, gắn listener.

### 6.2 Router, registry, quyền hiện app

- `src/shared/appRegistry.ts`: `BUILT_IN_APPS: AppEntry[]` với `AppEntry { id, name, icon, view }`. `id` vừa là
  tên route, path route, vừa là khoá lưu trong settings. Cũng có `SELF_LOCKING_APPS = ['safe']`,
  `APPS_SYN_ALWAYS_READS`, `appById`, `appName`.
- `src/router/index.ts`: `createWebHashHistory`; mỗi app một route `/<id>`; `/` → `/nexus`; `/chat`, `/syn` →
  `/messages`. `beforeEach` gọi `redirectTarget` của `shared/appAccess.ts`.
- `src/shared/platformScope.ts`: chính sách nền tảng. Điện thoại chỉ có `MOBILE_APPS = nexus, quickcap, note,
  task` và chỉ view `list` của Tasks. `isMobileOS` lấy từ `@tauri-apps/plugin-os`, không theo kích thước cửa sổ.
- `src/shared/simpleMode.ts`: lựa chọn của người dùng. `SIMPLE_MODE_APPS = quickcap, note, task, calendar,
  people, finance`, trang chủ `note`; `simpleModePass` cho mở một app một lần. Chỉ ẩn, không đổi dữ liệu.
- `src/shared/appAccess.ts`: gộp hai chính sách trên với `hiddenSidebarApps` (`appOffered`, `redirectTarget`,
  `sidebarApps`).
- `src/composables/usePlatform.ts`: `useMobileLayout = isMobileOS || width < 768`. Cửa sổ desktop hẹp dùng layout
  mobile nhưng vẫn đủ app.

### 6.3 Layout và store

`src/layouts/DesktopLayout.vue` (sidebar trái) và `MobileLayout.vue` (thanh dưới, vuốt giữa các app), chọn trong
`App.vue`. Store Pinia (`src/stores/`): `useAppStore` (vault, cài đặt UI/sync, lưu qua plugin store
`settings.json`), `useAppLockStore`, `useNavigationStore` (back/forward riêng của app). Trạng thái của từng mini-app
nằm trong composable của nó (ví dụ `useFileStore`, `useWhiteboardStore`), không phải store Pinia.

### 6.4 Mười bốn mini-app (`src/mini-apps/`)

| id | Thư mục | Việc |
| --- | --- | --- |
| `nexus` | `nexus` | Tìm toàn văn và đồ thị mọi node, cả loại app không biết. |
| `messages` | `messages` | Syn: hội thoại, lần chạy, đồng ý, routine, skill, connector, Telegram. |
| `quickcap` | `quickcap` | Ghi nhanh dạng masonry: chữ, ảnh, link, âm thanh. |
| `note` | `note` | Trình soạn Tiptap; note nhúng truy vấn, bảng trắng, PDF, công thức, bản đồ. |
| `task` | `task` | List, board, table, ma trận Eisenhower; lặp, việc con, ngân sách dự án. |
| `calendar` | `calendar` | Sự kiện, RRULE, lịch đăng ký, âm lịch. |
| `file` | `files` | Quản lý thư mục người dùng chọn, xem file, tìm trùng. |
| `whiteboard` | `whiteboard` | Canvas vô hạn, sơ đồ, mind map, tự bố trí (ELK/MSAGL). Xem [`features/whiteboard-layout.md`](features/whiteboard-layout.md). |
| `people` | `people` | Danh bạ, tương tác, nhắc, quà. |
| `finance` | `finance` | Sổ thu chi theo tháng, nợ, giao dịch định kỳ, nhập CSV. |
| `feeds` | `feeds` | Đọc RSS. |
| `things` | `things` | Duyệt mọi loại node, schema, view đã lưu; Rich Table ([`features/rich-table.md`](features/rich-table.md)). |
| `safe` | `safe` | Mật khẩu, TOTP, nhập từ 1Password/Bitwarden/KeePass/CSV, SSH agent. |
| `utilities` | `utilities` | Công cụ file chạy tại máy. |

## 7. Front end gọi Rust

### 7.1 Command

Không có một lớp bọc chung: `invoke` từ `@tauri-apps/api/core` được gọi trực tiếp, cộng vài helper có kiểu:
`src/composables/useNodeService.ts` (CRUD node; tự lấy `vaultPath`, phát bus event `node:created/updated/deleted`;
`trashNode` cho mọi xoá người dùng yêu cầu, `deleteNode` chỉ cho file app tự dọn), `src/mini-apps/safe/api.ts`,
`src/mini-apps/utilities/api.ts`. Kiểu dữ liệu chung ở `src/types/ipc.ts`. Lỗi: Rust trả `AppError` đã serialize;
`src/shared/refusal.ts` dịch `REFUSED:<name>`, `src/shared/errorText.ts` cho mọi lỗi khác (ESLint cấm `String(e)`).

`src/__tests__/ipcContract.spec.ts` giữ hai phía khớp nhau: mọi `invoke('x')` dạng literal phải có trong
`generate_handler!` của `lib.rs`, mọi `listen('x')` phải xuất hiện như chuỗi trong Rust (hoặc do front end tự
phát).

### 7.2 Event

`src/composables/useEventBus.ts` (`initEventBus`, `TauriEventMap`) nối event Tauri sang bus nội bộ:
`vault-file-modified` → `vault:file-modified`, `vault-file-created-deleted`, `new-chat-message` →
`chat:new-message`, `e2ee-setup-required`, `feed-refresh-completed`, `syn-stream-token`, `syn-pull-progress`, …
Nhiều component khác `listen` trực tiếp. Các event chính:

| Event | Phát từ | Nghe ở |
| --- | --- | --- |
| `vault-file-modified`, `vault-file-created-deleted` | `watcher.rs` | bus → `App.vue` |
| `file-source-changed`, `file-scan-progress`, `file-text-progress`, `duplicate-*` | `watcher.rs`, `commands/files.rs` | `useFileStore.ts` |
| `new-chat-message` | `chat_engine.rs` | bus |
| `capture-queued`, `syn-quick-question`, `app:before-quit` | `lib.rs`, `quit.rs` | `App.vue` |
| `safe-quick://shown`, `safe://locked`, `safe://cli-approve`, `safe://ssh-approve`, `safe://request` | `lib.rs`, `commands/safe.rs`, `safe/*` | `SafeQuick.vue`, `useApprovalQueue.ts`, `SafeRequestCard.vue` |
| `syn-*` (stream, tool call, consent, writes, routines, …) | `syn/*` | `src/mini-apps/messages/composables/*` |
| `sync-server-push` | `sync/adapter/server.rs` | `useSync.ts` |
| `utility-progress` | `commands/utilities.rs` | `utilities/api.ts` |
| `feeds:refreshed` | `commands/feeds.rs` | `FeedsApp.vue` |

Danh sách event của Syn ở [`syn/overview.md`](syn/overview.md).

## 8. Watcher và chỉ mục

### 8.1 Từ đĩa vào chỉ mục

- **Mở vault:** `App.vue` gọi `start_vault_watcher` (ghi kv `vault_path`, cấp quyền fs/asset) rồi `scan_all_nodes`
  → `nodes::scan_vault_into_db`: đi khắp vault, chỉ `.md`/`.json`/`.canvas`, bỏ qua thư mục theo
  `is_in_unscanned_dir` (dot-folder, `assets`, `Files`, `Syn`, `Timeline/` gốc, `Safe/` gốc, `Feeds/state/`).
  File có `timestamp` (mtime ms) không đổi thì bỏ qua. Đọc DB một lần, dựng `NodeResolver` một lần, làm việc với
  file khi *không* giữ khoá DB, ghi theo lô. Node có file đã mất thì xoá cùng cạnh, block, mục tìm kiếm
  (`remove_orphaned_nodes`). Trả `ScanReport { indexed, removed, failed }`.
- **Desktop đang chạy:** `watcher::start_vault_watcher` dùng `notify`; một thread poll 100 ms gom sự kiện, phát
  `vault-file-created-deleted` sau 500 ms yên và `vault-file-modified` sau 2 s yên. Bỏ qua `.DS_Store`, file
  `~`, `.tmp` (file tạm của `write_atomic`), `.db*`, `.git/`, `.Trash/`. `App.vue` nhận và gọi
  `scan_specific_nodes(paths)`, rồi kích sync (`watcher_create_delete`/`watcher_modified`).
- **Điện thoại:** không có watcher (`watcher::mobile_stub`); `App.vue` quét lại khi app trở lại foreground
  (`visibilitychange` → `rescanOnResume`).
- **Mỗi file được quét:** `parse_file_to_node` → `upsert_node`, mục FTS (`upsert_search_entry`), cạnh
  (`sync_node_edges`), và `bridge_external_edits` đưa nội dung vào CRDT để sync và lịch sử phiên bản thấy sửa
  đổi từ ngoài app.

### 8.2 Từ app xuống đĩa

`nodes::write_node_inner` (sau `write_node_file`, cũng là đường của tool Syn): kiểm `NodeType` (lạ chỉ cảnh báo),
gộp property với file trên đĩa, dựng Markdown (`markdown_with_frontmatter`) hoặc JSON, gán/giữ `node_id`
(`sync::core::identity::resolve_node_id_in_content`), `write_atomic`, ghi `sync_document_paths`, đưa vào CRDT
(Markdown: thao tác ký tự; Finance: theo dòng; JSON khác: thay snapshot), cập nhật hàng `nodes`, FTS, cạnh, và
nếu đổi tiêu đề thì sửa các nhắc tên trong note khác (`update_node_mentions`).

### 8.3 Đọc

`DbState` là một connection writer duy nhất sau `Mutex` (`Hold::hold` lấy lại khoá bị panic đầu độc và rollback).
`DbReadPool` giữ 3 connection chỉ đọc (WAL) cho các lần đọc mà giao diện chờ: tìm kiếm, một node, danh sách,
backlink, truy vấn. Connection nào mở trên `vault_cache.db` cũng phải `local_state::attach` để thấy `state.db`.

### 8.4 Files app

Thư mục nguồn ngoài vault nằm trong `state.file_sources`. Quét (`files::scan_directory`, huỷ được qua
`ScanControl`) ghi node `file` có id `Files/<blake3>.md` và `file_locations` (đường dẫn tuyệt đối → node). Chữ
trong tài liệu được trích dần (`file_text::extract`, bảng `file_text`), phát `file-text-progress`. Danh sách là
trang có phân trang (`query_file_page`, `query_file_ids`). Số đo ở [`ops/performance.md`](ops/performance.md).

## 9. Sync

Mô hình dữ liệu (định danh, CRDT, mã hoá, khoá, bảng) ở [`data-model.md` §10](data-model.md#10-sync). Ở đây là
các phần chạy.

### 9.1 Trong app (`src-tauri/src/sync/`)

| File | Việc |
| --- | --- |
| `coordinator.rs` | `SyncCoordinator::sync`: một lần chạy đầy đủ (§9.3). Không liên quan tới `coordinator-server/`. `coordinator/` chỉ chứa test. |
| `adapter/mod.rs`, `adapter/server.rs` | Trait `SyncAdapter` (push, pull_page, ack, asset…); bản duy nhất là `SynabitServerAdapter` (`SERVER_PROVIDER_ID = "server"`). |
| `core/` | `identity` (vault id, node id), `change` (phát hiện thay đổi, dựng payload), `apply` (áp entry đến), `crdt`/`node_document`/`finance_document` (Loro), `merge`/`board_merge` (JSON gộp từng mục), `adopt` (lịch sử không chung gốc), `asset`/`asset_sync` (chunk), `crypto`. |
| `key_rotation.rs` | Đếm epoch thu hồi thiết bị; thu hồi chỉ là kiểm soát truy cập ở server, không đổi khoá. |
| `progress.rs`, `utils.rs`, `protocol.rs` | Kiểu tiến độ/xung đột; danh sách file được sync; re-export giao thức. |
| `harness.rs`, `scenarios.rs` | Chỉ test: hai thiết bị với mailbox trong bộ nhớ chạy coordinator thật. |

Command: `commands/sync.rs` (`sync_connect`, `sync_full` — một lần chạy một lúc qua mutex `SYNC_RUN`, lần gọi thứ
hai nhận `sync_busy`; `sync_disconnect`, `sync_status`, `sync_metrics`, `sync_current_epoch`,
`sync_revoke_device`) và `commands/e2ee.rs` (`check_e2ee_status`, `setup_e2ee`, `restore_e2ee_from_phrase`,
`get_recovery_phrase`). Front end: `src/composables/useSync.ts` (chạy theo chu kỳ, khi foreground, khi watcher
báo, khi nhận `sync-server-push`; thử lại sau 15 s nếu bận), `SettingsModal.vue` (địa chỉ server,
`OFFICIAL_SERVER` = `sync.synabit.net:4433` + endpoint id), `E2eeOnboarding.vue`, `SyncConflictsDialog.vue`.

### 9.2 Kết nối

Client tạo `iroh::Endpoint` (preset `Minimal`), quay số thẳng tới public key của server tại địa chỉ IP đã biết
(không qua relay), mở một stream hai chiều, gửi `MailboxRequest::Auth { vault_hash, mailbox_token, device_id }`.
Một task đọc chuyển `NotifyNewData` của server thành event `sync-server-push`. Ghép thiết bị không có giao thức:
thiết bị mới nhập cùng 12 từ khôi phục và cùng địa chỉ server.

### 9.3 Một lần chạy

1. Preflight: `get_sync_plan`, đối chiếu incarnation/vault id ở server; trạng thái provider phải `Ready`.
2. Gửi phần outbox còn tồn; nén lịch sử CRDT (`compact_all_crdt`).
3. Phát hiện thay đổi (`detect_local_changes`, `detect_deletions`) bằng hash file so với baseline, dùng
   `sync_stat_cache` để khỏi hash lại file không đổi.
4. Dựng entry: áp file vào CRDT, `export_snapshot`, postcard, lz4 + XChaCha20-Poly1305, xếp vào `sync_outbox`.
   Asset tách chunk và tải lên trước entry tham chiếu.
5. Note Markdown mới chưa có baseline được giữ lại tới sau bước pull (tránh hai thiết bị cùng tạo một đường dẫn).
6. Pull theo trang (1000 entry / 10 MiB), xếp vào `sync_inbox`, tải chunk trước, kiểm hash, giải mã, kiểm đường
   dẫn an toàn, áp (`apply_doc_payload` / `apply_delete_payload`), tiến cursor bằng compare-and-swap, gửi `Ack`.
7. Gửi các note đã giữ lại. Trả `SyncResult { pulled, pushed, deleted, conflicts, … }`.

### 9.4 Server và các crate

- **`sync-server/`** (`synabit-sync-server`, Rust): iroh endpoint (preset `N0`) trên UDP 4433, ALPN
  `synabit/mailbox/1`, khoá endpoint lưu ở `data/server.key`; HTTP `/health` trên 8080 (trả endpoint id); SQLite
  `data/mailbox.db` và blob ở `data/blobs/`. Không có tài khoản: `vault_hash` mới được đăng ký lần đầu kèm
  `mailbox_token`. Hạn mức mặc định 1 GiB/vault, tối đa 10 kết nối/vault, idempotent theo `operation_id`. GC chỉ xoá
  entry mọi thiết bị đã ack và đã có entry mới hơn cho cùng tài liệu, nên phát lại từ seq 0 dựng lại được cả vault.
  Cấu hình mẫu `config.example.toml`; deploy bằng `sync-server/Dockerfile` và `deploy/docker-compose.yml`.
- **`sync-server/synabit-protocol`**: kiểu giao thức (`MailboxRequest`, `MailboxResponse`, `MailboxEntry`,
  `SyncPayload`, `SyncEntryKind`, `AssetRef`…), postcard, khung độ dài 4 byte big-endian, tối đa 128 MiB. App phụ
  thuộc qua `synabit_protocol = { package = "synabit-protocol", path = "../sync-server/synabit-protocol" }`.
- **`sync-server/sync-protocol/`**: thư mục rỗng còn sót (chỉ build cũ), không có mã.
- **`coordinator-server/`**: dịch vụ ghép đôi P2P (axum, cổng 8090, mã ghép sống 5 phút trong bộ nhớ;
  `/pair/register`, `/pair/lookup/:code`, `/pair/accept`, `/pair/poll/:code`). Không deploy; app không có command
  `p2p_pair_*` nào. Giữ lại cho khi có ghép đôi P2P.

## 10. Syn

Trợ lý AI nằm ở `src-tauri/src/syn/` (engine, tool, provider Ollama/OpenAI-compatible/Gemini/Anthropic, quyền,
connector, Telegram, visual, phòng trên máy macOS) và `src/mini-apps/messages/`. Mặc định provider là Ollama tại máy.
Toàn bộ ở [`syn/overview.md`](syn/overview.md) và các tài liệu `syn/*`.

## 11. Hợp đồng dùng chung (`contracts/`)

Mỗi file là một nguồn sự thật mà cả Rust và TS đọc; Rust đọc bằng
`include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../contracts/…"))`, nên đổi chỗ file thì build gãy.

| File | Rust | TS | Bắt buộc bằng |
| --- | --- | --- | --- |
| `invariants.json` | `invariants.rs` (`CATALOG`, lúc chạy) | `src/shared/invariants/index.ts` (lúc chạy) | `debug_assert!` id đã biết; `invariants.spec.ts` |
| `quickcap-colours.json` | `utils/quickcap_storage.rs` (`COLOURS`, lúc chạy) | `mini-apps/quickcap/parsing.ts` (lúc chạy) | cả hai đọc cùng file |
| `tag-grammar.json` | `utils/tag_grammar.rs` (test) | `quickcap/__tests__/parsing.spec.ts` | test hai phía |
| `rrule.json` | `calendar/rrule.rs` (test) | `calendar/__tests__/rrule.spec.ts` | test hai phía |
| `recurrence.json` | `calendar/recurrence.rs` (test) | — | chỉ Rust; logic lặp chỉ còn ở Rust |

Ngoài `contracts/`, vài test Rust đọc thẳng file TS: `models/node.rs` so union `NodeType` trong
`useNodeService.ts`; `app_shell/gate.rs` đọc các cửa sổ phụ.

## 12. Test

### 12.1 Rust

`cd src-tauri && cargo test --lib --tests`: unit test cạnh code, `tests/safe_cli.rs` chạy binary `synabit-safe`
thật, `sync::harness` + `sync::scenarios` (hai thiết bị; test `#[ignore]` ở đó là lỗi đã biết), golden file
`search_gate.txt`. Probe thời gian `#[ignore]` ở [`ops/performance.md`](ops/performance.md). Feature `eval` dựng
harness đánh giá Syn ([`syn/eval.md`](syn/eval.md)); `machine-selftest` chỉ cho đo phòng trên bản bundle macOS.
`sync-server`: `cargo test` và `cargo test -p synabit-protocol`.

### 12.2 Vitest

`npm run test:unit` (hoặc `npx vitest run`): jsdom, `src/**/*.{test,spec}.*`, setup `src/test-setup.ts`. Test
xuyên app ở `src/__tests__/`: `ipcContract.spec.ts` (§7.1), `deletes.spec.ts` (mọi lệnh xoá phải thuộc một trong
ba loại: thường — có Undo và Trash; luôn hỏi; không phải xoá), `designFloor.spec.ts` (không chữ dưới 12px, không
`text-gray-400`), `QuickEntry.ime.spec.ts`.

### 12.3 Playwright (`e2e/`)

`npm run e2e`: WebKit, một worker, front end chạy bằng `vite` cổng 1431 với `e2e/fakeTauri.js` (vault trong bộ
nhớ trả lời `invoke`, ghi `__fake.calls/unknown/violations`), chặn mọi request ra ngoài localhost. `monkey.spec.ts`
(`npm run monkey`, `MONKEY_SEED`, `MONKEY_STEPS`), `notes.spec.ts`, `windows.spec.ts`. `npm run visual-lint`
(`playwright.visuals.config.ts`, `e2e/visual-lint/`) kiểm bộ lint visual của Syn.

### 12.4 Audit (`src/audit`)

`npm run audit` với `SYNABIT_AUDIT_VAULT` (không đặt thì bỏ qua), tuỳ chọn `SYNABIT_AUDIT_LOGS`,
`SYNABIT_AUDIT_DAYS`, `SYNABIT_AUDIT_OUT`, `SYNABIT_AUDIT_COMPARE` (manifest của thiết bị khác). Chỉ đọc một vault
thật và log của app, kiểm mọi bất biến, ghi báo cáo và manifest.

### 12.5 Bất biến

Định nghĩa ở `contracts/invariants.json`: `note.roundtrip`, `sync.converges`, `ui.responsive` (không khối nào trên
thread trang quá 500 ms), `ui.page-alive`, `ui.no-uncaught-error`, `syn.claims-match-tools`. Vi phạm là một dòng log
`[invariant] {json}` từ cả hai phía. Front end: `src/shared/invariants/` (`watchPage.ts` tick 100 ms đo khối,
gọi `page_alive` mỗi 2 s). Rust: `invariants.rs` (`Heartbeat`, báo `ui.page-alive` khi trang đang hiện ngừng đập
quá 6 s; `claims_action` cho lượt Telegram).

### 12.6 Dev stub

`dev-stub.html` và `dev-stub-*.json` ở gốc repo bị gitignore: một `__TAURI_INTERNALS__` giả để mở giao diện trong
trình duyệt (`http://localhost:1420/dev-stub.html`) với dữ liệu chụp từ vault thật. Không thay cho `e2e/`.

## 13. CI (`.github/workflows`)

| Workflow | Khi nào | Làm gì |
| --- | --- | --- |
| `checks.yml` | `workflow_call` | Ubuntu: `type-check`, ESLint (`--max-warnings 200`), Vitest, `npm audit --omit=dev`, cargo-deny (`src-tauri/deny.toml`), `cargo test --lib --tests`, test `synabit-protocol` và `sync-server`. macOS: `cargo test --lib --tests`. |
| `android.yml` | push `main`, PR chạm `src/`, `src-tauri/`, `sync-server/`, `contracts/`; tay | `checks`, rồi AAB release ký số, lint Gradle, kiểm keep rule R8. Xem [`ops/android-release.md`](ops/android-release.md). |
| `release.yml` | tag `v*`; tay | `checks`, rồi build macOS (aarch64, x86_64), Windows, Linux bằng `tauri-action`, ký artifact updater, tạo GitHub release nháp. |

Playwright, monkey, visual-lint và audit không chạy trong CI.

## 14. Nền tảng

| | macOS | Windows / Linux | Android |
| --- | --- | --- | --- |
| App hiện | 14 | 14 | 4 (`MOBILE_APPS`), Tasks chỉ list |
| Watcher vault | `notify` | `notify` | quét lại khi foreground |
| Tray, phím tắt, cửa sổ phụ, autostart, updater | có | có | không (capability `desktop.json`; Play cấm tự cập nhật) |
| Telegram bot, browsing pane, `.xlsx` | có | có | không |
| Phòng của Syn (`syn::machine`), `utilities::room`, `utilities::vision` | có | không | không |
| Safe: SSH agent, `synabit-safe` | có | Linux có, Windows không | không |
| Khoá bí mật | Keychain (crate `keyring`) | kho khoá của OS qua `keyring` | `SecureStore.java` (EncryptedSharedPreferences) |
| Nhắc việc | `calendar::scheduler` trong app | như macOS | giao cho lịch của OS |
| Vault | người dùng chọn | người dùng chọn | `Documents/Synabit` |

Android còn có: share sheet và lối tắt launcher ghi capture vào `pending-captures/` (`capture::import_handoff`),
`init_rustls` chạy bằng `ctor`, `minSdk = 24`. Có script `tauri:ios` và nhánh iOS trong `secrets.rs` nhưng iOS
không phải nền tảng phát hành (không có `gen/apple`).

`src-tauri/tauri.conf.json`: identifier `com.synabit.app`, `bundle.macOS.minimumSystemVersion = 14.4`, updater lấy
`latest.json` từ GitHub release, deep link `com.synabit.app`, CSP cho phép frame `synvisual://localhost`, scope
asset protocol là thư mục của app (vault được cấp lúc chạy, §8.1).

## 15. Chưa làm

- App ACL manifest cho command của app (thay `gate::may_call` bằng quyền của Tauri).
- Ghép đôi thiết bị qua `coordinator-server/` (chưa có command `p2p_pair_*`).
- Cửa sổ note nổi `node_<µs>`: `spawn_node_window` tạo được, nhưng `gate::may_call` chưa cấp quyền cho label đó.
- Bootstrap, checkpoint, trash-meta và xoay token trong giao thức sync: đã định nghĩa, client chưa gửi.
