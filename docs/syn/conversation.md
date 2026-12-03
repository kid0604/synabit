# Syn: giao diện hội thoại

Phần giao diện của Syn: các bề mặt hỏi, cách câu trả lời được hiển thị, các nút giữ lại, các thẻ engine dựng, trình
duyệt và pane, và các đường đưa file cho Syn. Lõi (vòng chạy, an toàn, dữ liệu) ở [`overview.md`](overview.md); số
`§n` của tài liệu đó viết là `overview §n`. Hình tương tác ở [`visuals.md`](visuals.md), thẻ trên điện thoại ở
[`telegram.md`](telegram.md).

Front end: `src/mini-apps/messages/` (`MessagesApp.vue`, `ChatPanel.vue`, `MessageBubble.vue`, các thẻ trong
`components/`, các composable `useSyn*` trong `composables/`), `src/shared/syn/`, `src/shared/components/SynVisual.vue`.

---

## 1. Bề mặt

- **Messages** (`MessagesApp.vue`, `ChatPanel.vue`, `ChatSidebar.vue`): hội thoại; thanh bên có trang Syn
  (`SynHub.vue`), "Việc của Syn" (`ActivityPanel.vue`: đang chờ bạn, đang làm, xong hôm nay, từ `useSynActivity`).
- **AskBar** (`src/shared/syn/AskBar.vue`, Cmd+J): hỏi nhanh từ mọi app, dùng chung `useSynChat` và các thẻ; renderer
  đơn giản hơn (marked + DOMPurify, không mermaid, toán, trích dẫn), không đính kèm, không lái giữa chừng.
- **QuickEntry** (`src/QuickEntry.vue`, `src/shared/syn/quickAsk.ts`): Tab đổi chế độ, `ask_syn_from_quick_entry`, mở
  AskBar.
- **Bôi đen rồi hỏi** (`SelectionAskSyn.vue`, `selectionAsk.ts`); `src/shared/syn/focus.ts` gửi `Focus` kèm câu hỏi.

## 2. Hiển thị câu trả lời

`MessageBubble.vue`: `messageMarked` (`messageMarkdown.ts`, GFM, highlight.js cho một danh sách ngôn ngữ cố định) rồi
DOMPurify với `FORBID_TAGS`/`FORBID_ATTR` của `src/shared/syn/modelHtml.ts` (không `style`, form, input, button, select;
không thuộc tính `style`, `action`, `formaction`). Luật: **model mô tả nội dung, không mô tả hành vi**. Nút là của app,
quyết định theo khối đó là gì, dựng sau khi sanitize; không gì trong câu trả lời xin được một nút. Vì output của model
có thể được viết sau khi đọc trang của người lạ, một trang không được khiến Syn vẽ ra nút.

