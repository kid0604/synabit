# Tài liệu Synabit

Tài liệu trong thư mục này mô tả chương trình **như mã đang có**. Chỗ nào tài liệu và mã lệch nhau thì mã đúng, và
tài liệu phải được sửa theo trong cùng thay đổi đó.

## 1. Bắt đầu từ đâu

| Muốn biết | Đọc |
| --- | --- |
| App gồm những phần nào, chạy ra sao, gọi nhau thế nào | [`architecture.md`](architecture.md) |
| Vault trên đĩa, node, SQLite, lịch sử, Trash, sync | [`data-model.md`](data-model.md) |
| Ngôn ngữ truy vấn (Nexus, khối truy vấn trong note, Things, `crunch`) | [`query-grammar.md`](query-grammar.md) |
| Syn | [`syn/overview.md`](syn/overview.md) |

## 2. Mục lục

**Toàn app**

- [`architecture.md`](architecture.md): Tauri shell và cửa sổ, bản đồ module Rust, front end và 14 mini-app, IPC,
  watcher và chỉ mục, sync, contract, test, CI, khác biệt giữa các nền tảng.
- [`data-model.md`](data-model.md): thư mục vault, node (`id`/`stable_id`, Markdown/JSON), các bảng SQLite, lịch sử
  phiên bản, Trash và Undo, sync (Loro, mã hoá, khoá, mailbox).
- [`query-grammar.md`](query-grammar.md): nguồn, bộ lọc, ống dẫn, từ chối, chip.

**Tính năng** (`features/`)

- [`timeline.md`](features/timeline.md): khoảnh khắc, bộ đọc đề xuất, sổ chứng cứ, những gì Syn thấy về thời gian.
- [`nexus.md`](features/nexus.md): tìm kiếm, đồ thị, thấu kính, hình dạng hiển thị.
- [`rich-table.md`](features/rich-table.md): định dạng trên đĩa, kiểu cột, công thức, view, biểu đồ.
- [`safe.md`](features/safe.md): trình quản lý secret, mật mã, định dạng file, cách Syn dùng secret mà không thấy nó.
- [`utilities.md`](features/utilities.md): các công cụ xử lý file và engine của từng cái.
- [`whiteboard-layout.md`](features/whiteboard-layout.md): bảng trắng Syn vẽ được xếp và nối đường thế nào (Rust, ELK, MSAGL).

**Syn** (`syn/`)

- [`overview.md`](syn/overview.md): vòng chạy, provider, tool, mô hình an toàn, trí nhớ, kỹ năng, routine, phòng trên
  máy, dữ liệu trên đĩa.
- [`conversation.md`](syn/conversation.md): khung hội thoại, các nút giữ lại, thẻ duyệt, pane trình duyệt.
- [`connectors.md`](syn/connectors.md): bản khai connector, MCP, SSH, mirror, staging.
- [`telegram.md`](syn/telegram.md): Syn qua Telegram.
- [`visuals.md`](syn/visuals.md): hình tương tác trong câu trả lời, khung `synvisual`.
- [`eval.md`](syn/eval.md): bộ eval, cách chạy (chỉ trên `gpt-6-luna`), ngưỡng.

**Vận hành** (`ops/`)

- [`android-release.md`](ops/android-release.md): build, ký, CI, Play Console, phát hành desktop qua tag.
- [`performance.md`](ops/performance.md): các probe đo hiệu năng và số đo gần nhất.

**Thiết kế chưa làm xong** (ở gốc `docs/`, có ngày trong tên)

- `syn-at-the-machine-2026-11-01.md` và `syn-at-the-machine-plan-2026-11-01.md`: phòng kín cho Syn. Đã duyệt,
  đang làm. Phần đã có mã được mô tả ở [`syn/overview.md` §11](syn/overview.md).
- `printable-documents-2026-11-23.md`: văn bản in được (Typst, `.docx`). Chưa có mã.

