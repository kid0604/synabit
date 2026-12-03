# Mô hình dữ liệu Synabit

Tài liệu sống: dữ liệu nằm ở đâu, có hình gì, và luật nào giữ nó. Các phần chạy (watcher, sync, command) ở
[`architecture.md`](architecture.md). Dữ liệu riêng của từng tính năng ở `features/*` (Timeline, Safe, Rich Table…)
và `syn/*`.

## 1. Nguyên tắc

- **Vault là sự thật.** Mọi thứ người dùng làm ra là file trong thư mục vault: Markdown + YAML frontmatter, hoặc
  JSON. Đọc được bằng trình soạn khác, diff được bằng git.
- **`vault_cache.db` là chỉ mục**, dựng lại bằng cách quét vault (§5). Những thứ trong nó *không* dựng lại được:
  lịch sử phiên bản note (log CRDT, §6), outbox/inbox/baseline của sync (§10), bài feed đã tải, và peer id CRDT
  của thiết bị. Vì vậy file hỏng được đổi tên sang `vault_cache.db.corrupt-<giây>` chứ không bị xoá.
- **Thứ thuộc về thiết bị** (vault đang mở, `device_id`, thư mục nguồn của Files, nhắc việc đã báo, ghép đôi
  Telegram, server sync, capture chờ vault) ở `state.db`, để xoá cache không mất chúng (§5.4).
- **Không mã hoá lúc nằm trên đĩa**, trừ Safe. Vault và chỉ mục là file thường; mã hoá cả đĩa là việc của
  FileVault/BitLocker/LUKS. Dữ liệu chỉ được mã hoá khi rời máy qua sync (§10.4).
- **Đường dẫn trong vault luôn tương đối, dấu `/`** (`path_utils::to_relative`), và mọi đường dẫn từ ngoài vào
  đi qua `path_utils::resolve_safe_path` (chặn `..`, đường tuyệt đối, ký tự ổ đĩa).

## 2. Vault

### 2.1 Thư mục nội dung

Thư mục mặc định theo loại node: `src/shared/nodeRoutes.ts::folderForType` (front end) và
`syn/tools.rs::folder_for_type` (Rust). Loại không có trong bảng đi vào thư mục mang tên loại viết hoa chữ đầu;
loại rỗng vào `Notes`.

| Đường dẫn | Loại / định dạng | Ghi bởi |
| --- | --- | --- |
| `Notes/<uuid>.md` | `note`, MD. Daily note có thêm `date: YYYY-MM-DD` và tag, tìm theo tiêu đề. | `create_node_file`, `open_daily_note`, front end |
| `Notes/<tiêu đề>.json` | `note` dạng JSON (clip từ Feeds) | `feeds/composables/useFeedActions.ts` |
| `Tasks/<uuid>.md`, `Projects/<uuid>.md` | `task`, `project` | `task/composables/*` |
| `Events/<uuid>.md` | `event` | `calendar/composables/useEventForm.ts` |
| `QuickCaps/<uuid>.md` | `quickcap` (`tags` lấy từ `#từ`, `color`, `source`) | `quickcap/useQuickCapWriter.ts` |
| `People/<uuid>.md`, `People/owner.md` | `person` (`is_owner: true` cho chủ vault) | `people/*` |
| `People/Interactions/<uuid>.md` | `interaction` (`person_id`, `interaction_type`, `date`, `mood`) | `people/TimelineTab.vue` |
| `Filters/<uuid>.md` | `filter` (truy vấn đã lưu) | Tasks, People |
| `Templates/<uuid>.md` | `note` dùng làm mẫu | `note/templates/noteTemplates.ts` |
| `Lens/<uuid>.md` | `lens` | `shared/lenses.ts` |
| `Moments/<uuid>.md`, `Decisions/…` | `moment`, `decision` | `timeline/moments.rs`, `timeline/reflect.rs` |
| `<Loại>/<uuid>.md` | loại bất kỳ do Things tạo | `things/composables/*` |
| `<Thư mục loại>/mirror-<connector>/<hash16>.md` | bản sao từ connector của Syn | `syn/connector/mirror.rs` |
| `Notes/archived/`, `Tasks/archived/`, `Events/archived/` | node `status: done` cũ hơn N ngày được chuyển vào | `archive_done_nodes` |
| `Whiteboards/whiteboard-<ms>.whiteboard.json` | `whiteboard`: `title, type, tags, nodes, edges, viewport, metadata` | `commands/whiteboards.rs` |
| `Whiteboards/Libraries/<tên>.boardlib.json` | thư viện hình | `write_board_library` |
| `Finance/YYYY-MM.json` | `finance_month`, `metadata.transactions[]`, `metadata.financeSchema = 2` | Finance, tool Syn |
| `Finance/Config.json`, `Debts.json`, `Recurring.json` | `finance_config`, `finance_debts`, `finance_recurring` | `FinanceApp.vue` |
| `Files/<blake3-64hex>.md` | sidecar metadata của một file ngoài vault; chỉ được ghi khi người dùng gắn tag/nhãn | `write_node_file` (§4.6) |
| `assets/<blake3-32hex>.<ext>` | đính kèm (§11) | `save_asset`, `copy_asset_to_vault` |
| `assets/.thumbs/<stem>.webp` | ảnh thu nhỏ (không sync) | `commands/thumbnails.rs` |
| `Messages/YYYY-MM-DD.json` | mảng `ChatMessage` (thông báo, nhắc việc trong ngày) | `chat_engine::post` |
| `SYN.md` | chỉ dẫn thường trực cho Syn | `syn/instructions.rs` |
| `SynMemory/`, `SynSkills/`, `SynThreads/`, `SynConnectors/`, `SynVisuals/` | `syn_memory`, `syn_skill`, `syn_thread`, `syn_connector`, `syn_visual` | `syn/*`, xem [`syn/overview.md`](syn/overview.md) |