| Khối | Cách hiện |
| --- | --- |
| ` ```mermaid ` | `<pre class="mermaid">`, vẽ khi cuộn tới (`renderDiagram`, `src/shared/mermaid.ts`: một cấu hình, một hàng đợi, một observer cho cả app, theo theme app); bấm mở `DiagramViewer.vue` |
| Toán `$…$`, `$$…$$`, `\(…\)`, `\[…\]` | `markdownMath.ts`: TeX chờ trong thuộc tính `data-tex`, KaTeX chạy sau sanitize, cả khi đang stream; không chữ số ngay sau dấu đóng (để `$5 and $10` là chữ) |
| `[[Tiêu đề]]` | `a.wikilink`, mở qua `get_nexus_item` rồi `search_nexus` |
| `[n]` | `citations.ts` `linkCitations`: chỉ khi mọi số có nguồn, không trong code hay link |
| Nguồn | chip `message.sources` cuối bong bóng |
| Căn cứ | `FootingMark.vue` (chỉ `Guessing` có màu) |
| Cách tính | `HowWorkedOut.vue` (`declared.ts`) từ log `crunch`/bảng |
| Hình | `show_visual` → `SynVisual.vue` ([`visuals.md`](visuals.md)) |
| Bảng trắng run đã vẽ | `BoardPicture.vue` (`boardsTouchedBy`, tối đa 2) |
| Log tool | tên tool thành lời (`toolLabel`); tên thô, JSON, token chỉ ở chế độ nhà phát triển; `machine_run` và `delegate_out` mở được xem lệnh, output, goal |
| Plan | `PlanList.vue` + nút duyệt |

Cột rộng `max-w-5xl`, prose giữ `76ch`, bảng tự cuộn ngang.

## 3. Giữ lại

- Sơ đồ mermaid: "Lưu thành note" (`keepAsNote.ts`: tên lấy từ tiêu đề sơ đồ → heading trên nó → câu hỏi, thân là đúng sơ
  đồ, vào `Notes/`; nút thành "mở ra", quên khi note bị xoá) và "Tự sắp xếp" (`keepAsBoard.ts`: `boardFromSvg` →
  `create_whiteboard`, mở `BoardPane.vue` cạnh chat).
- Hình: giữ thành note, tải về (`syn_visual_export`).
- `KeepAsLens.vue`: giữ truy vấn `query_nodes` của run thành node `lens`.
- Chưa có nút giữ một result set thành Rich Table.

## 4. Thẻ

Khung chung `src/shared/syn/SynCard.vue` (giọng `ask`, `change`, `send`, `choose`). Mỗi thẻ đọc lại được từ đĩa sau khi
khởi động lại (`syn_waiting*`), theo hội thoại.

| Thẻ | Sự kiện / trả lời | Bề mặt |
| --- | --- | --- |
| `ConsentCard` (`useSynConsent`) | `syn-consent-needed`, `syn_answer_consent`; cửa → `syn_pick_door`; lệnh → `syn_confirm_command`; gói là một ConsentCard với danh sách từ `packages::detail` | Messages, AskBar, Telegram |
| `ChoiceCard` | `syn-choice-needed`, `syn_answer_choice` | Messages, AskBar, Telegram |
| `WritePlanCard` | `syn-writes-needed`, `syn_answer_writes` | Messages, AskBar, Telegram |
| `HeldChangesCard` | `syn-changes-needed`, `syn_answer_changes` | Messages, AskBar, Telegram |
| `RehearsalCard` | `syn-rehearsal-needed`, `syn_apply_rehearsal`, `syn_decline_rehearsal` | Messages, AskBar |
| `SkillProposalCard`, `RoutineProposalCard` | overview §9.4 | Messages, AskBar |
| `ConnectorProposalCard` → `ConnectCard` | `syn-connector-needed`, `syn_answer_connector` | Messages, AskBar, Telegram (cần gõ thì về app) |
| `SynSetupCard` | overview §14 | Messages |

Thẻ xin phép không hiện "Luôn cho phép" khi nó sẽ không được tôn trọng.

## 5. Trong lúc chạy

`useSynChat` nghe `syn-stream-token`, `syn-tool-call`, `syn-tempo`, `syn-plan`, `syn-progress`; `RunProgress.vue` có vùng
`aria-live`. Dừng: nút vuông hoặc Escape trong panel (`syn_stop_generation`); "Việc của Syn" và Inspector dùng
`syn_cancel_run`. Lái giữa chừng, Làm tiếp, Plan: overview §3.5.

## 6. Trình duyệt và pane

`browser.rs` + `pane.rs`, front end `src/shared/syn/pane.ts` và thanh pane trong `src/App.vue`.

- Pane là webview con (`syn-browser`) gắn vào cửa sổ chính bằng `add_child` (Tauri `unstable`, chỉ desktop), đặt bằng
  `set_bounds`. Webview của app không di chuyển được trên macOS, nên app tự vẽ hẹp lại bằng CSS (`.syn-pane-open`,
  `--syn-pane`). Thanh 36 px (`BAR`) phía trên pane: lùi, tới, ô địa chỉ gõ được, đóng. `keep_arranged` đặt lại khi cửa
  sổ đổi cỡ; `syn_pane_room { chrome }` gửi bề rộng rail + sidebar để sàn của app là `APP_KEEPS + chrome`, thu lại khi
  cửa sổ không đủ chỗ.
- Jar riêng (`browser::JAR`, `syn-browser-session` trong local data); `on_navigation` → `may_go_to` (tra tên trước khi đi,
  chặn nếu bất kỳ địa chỉ nào là nội bộ, tra quá 1,5 giây thì chặn); tải file bị từ chối; `window.open` bị từ chối; không
  extension. `may_call` của `app_shell/gate.rs` khoá theo nhãn webview: trang chỉ gọi được `syn_browser_content`.
- Trang đang mở là trạng thái sống: `pane::showing()` đọc `Webview::url()` và tiêu đề, đi vào `Focus`; `browse` tới đúng
  địa chỉ đó thì đọc màn hình (`read_showing`), không tải lại. Tên miền gọi trần được nâng thành địa chỉ
  (`address_of`, có danh sách từ chối như `.md`, `.rs`, `.sh`). Trang được hỏi bằng địa chỉ trả về 20 link đầu theo thứ
  tự trang.
- `SETTLE_MS` là trần chờ sau `on_page_load`, không phải khoản phí cố định. Android không có pane: script đọc không tiêm
  được vào trang ngoài, nhánh `#[cfg(mobile)]` nói thẳng, `web::fetch` vẫn chạy.
- Focus: Syn mở pane giữa run thì không lấy focus khỏi ô người đang gõ (test
  `a_run_is_visible_without_taking_the_keyboard`); bấm vào trang thì trang nhận focus; đóng pane thì trả focus cho app.
  Con trỏ không thành bàn tay khi chỉ rê chuột vì webview app phủ cả cửa sổ và trả lời con trỏ ở mọi pixel.

## 7. File đưa cho Syn

Hiện có:

- **Ảnh trong chat** (`ChatPanel.vue`): chọn (`handleAttachImage`, png/jpg/jpeg/gif/webp), kéo thả (`handleDrop`, chỉ
  `image/*`), dán; tối đa `MAX_IMAGES` (4); gửi trong `images` của `syn_send_message`, giữ base64 trong file hội thoại
  (`SynMessage.images`). File không phải ảnh bị bỏ qua.
- **File trong vault**: `search_files`, `read_file_text`, `read_spreadsheet`, `write_spreadsheet` (nhóm `Files`),
  `stage_transactions` cho sao kê.
- **Trên macOS**: `machine_take` đưa mục vault vào phòng, `machine_door` cho phòng đọc một thư mục, `machine_find` tìm
  file theo tên, `run_utility`.
- **Telegram**: tệp đến thành dòng `[attachment <id>: …]`, `capture` giữ chúng vào note ([`telegram.md`](telegram.md)).

Không có: handle file `f1`, bảng `attachments`, lệnh `syn_attach*`, `look_at_file`, `run_python`/Pyodide. Trên macOS phòng
kín thay vai trò `run_python` của thiết kế cũ.