## 3. Quy ước

- **Tài liệu sống không có ngày trong tên.** Chúng mô tả hiện trạng: module, kiểu dữ liệu, định dạng file, bất biến,
  và lý do của những quyết định còn giữ. Không ghi tiến độ, dự đoán hay điểm số.
- **Bản thiết kế cho việc chưa làm** đặt ở gốc `docs/`, tên `<chủ-đề>-YYYY-MM-DD.md`. Khi đã làm xong, phần còn đúng
  được gộp vào tài liệu sống, và bản thiết kế bị xoá.
- **Mục được đánh số** (`§n`) để comment trong mã trích dẫn được. Đổi số mục thì sửa luôn các chỗ trích dẫn:
  `grep -rn "docs/<file>" src src-tauri/src e2e`.
- **Mỗi tài liệu có mục "Chưa làm" ở cuối**, mỗi việc còn định làm một dòng.
- Tiếng Việt; tên định danh, đường dẫn và lệnh để nguyên tiếng Anh, trong backtick.

## 4. Tài liệu cũ đi đâu

Các bản thiết kế, kế hoạch và rà soát có ngày (2026-08 → 2026-11) đã được đối chiếu với mã ngày 2026-11-29. Phần còn
đúng được gộp vào tài liệu sống, phần còn lại bị xoá. Bản gốc vẫn nằm trong git:
`git show 75e4989b:docs/<tên-cũ>.md`. Ba ADR xoá từ trước nằm ở `git show 06113e49^:docs/<tên-cũ>.md`.

| Tài liệu cũ | Giờ ở |
| --- | --- |
| `timeline-2026-09-17`, `timeline-extract-v3-2026-09-22`, `eval-timeline-questions-2026-09-15` | `features/timeline.md` |
| `query-grammar-2026-09-20` | `query-grammar.md` |
| `nexus-lenses-2026-09-19` | `features/nexus.md` |
| `rich-table-2026-10-05` | `features/rich-table.md` |
| `safe-2026-09-28` | `features/safe.md` |
| `utilities-2026-11-11` | `features/utilities.md` |
| `whiteboard-layout-elk-2026-11-13` | `features/whiteboard-layout.md` |
| `syn-design-2026-10-12`, `syn-self-building-2026-10-25` | `syn/overview.md` |
| `syn-the-conversation-2026-09-10`, `syn-the-pane-2026-09-08` | `syn/conversation.md` |
| `syn-connectors-2026-10-08`, `syn-connectors-simple-2026-10-12` | `syn/connectors.md` |
| `syn-over-telegram-2026-09-13` | `syn/telegram.md` |
| `syn-visuals-plan-2026-10-26`, `syn-visuals-quality-plan-2026-10-28` | `syn/visuals.md`, `syn/eval.md` |
| `eval-agent-2026-10-01` | `syn/eval.md` |
| `android-release-runbook.html` | `ops/android-release.md` |
| `files-performance-baseline-2026-08-26` | `ops/performance.md` (đo lại 2026-11-29) |
| `nexus-overhaul-2026-09-21`, `syn-connectors-plan-2026-10-10`, `eval-timeline-extract-2026-09-15`, `utilities-ui-mockup-2026-11-11.html` | Xoá: kế hoạch đã làm xong hoặc mã đã đi hướng khác; phần còn đúng nằm trong các tài liệu trên |
| `syn-agent-review-2026-09-05`, `syn-agent-review-2026-09-26`, `syn-review-2026-10-13`, `synabit-os-review-2026-10-14`, `android-google-play-readiness-reaudit-2026-08-27` | Xoá: bản rà soát tại một thời điểm |
| `syn-from-assistant-to-colleague-2026-09-06`, `syn-long-work-2026-10-09`, `syn-files-2026-10-30` | Xoá: phần đã xây có trong `syn/overview.md`; phần chưa xây (Pyodide `run_python`, hồ sơ việc dài) không có mã |