### 2.2 JSON app giữ hộ người dùng

Những thứ là quyết định của người dùng nhưng không phải node. Ghi qua `utils/vault_doc.rs::write`, hai luật: file
không đọc được thì không bao giờ bị ghi đè; giữ nguyên dấu mà sync đã đóng.

| Đường dẫn | Nội dung | Sync gộp |
| --- | --- | --- |
| `Calendar/subscriptions.json` | `{subscriptions:[{id,url,name,colour,enabled,remind,created_at,updated_at,removed_at?}], metadata}`. Nội dung lịch vẫn chỉ là cache trong DB. | từng mục |
| `Feeds/sources.json` | mảng `StoredFeedSource` (`id,url,site_url,feed_type,title,…,update_interval,is_paused`) | cả file |
| `Feeds/categories.json`, `config.json`, `rules.json` | danh mục, cấu hình, luật | cả file |
| `Feeds/highlights.json` | `{highlights:[{id,source_id,guid,text,occurrence,note,created_at,updated_at,removed_at?}]}` | từng mục |
| `Feeds/state/<device_id>.json` | trạng thái đọc của *một* thiết bị: `"sourceId|guid" → {r,s,l,t}` | mỗi thiết bị một file |
| `Syn/<uuid>.json`, `Syn/runs/…`, `Syn/settings.json`, `Syn/connectors.json`, `Syn/routines.json`, `Syn/proposals.json`, `Syn/declined.json`, … | hội thoại, lần chạy, cài đặt của Syn | routines/proposals/declined từng mục; còn lại cả file |
| `Syn/syn_index.json` | chỉ mục hội thoại | không sync (chỉ ở máy) |
| `Timeline/…` | dữ liệu dẫn xuất và chỉnh sửa của Timeline, file theo thiết bị | xem [`features/timeline.md`](features/timeline.md) |
| `Safe/keyset.safe`, `Safe/items/<32hex>.safe` | Safe, đã mã hoá; `Safe/conflicts/` chỉ ở máy | xem [`features/safe.md`](features/safe.md) |

"Cả file" là last-writer-wins theo `metadata.updated_at` (§10.2).

### 2.3 `.synabit/`

Có `.synabit/` là dấu hiệu một thư mục là vault (`app_shell::vault::looks_like_vault`). Dot-folder nên không bị
quét và không được sync; nó đi theo vault archive (§9) để vault khôi phục giữ danh tính.

| Đường dẫn | Nội dung |
| --- | --- |
| `vault.json` | `{schemaVersion: 1, vaultId: <uuid>}`, ghi một lần, nguyên tử (`sync::core::identity`). |
| `approvals.json` | Quyền đã cấp cho Syn: `consent, servers, read_only, instances, routines, skills, provider, doors`. File cũ chuyển vào `migrated/`. |
| `audit.json` | Nhật ký hành động của Syn, tối đa 2000 mục. |
| `runs/<runId>.json` | Quyền của một lần chạy, phía thiết bị. |
| `staging/<id>.csv` + `<id>.json` | Giao dịch Syn đề xuất cho Finance, chờ duyệt. |
| `mirror-state.json` | Trạng thái của các connector mirror. |
| `safe/settings.json`, `safe/seen.json` | Cài đặt Safe của thiết bị; chống rollback. |

### 2.4 `.trash/`

Xem §7. `.trash/<đường dẫn gốc>` cho node, `.trash/files/<đường dẫn tuyệt đối bỏ gốc>` cho file của Files app,
`.trash/Syn/<id>.json` + `.trash/Syn/<id>.runs/` cho một hội thoại và các lần chạy của nó.

### 2.5 Cái gì được quét, cái gì được sync

| | Quét vào chỉ mục node | Sync |
| --- | --- | --- |
| Đuôi | `.md`, `.json`, `.canvas` | `.md`, `.json`, `.canvas` là tài liệu CRDT; mọi file khác là asset (chunk) |
| Bỏ qua | thư mục bắt đầu bằng `.`, thư mục tên `assets`, `Files`, `Syn` ở bất kỳ cấp nào; `Timeline/`, `Safe/`, `Feeds/state/` ở gốc (`nodes::is_in_unscanned_dir`) | file/thư mục bắt đầu bằng `.`; `*.db`, `*.db-wal`, `*.db-shm`; `Syn/syn_index.json`, `Safe/conflicts/`, `Safe/**.tmp|.new` (`sync::utils::is_local_only`) |

Nghĩa là `assets/`, `Files/`, `Syn/`, `Timeline/`, `Safe/`, `Feeds/state/` *được* sync nhưng không thành node.

## 3. Ngoài vault

`app_data_dir()` của Tauri (macOS: `~/Library/Application Support/com.synabit.app`).

| File | Nội dung |
| --- | --- |
| `vault_cache.db` (+`-wal`, `-shm`) | Chỉ mục và trạng thái sync (§5.1–5.3). |
| `state.db` | Trạng thái của thiết bị, gắn vào cùng connection là schema `state` (§5.4). |
| `timeline.db` | Dẫn xuất của Timeline và ledger; lỗi thì chạy trong bộ nhớ. |
| `settings.json` | Store của front end (`@tauri-apps/plugin-store`): `vaultPath`, cài đặt UI, server sync. |
| `board-history/<hash16 vault>/<hash16 path>/<ms>.json` | Lịch sử phiên bản bảng trắng (§6.2). |
| `feed_images/` | Cache ảnh bài feed. |
| `telegram/inbox/` | File tải từ Telegram chờ xếp. |
| `pending-captures/*.json` | Capture từ share sheet Android `{text, source, received_at}`, app nhập rồi xoá. |
| `machine/` | Phòng của Syn trên macOS (journal JSONL, rehearsal). |
| `safe-cli.sock`, `ssh-agent.sock` | Socket Unix của Safe. |
| `synabit_secrets.json`, `<tên>.secret` | Chỉ iOS (§10.5). |

`app_local_data_dir()/syn-browser-session` là cookie của browsing pane; `app_cache_dir()` chứa vùng tạm của
Utilities và file xuất tạm; `app_log_dir()/Synabit.log` là log.

## 4. Node

### 4.1 `id` và `stable_id`

`NodeMetadata` (`src-tauri/src/models/node.rs`):

| Trường | Ý nghĩa |
| --- | --- |
| `id` | Đường dẫn tương đối trong vault (`Notes/abc.md`). Với node `file`: `Files/<hash>.md`. |
| `node_type` | Từ `type:` trong frontmatter hoặc `type` của JSON. |
| `title` | Từ frontmatter/JSON, nếu không thì tên file. |
| `content` | Thân Markdown, hoặc chuỗi JSON. |
| `properties` | Frontmatter đã parse (Markdown) hoặc `metadata` (JSON). |
| `created_at`, `updated_at` | Chuỗi RFC 3339 có mili giây, UTC (`utils::timestamp::canonical`); lấy từ frontmatter, nếu không có thì từ thời gian của file. |
| `timestamp` | mtime của file, mili giây; quét chỉ đọc lại file khi nó khác. |

`id` đổi khi file đổi chỗ. Danh tính theo file đi là `stable_id()`: `properties.node_id` nếu có, nếu không thì
`id`. `node_id` là UUID do `sync::core::identity` ghi vào frontmatter (`node_id:`; `synabit_id:` cũ vẫn đọc) hoặc
vào `metadata.node_id` của JSON; JSON dạng mảng, đính kèm và loại lạ dùng đường dẫn làm id. File chép trùng
`node_id` của file khác được cấp id mới (`assign_fresh_node_id`). Cạnh đồ thị dùng `stable_id` ở cả hai đầu.

### 4.2 Node Markdown

```markdown
---
node_id: 3f0c…
title: "Họp với An"
type: "note"
created_at: "2026-11-20T08:12:03.120Z"
updated_at: "2026-11-21T02:00:00.000Z"
tags:
  - work
---

Nội dung, [[Wikilink]], [tiêu đề](synabit://note/Notes%2Fx.md), ![](assets/ab12….png) ^blk123
```

`markdown_with_frontmatter` luôn viết `title`, `type` trước, giữ các khoá khác, đặt `created_at` nếu thiếu và
`updated_at` mới. Ghi chỉ property (`content: None`) giữ nguyên thân trên đĩa (`existing_body`). `budget`, `spent`
phải là số.

### 4.3 Node JSON

`{ "title", "type", "metadata": { …, "node_id", "created_at", "updated_at" }, "content"? }`. `metadata` trở thành
`properties`. Bảng trắng có thêm `nodes`, `edges`, `viewport`, `tags` ở gốc.

### 4.4 Loại node

`NodeType::KNOWN`: `note, task, project, event, person, interaction, quickcap, whiteboard, file, finance_month,
finance_config, finance_debts, finance_recurring, pdf_highlight, pdf_drawing, filter, decision, moment, view,
syn_memory, syn_skill, syn_thread, syn_connector, syn_visual, schema, json, canvas`. Loại lạ (`type: taks`, hay loại
người dùng tự đặt) đi qua nguyên vẹn, chỉ bị log cảnh báo; app không bao giờ "sửa" nó. Union `NodeType` trong
`useNodeService.ts` phải là tập con của danh sách này (test `the_types_the_frontend_can_write_are_all_types_the_backend_knows`).
Các loại do Syn dùng có tiền tố `syn_` để chữ trơn (`memory`, `skill`) còn cho người dùng.

### 4.5 Trường thường gặp

| Loại | Trường |
| --- | --- |
| `task` | `status`, `priority`, `start_date`, `due_date`, `due_time`, `completed_at`, `reminders`, `recurrence`, `recurrence_end_at`, `parent_id`, `track_progress`, `is_transferred`, `transferred_to`, `source_link`, `tags`; dự án: `budget`, `spent` |
| `event` | `start_at`, `end_at`, `is_all_day`, `timezone`/`tzid`, `location`, `rrule`/`recurrence`, `recurrence_end_at`, `exceptions`, `series_id`, `reminders`, `relations` |
| `quickcap` | `tags`, `color`, `source` |
| `interaction` | `person_id`, `interaction_type`, `date`, `mood` |
| `moment` | `origin`, `happened`, `people`, `source {node, quote, block}` |
| mọi loại | `node_id`, `title`, `type`, `created_at`, `updated_at`, `tags` |

Luật thời gian và lặp chỉ nằm ở `src-tauri/src/calendar/` (hợp đồng `contracts/rrule.json`, `recurrence.json`).

### 4.6 Node `file`

File trong thư mục nguồn của Files app có danh tính là BLAKE3 nội dung (`file_index.rs`): file ≤ 2 GiB băm cả
file, lớn hơn băm hai đầu 1 MiB và kích thước (`tiered_key`). Id là `Files/<hash>.md`, cũng là nơi file sidecar sẽ
nằm *nếu* người dùng gắn gì vào nó; chưa gắn thì chỉ có hàng trong chỉ mục, không có file, không sync. Đổi tên trong
Finder, chép sang máy khác, hai bản giống nhau: cùng một node. Vị trí thật ở bảng `file_locations`.

### 4.7 Block và cạnh

- **Block:** đoạn có dấu `^<id>` cuối dòng (`create_block_reference` thêm dấu, `utils::node_parser::extract_blocks`
  đọc). Lưu ở `node_blocks(block_id, node_id, content)` để nhúng/tham chiếu.
- **Cạnh** (`utils/graph_parser.rs`, bảng `node_edges`): `wikilink` (`[[…]]`), `internal_link`
  (`synabit://…`, bảng trắng nhúng với `relation = 'embed'`, và link ở property như `assignee`), `person_link`,
  `about`, `attachment` (`![](assets/…)`, `<img src="assets/…">`). Tag không thành cạnh; nó nằm trong
  `properties.tags`. Đích được giải qua `NodeResolver` (theo tiêu đề hoặc đường dẫn), bỏ link tự trỏ về mình.

## 5. SQLite

### 5.1 `vault_cache.db`: chỉ mục

Tạo trong `db/schema.rs::init_with_conn` (WAL, `foreign_keys=ON`).

| Bảng | Cột chính | Ghi chú |
| --- | --- | --- |
| `nodes` | `id` PK, `node_type`, `title`, `content`, `properties` (JSON), `created_at`, `updated_at`, `timestamp`, `stable_id` | Chỉ mục `node_type`, `(node_type, updated_at)`, `timestamp`, `stable_id`, và `json_extract(properties,'$.path')` cho `file`. |
| `node_blocks` | `block_id`, `node_id`, `content` | |
| `node_edges` | `id`, `source_id`, `target_id`, `edge_type`, `relation`, `created_at`; UNIQUE `(source_id, target_id, edge_type)` | Hai đầu là `stable_id`. |
| `file_locations` | `abs_path` PK, `node_id`, `size`, `mtime_ms`, `seen_at` | Files app. |
| `file_stat_cache` | `abs_path`, `size`, `mtime_ms`, `content_hash` | Khỏi băm lại file không đổi (chờ 2 s cho mtime ổn định). |
| `file_text`, `file_text_state` | chữ trích theo trang; trạng thái trích | |
| `calendar_subscriptions` | `id`, `url`, `name`, `colour`, `enabled`, `remind`, `etag`, `last_modified`, `last_fetched_at`, `last_error`, `event_count` | Chỉ mục của `Calendar/subscriptions.json` + những gì server ICS trả lần cuối. |
| `calendar_subscription_events` | `(subscription_id, uid)` → `payload` | Cache, thay toàn bộ mỗi lần tải. |
| `feed_articles` | `id`, `feed_source_id`, `guid`, `title`, `url`, `content`, `summary`, `published_at`, `is_read`, `is_starred`, `is_read_later`, `tags`, `state_updated_at`; UNIQUE `(feed_source_id, guid)` | Bài đã tải. |
| `feed_fetch_log`, `feed_source_state` | lịch sử tải; ETag, lỗi, lần thử lại | |
| `kv_store` | `key`, `value` | Cờ migration, `device_peer_id`, `fts_schema_version`, … Khoá của thiết bị nằm ở `state.kv_store` (§5.4). |
| `sync_metrics` | `date`, byte gửi/nhận theo Wi-Fi/di động | |
| `search_index_rowids` | `item_id` → `fts_rowid` | |
| `files`, `remote_files`, `crdt_documents`, `crdt_updates`, `document_paths` | | Di sản: `files` chỉ để chuyển sang `nodes`; ba bảng CRDT không có tiền tố chỉ để `legacy_sync_migration` đọc; `remote_files` còn được đọc nhưng không còn gì ghi (Google Drive đã bỏ). |

### 5.2 FTS5

`search_index` (FTS5, `tokenize = 'unicode61 remove_diacritics 2'`): `item_id, item_type, title, tags, content,
properties, status UNINDEXED, date UNINDEXED, path UNINDEXED, norm`. `remove_diacritics 2` để `cong` tìm ra `công`;
cột `norm` chỉ chứa các từ có `đ` đã gấp thành `d` (`search_fold.rs`), đặt cuối để số thứ tự cột của `snippet` và
trọng số bm25 không đổi. Đổi schema thì tăng `FTS_SCHEMA_VERSION` (hiện `"7"`): bảng bị dựng lại và kv
`fts_needs_reindex = 1` khiến lần khởi động sau chạy `reindex_search()`.

`feed_articles_fts` (FTS5, external content `feed_articles`, cùng tokenizer) giữ khớp bằng trigger
`feed_articles_ai/ad/au`; phiên bản `FEEDS_FTS_SCHEMA_VERSION` (hiện `"3"`).

### 5.3 Bảng sync

Chạy bằng `run_sync_schema_migrations`, phiên bản ở `sync_schema_meta` (hiện 12, `LATEST_SYNC_SCHEMA_VERSION`).
Mọi bảng khoá theo `vault_id` (và `provider_id` nếu là trạng thái với server).

| Bảng | Giữ |
| --- | --- |
| `sync_vaults` | vault đã biết: `vault_id`, `canonical_root` |
| `sync_provider_state` | `cursor`, `ack_cursor`, `sync_state`, `incarnation_id`, `remote_vault_id`, `last_error` |
| `sync_crdt_documents`, `sync_crdt_updates` | snapshot Loro và các delta sau nó, theo `doc_id` = `node_id` |
| `sync_document_paths` | `doc_id` ↔ `rel_path` (UNIQUE); phát hiện đổi tên |
| `sync_document_baselines` | SHA-256 của file lúc sync lần cuối |
| `sync_stat_cache` | size/mtime/hash để khỏi băm lại |
| `sync_outbox` | entry chờ gửi: `operation_id`, `entry_kind`, `node_id`, `rel_path`, `source_hash`, `encrypted_payload`, `payload_hash`, `state`, `retry_count` |
| `sync_inbox`, `sync_inbox_pages`, `sync_inbox_page_entries` | entry đã nhận theo trang, `state`, `remote_seq` |
| `sync_pending_assets` | asset đang chờ tải chunk |
| `sync_legacy_backup_rows`, `sync_legacy_migration_state` | bản sao và quyết định khi chuyển bảng CRDT cũ sang bảng theo vault |
| `sync_bootstrap_sessions`, `sync_bootstrap_items` | có schema, chưa có code dùng |

Trạng thái outbox: `prepared → uploading_assets → ready → sent → acknowledged` hoặc `failed`. Hàng đã ack được giữ
(bỏ payload) để nhận ra thao tác của chính mình khi nó quay về.

### 5.4 `state.db`

`db/local_state.rs`, gắn vào connection của cache bằng `ATTACH … AS state`. Tên bảng không có tiền tố tìm ở `main`
trước rồi tới `state`, nên SQL cũ vẫn chạy.

| Bảng | Giữ |
| --- | --- |
| `state.kv_store` | khoá trong `DEVICE_KEYS` (`device_id`, `vault_path`, `p2p_server_addr`, `p2p_server_id_hex`) và tiền tố `telegram:`, `capture:` (`is_device_key`) |
| `state.reminder_deliveries` | `delivery_key` → `delivered_at`: nhắc việc đã báo |
| `state.file_sources` | thư mục ngoài vault Files app theo dõi (đường dẫn tuyệt đối của máy này) |
| `state.result_sets`, `state.result_rows` | bảng kết quả Syn lấy về trong một hội thoại; cache có hạn, không sync (`syn/resultset.rs`) |

`device_peer_id` (peer id của Loro) cố ý *không* ở đây: nó phải sống chết cùng log CRDT trong cache, nếu không
thiết bị sẽ phát lại id thao tác mà máy khác đã thấy.

### 5.5 `timeline.db`

Toàn bộ là dẫn xuất (`events`, `event_links`, `node_sources`, `month_files`, `extract_runs`, `extract_drops`,
`media_surrogates`, `ledger_stat`, `ledger_tip`). Xem [`features/timeline.md`](features/timeline.md).

### 5.6 Migration và phục hồi

- Bảng chỉ mục dùng `CREATE TABLE IF NOT EXISTS` + `ALTER TABLE ADD COLUMN` khi thiếu cột, và cờ chạy-một-lần trong
  `kv_store` (`legacy_tables_cleaned`, `edges_use_stable_ids`, `timestamps_normalized_v1`, …). Bảng sync dùng
  phiên bản số trong `sync_schema_meta`.
- Migration dữ liệu trong vault (QuickCap, Finance, ngày của daily note, People) chạy qua `commands/migration.rs`,
  `commands/people.rs::migrate_people_storage`, viết lại tại chỗ một cách tất định, cờ đã chạy ở
  `get_migration_flag`/`set_migration_flag`.
- Mở DB: `PRAGMA quick_check`; hỏng thì đổi tên DB và WAL/SHM sang `.corrupt-<giây>` rồi tạo mới
  (`set_aside_damaged_db`). `state.db` cũng vậy. Không tạo được thì hộp thoại và thoát (`fail_startup_on_database`).

## 6. Lịch sử phiên bản

### 6.1 Note Markdown

Mỗi lần lưu, `crdt_apply_safe` biến văn bản mới thành thao tác ký tự trên tài liệu Loro của note và nối vào
`sync_crdt_updates`; `compact_all_crdt` gộp vào `sync_crdt_documents` khi log dài (hơn 20 delta hoặc 256 KiB).
Snapshot Loro mang theo lịch sử, nên nén không làm mất phiên bản. Sửa từ ngoài app cũng vào log qua
`bridge_external_edits` khi quét.

`commands/versions.rs`: một phiên bản là một *change* của Loro, tức một loạt sửa liên tục của một thiết bị, gộp
trong `VERSION_MERGE_INTERVAL_MS` (5 phút). `NodeVersion { id: "peer:counter", timestamp (ms), size, delta,
is_current, is_local }`, sắp theo Lamport. `list_node_versions`, `read_node_version`, `diff_node_version`,
`restore_node_version`. Khôi phục ghi văn bản cũ thành một sửa *mới* dưới restore peer của thiết bị
(`db::crdt::restore_peer_of`), không bao giờ tua log, vì thiết bị khác đã có thao tác dựa trên log đó.

Lịch sử theo thiết bị và theo sync: thiết bị nhận lịch sử của nhau qua snapshot. Xoá `vault_cache.db` là mất lịch
sử trên máy đó.

### 6.2 JSON và bảng trắng

JSON (trừ Finance) được lưu bằng `sync_crdt_snapshot_replace`: mỗi lần ghi thay cả snapshot, nên không có lịch sử
CRDT. Bảng trắng có lịch sử riêng: `commands/whiteboards.rs::keep_before_write` chụp file trước khi ghi vào
`board-history/` (một bản cho mỗi lần ngồi 10 phút, giữ 60 bản; `list_board_versions`, `read_board_version`). Gộp
sync cũng chụp trước khi ghi.

## 7. Trash và Undo

- **Undo:** front end giữ lệnh xoá trong cửa sổ Undo (`useUndoableAction`, `UndoToast`); chưa có gì chạm đĩa cho
  tới khi cửa sổ đóng. App thoát giữa chừng thì không xoá. Cài đặt "Ask before deleting" (`confirmDelete`, mặc định
  tắt) là câu hỏi duy nhất đứng trước. `src/__tests__/deletes.spec.ts` liệt kê mọi chỗ gọi xoá và buộc mỗi chỗ thuộc
  một loại: thường (Undo + Trash), luôn hỏi (xoá không lấy lại được hoặc lan rộng: một tag khắp vault, đổ Trash),
  hoặc không phải xoá.
- **Trash:** `trash_node_file` → `commands/trash.rs::apply_trash` đổi tên file vào `.trash/<đường dẫn gốc>` (cùng
  filesystem nên nguyên tử; tên trùng thêm ` (n)`), đặt mtime = lúc xoá (`stamp_deleted_now`), xoá hàng, cạnh, mục
  FTS. Scanner bỏ qua dot-folder nên file tự rời chỉ mục. Bảng trắng (`delete_whiteboard`), file của Files app
  (`trash_asset`, vào `.trash/files/`) và hội thoại Syn (`trash_conversation`, kèm các lần chạy) đi cùng đường.
  Sau khi đã chuyển, Undo gọi `restore_from_trash` (`useTrashUndo.ts`, `offerTrashUndo`).
- **Khôi phục:** `restore_from_trash` đưa file về chỗ cũ dưới danh tính cũ. Nếu sync đã mang tài liệu đó trở lại
  dưới cùng `node_id` (máy khác giữ một sửa đổi), bản trong Trash về thành tài liệu mới.
- **Xoá từ máy khác** cũng vào `.trash/`, và chỉ khi file khớp baseline; có sửa cục bộ chưa gửi thì giữ file
  (`apply_delete_payload`). File Safe không bao giờ bị xoá bởi sync.
- **Dọn:** `App.vue` gọi `purge_trash(maxAgeDays: 30)` khi mở vault; "Delete forever" trong `TrashPanel.vue` là
  `delete_trash_entry`.
- **`delete_node_file`** (unlink thật) chỉ dùng cho file app tự viết rồi tự dọn (`useNodeService.deleteNode`).

## 8. Bản sao giữ lại (kept copies)

Khi sync không gộp được, nó giữ bản của thiết bị này cạnh bản gốc: `<tên> (conflict <short>).<ext>`
(`sync::core::asset::conflict_path`; bảng trắng: `<stem> (conflict <short>).whiteboard.json`). Xảy ra với asset
nhị phân hai bên cùng sửa, tài liệu có hai lịch sử không chung gốc (`core/adopt.rs`: vault được chép, cache bị xoá),
và bảng trắng. Note Markdown có lịch sử chung thì được gộp ký tự, không sinh bản sao. `SyncResult.conflicts` liệt kê
`{rel_path, kept_as}`; `commands/kept_copies.rs::describe_kept_copies` nhóm theo file gốc và so từng bản (`None`,
`Properties`, `Text`, `OnlyCopy`); chỉ bản giống hệt được đề nghị bỏ (`trash_identical_kept_copies`, kiểm lại ngay
lúc bỏ, đưa vào Trash).

## 9. Vault archive

`vault_archive.rs`: `write_vault_zip` ghi mọi file dưới vault (bỏ symlink, thư mục rỗng), sắp xếp để cùng vault ra
cùng archive, *gồm* `.synabit/` để vault khôi phục giữ `vaultId`. Mở lại chỉ vào vault không có tài liệu nào
(`.synabit/` được miễn); entry có đường dẫn không an toàn bị từ chối và liệt kê trong `RestoreSummary.rejected`;
entry lớn hơn `MAX_ASSET_BYTES` (100 MiB) bị từ chối. Command `export_vault_archive`, `import_vault_archive`
(`commands/vault.rs`); trên Android ghi/đọc qua file descriptor ở chỗ người dùng chọn, vì gỡ app là mất vault.

## 10. Sync

Phần chạy ở [`architecture.md` §9](architecture.md#9-sync).

### 10.1 Định danh

| Cái | Giá trị |
| --- | --- |
| Vault | `vaultId` trong `.synabit/vault.json`; đăng ký vào `sync_vaults` khi nạp (`load_or_register_vault_identity`) |
| Tài liệu | `node_id` (§4.1); Loro `doc_id` = `node_id` |
| Thiết bị | kv `device_id` (UUID, `state.db`), gửi lên server dạng chuỗi |
| Peer CRDT | kv `device_peer_id` (u64 ngẫu nhiên, trong cache) |
| Trên server | `vault_hash = blake3(key)`, `doc_hash = blake3(rel_path)` |

### 10.2 Tài liệu Loro

Một tài liệu cho mỗi file văn bản (`loro 0.16`):

- **Markdown:** `LoroText "content"` cho thân; `LoroMap "frontmatter"`, mỗi khoá giữ giá trị JSON-encoded (sửa đồng
  thời một khoá: một giá trị thắng nguyên vẹn), `__key_order__` giữ thứ tự khoá (`node_document.rs`).
- **Finance:** `_fin_head`, `_fin_meta`, `_fin_rows` (một dòng mỗi giao dịch theo id) để hai máy thêm giao dịch
  cùng tháng không đè nhau (`finance_document.rs`).
- **JSON khác:** nội dung nguyên văn; khi nhận, last-writer-wins theo `metadata.updated_at`
  (`apply::pull_json_impl`). Ngoại lệ gộp từng mục (`core/merge.rs::is_merged`): `Syn/routines.json`,
  `Syn/proposals.json`, `Syn/declined.json`, `Whiteboards/Libraries/*.boardlib.json`, `Feeds/highlights.json`,
  `Calendar/subscriptions.json` (tombstone `removed_at`/`removed`); bảng trắng gộp theo từng phần tử với dấu
  `updated` và tombstone `metadata.deleted` (`core/board_merge.rs`).

### 10.3 Entry và payload

Mỗi entry trong mailbox là một file: `SyncOperation { operation_id [16], doc_hash [32], entry_kind, node_id,
rel_path, encrypted_payload, payload_hash [32], timestamp, asset_chunks }`. `entry_kind`: `Upsert`, `Delete`,
`AssetReference`. Upsert mang `DocSyncPayload { node_id, rel_path, snapshot, is_json }` (snapshot Loro đầy đủ),
postcard → `SyncPayload::Upsert` → `encode_sync_payload_v5`; `payload_hash = blake3(ciphertext)`. Delete mang
`DeletePayload { node_id, rel_path }`.

### 10.4 Mã hoá

`sync/core/crypto.rs`. XChaCha20-Poly1305 với khoá vault 32 byte.

| Định dạng | Dạng |
| --- | --- |
| `0x05` (hiện dùng) | `[05][cờ: lz4][nonce 24][ciphertext]` |
| `0x03`, `0x04` | chỉ giải mã (`0x04` dùng khoá theo epoch `derive_key("synabit-e2ee-epoch-{n}")`) |
| v1, v2 (mật khẩu + Argon2id) | chỉ giải mã, để chuyển đổi |
| `0x06` | chunk asset |

Khoá: `generate_key` lấy 16 byte ngẫu nhiên + 16 byte đầu của blake3 của chúng (độ mạnh 128 bit, code ghi rõ). 12 từ
BIP39 là 16 byte đầu (`key_to_mnemonic`, `mnemonic_to_key`). Từ khoá dẫn ra: `mailbox_token =
derive_key("synabit-mailbox-v1", key)`; id chunk = keyed hash nội dung với `derive_key("synabit-asset-chunk-id-v1")`;
nonce chunk dẫn từ nội dung, nên mã hoá chunk tất định và chunk trùng được khử trùng.

Thu hồi thiết bị (`RevokeDevice`) chỉ khiến server từ chối thiết bị đó; khoá không đổi, và thiết bị bị thu hồi vẫn
giữ khoá.

### 10.5 Lưu khoá

`secrets.rs::SecretManager`: mọi secret là một blob JSON `AppSecrets` (khoá vault ở `e2ee_key`, base64), ghi dưới
khoá `SECRETS_WRITE`.

| Nền tảng | Nơi |
| --- | --- |
| Desktop | crate `keyring`: service `synabit`, account `secrets`; secret có tên khác ở `Entry::new("synabit", name)` |
| Android | JNI → `SecureStore.java` (EncryptedSharedPreferences, MasterKey AES256-GCM), khoá `app_secrets` |
| iOS | file JSON thường `synabit_secrets.json` trong app data (không phải Keychain) |

### 10.6 Mailbox server

`sync-server/src/db.rs`, SQLite `data/mailbox.db`:

| Bảng | Giữ |
| --- | --- |
| `vaults` | `vault_hash`, token, hạn mức (mặc định 1 GiB), incarnation |
| `mailbox` | `seq`, `doc_hash`, `operation_id`, `entry_kind`, `source_device`, `blob_path`, `payload_hash` |
| `mailbox_chunks` | entry → chunk |
| `devices` | cursor `last_seq`, `status` (`revoked`) |
| `assets` | chunk đã mã hoá |
| `vault_sequences`, `trash_meta` | bộ đếm seq; trash meta (chưa có client dùng) |

Blob ở `data/blobs/{vault}_{doc}_{payloadhash}.blob` và `{vault}_asset_{hash}.blob`.

### 10.7 Server thấy gì

Không đọc được nội dung, tên file hay frontmatter. Thấy: `vault_hash`, `doc_hash` (blake3 không khoá của đường dẫn),
`entry_kind`, `operation_id`, kích thước, thời điểm, chuỗi `device_id`, danh sách id chunk của mỗi asset.

## 11. Đính kèm

- Lưu ở `assets/` với tên là 32 ký tự hex đầu của BLAKE3 nội dung + đuôi chuẩn hoá (`utils/asset_naming.rs::
  content_name`), nên dán cùng ảnh năm lần chỉ có một file và chỉ sync một lần. File cũ tên UUID giữ nguyên tên.
- Note tham chiếu bằng đường dẫn tương đối (`![](assets/…)`); đổi tên một file trong `assets/` bị từ chối khi có
  note đang dùng nó (`files::update_file_metadata`, `is_vault_asset` + `nodes_linking_to`), vì sẽ làm gãy link. Cạnh `attachment` trả lời "note nào dùng ảnh này".
- Ảnh thu nhỏ ở `assets/.thumbs/` (dot-folder: không sync, dựng lại được).
- Sync: chunk 1 MiB đã mã hoá, tối đa 100 MiB một file (`core/asset.rs`), tải lên trước entry `AssetReference`, tải
  về trước khi áp entry.

## 12. Chưa làm

- Bootstrap phía client (server trả `BootstrapRequired` thì client chỉ báo lỗi); bảng `sync_bootstrap_*` chờ nó.
- Xoay khoá thật khi thu hồi thiết bị (`RotateToken` có ở server, client chưa gửi).
- Lịch sử phiên bản cho JSON ngoài bảng trắng.
