# Syn qua Telegram

Một bot Telegram là một *surface* nữa của cùng một Syn, cạnh cửa sổ chat, thanh hỏi và pane. Mọi tin tới cuối cùng
đi vào `commands::syn::send_message_inner` với `Surface::Telegram` — cùng đường với câu hỏi gõ trong app: cùng prompt,
cùng giới hạn, cùng gate. Phần riêng của Telegram chỉ là nhận tin, ghép đôi, hàng đợi, hiển thị và thẻ có nút. Mô
hình chung về gate, consent và taint ở [`overview.md`](overview.md); connector ở [`connectors.md`](connectors.md).

---

## 1. Hình dạng

```
Telegram Bot API
   │  getUpdates (long poll 50 s)
   ▼
service::poll ──► gate::classify ──┬─ Ignore            người lạ, bot khác, sticker, update rỗng
  (supervisor,                     ├─ Leave             nhóm/kênh → leaveChat
   desktop only)                   ├─ Pair              /start <mã> từ tài khoản chưa ghép
                                   ├─ Command           /new /stop /last /status /help /unpair
                                   ├─ Answer            nút bấm trên thẻ của bot
                                   └─ ToSyn(Entry) ──► inbox (state.kv_store) ──► 👀
                                                          │
                                           service::drain (task riêng)
                                                          │  gộp tin, đợi album, tải tệp
                                                          ▼
                                   send_message_inner(Surface::Telegram)
                                                          │
                                           deliver: render::to_html → sendMessage / thẻ / 👍
```

| File | Việc |
| --- | --- |
| `src-tauri/src/syn/telegram/mod.rs` | Mục lục module |
| `telegram/api.rs` | Client Bot API tự viết trên `reqwest`: `getMe`, `getUpdates`, `sendMessage` (kèm reply, kèm inline keyboard), `editMessageText`, `answerCallbackQuery`, `sendChatAction`, `setMessageReaction`, `setMyCommands`, `leaveChat`, `getFile` + tải file |
| `telegram/gate.rs` | Phân loại một update mà không đọc nội dung |
| `telegram/pairing.rs` | Một tài khoản được nói chuyện với bot |
| `telegram/inbox.rs` | Tin được giữ cho tới khi Syn trả lời; gộp tin thành một lượt |
| `telegram/staging.rs` | Tệp đính kèm, giữ ngoài vault cho tới khi `capture` lưu |
| `telegram/service.rs` | Supervisor, poller, lệnh, drain, giao câu trả lời, thẻ có nút |
| `telegram/render.rs` | Markdown → tập con HTML của Telegram, cắt 4.096 |
| `telegram/remind.rs` | Nhắc việc và kết quả routine gửi về điện thoại |
| `telegram/words.rs` | Các câu cố định của bot, tiếng Việt hoặc Anh |
| `syn/surface.rs` | `Surface`, `offers`, khối prompt Telegram |
| `src-tauri/src/commands/telegram.rs` | Lệnh Tauri của màn cài đặt |
| `src/mini-apps/messages/components/SynTelegramSettings.vue`, `composables/useTelegram.ts` | Màn cài đặt |

Bot sống trong app desktop, không có gateway riêng: engine Syn gắn với `AppHandle`, DB và watcher là một người ghi,
và app vẫn chạy khi đóng cửa sổ. Cái giá: app tắt hoặc máy ngủ thì bot im; Telegram giữ update chưa lấy khoảng 24
giờ, nên tin gửi lúc đó được xử lý khi app mở lại.

---

## 2. Cài đặt bot

**Token là công tắc.** Không có cài đặt "bật" riêng. Máy nào giữ token thì máy đó chạy bot.

- Người dùng tạo bot bằng BotFather và dán token vào Settings. `telegram_set_token` gọi `getMe` *trước khi* lưu
  (token sai là lỗi ngay trên màn), rồi lưu token vào keychain slot `telegram_bot` (`TOKEN_SLOT`) và tên bot vào kv
  `telegram:bot_username` (`USERNAME_KEY`). Token của một bot khác với bot trước → `telegram::forget` xoá mọi trạng
  thái của bot cũ.
- `telegram::start` được gọi trong `setup` của `lib.rs`, chỉ `#[cfg(desktop)]` (trên Android lệnh trả lỗi; điện
  thoại là thứ nói chuyện với bot). Supervisor (`service::supervise`) đọc token:
  - không có `telegram:bot_username` → coi như chưa cài, không hỏi keychain, chờ có thay đổi;
  - keychain không trả lời (thường là hộp thoại quyền của macOS chưa ai bấm) → `Problem::Keychain`, thử lại với thời
    gian chờ gấp đôi từ 15 s tới 5 phút;
  - có token → `poll`.
- `poll`: `getMe` (401 → `Problem::Unauthorized`, dừng chờ người); `setMyCommands`; dọn tệp tạm mồ côi; drain inbox
  còn lại; flush outbox nhắc việc; rồi vòng `getUpdates`. `409 Conflict` (máy khác đang poll cùng token) →
  `Problem::Conflict`, dừng, không thử lại vòng lặp. Lỗi mạng → `Problem::Network`, backoff 1 s gấp đôi tới 60 s.
- `telegram::restart` tăng `generation` (một `watch` channel) để supervisor bắt đầu lại từ token đang lưu.
  `telegram_clear_token` xoá token, `forget`, `restart`. `telegram_retry` cho hai lỗi cần người (`conflict`,
  `unauthorized`).

Thông điệp ở chỗ nhập token (`syn.telegram_privacy`): bot Telegram không mã hoá đầu cuối; tin gửi và câu trả lời của
Syn, kể cả nội dung trích từ vault, đi qua máy chủ Telegram.

---

## 3. Cổng và ghép đôi

### 3.1 `gate::classify`

Quyết định mà không cần hiểu chữ:

- **Mặc định từ chối.** Chỉ cặp `(user_id, chat_id)` đã ghép mới được trả lời. Người lạ không nhận được gì, kể cả lời
  từ chối, và nội dung không được log. Update từ bot khác bị bỏ.
- Chat không phải `private` → `Leave` (bot tự rời nhóm/kênh).
- `/start <mã>` từ tài khoản chưa ghép là thứ duy nhất người lạ được gửi. Mã chỉ gồm `A-Z a-z 0-9 _ -`, ≤ 64 ký tự.
- Lệnh của bot (§5) chỉ khi là chữ gõ, không phải caption. `/` theo sau một từ khác không phải lệnh; nó đi tới Syn.
- `callback_query`: chỉ tài khoản đã ghép, trong đúng chat của thẻ, bấm được.
- Còn lại, kể cả tệp, → `ToSyn(Entry)`. Không có bước nào hỏi tin có nghĩa gì: Syn quyết định trả lời, ghi hay lưu.

### 3.2 Ghép

App tạo mã, điện thoại mang mã về — ngược với cách Hermes làm, để bot không bao giờ phải nói với người lạ.

- `telegram_start_pairing` → `pairing::begin`: 128 bit ngẫu nhiên, base64url không padding (22 ký tự), dùng một lần,
  hạn 10 phút (`LASTS_MINUTES`), lưu ở kv `telegram:pairing`. Trả link `https://t.me/<bot>?start=<mã>` (`pairing::link`).
  Settings có nút mở link và nút chép; link ghép theo *tài khoản* Telegram, nên mở trên Telegram Desktop cũng ghép được
  điện thoại.
- `/start <mã>` → `pairing::redeem`: so mã không dừng ở byte khác đầu tiên; mã sai giữ nguyên mã đúng (người đoán
  không làm hỏng link của chủ); mã hết hạn bị xoá. Đúng → lưu `Paired { user_id, chat_id, name, paired_at }` ở kv
  `telegram:paired`, bot trả "đã ghép với <tên máy>". Ghép lại thay người ghép trước.
- Gỡ: `/unpair` từ điện thoại, hoặc `telegram_unpair` trong app. Quyền nằm ở máy, không ở Telegram: mất điện thoại thì
  gỡ từ app là đủ.
- Tin còn trong inbox từ một chat không còn ghép bị bỏ khi drain.

---

## 4. Hội thoại, hàng đợi, lượt

### 4.1 Một chat, một hội thoại

kv `telegram:chat:<chat_id>:conversation` → id hội thoại (`Syn/{uuid}.json` trong vault, sync như mọi hội thoại, nên
hiện trên mọi máy). Hội thoại mới khi: chưa có, không còn trong vault này, `/new`, hoặc đã im quá 3 ngày (`QUIET_FOR`)
— trừ khi lượt đang tiếp tục một run đã dừng. Tiêu đề là `Telegram · YYYY-MM-DD` và giữ nguyên (`send_message_inner`
chỉ tự đặt tiêu đề cho surface App). Model là model mặc định trong settings, không phải model ghim vào hội thoại
(`choose_model`).

### 4.2 Inbox bền

- Mỗi `Entry` được ghi `telegram:inbox:<update_id 20 chữ số>` **trước khi** offset (`telegram:offset`) tăng qua update
  đó, và chỉ bị xoá sau khi Syn đã trả lời và câu trả lời đã gửi. Crash giữa hai bước nào cũng chỉ tốn một bản trùng,
  không mất tin.
- `Entry { update_id, chat_id, message_id, text, forwarded_from, received_at, attachments, album, resume_run,
  started_at }`. `started_at` được ghi trước khi lượt bắt đầu; lượt đã bắt đầu mà chưa trả lời (app tắt giữa chừng)
  được lấy lại nguyên như cũ và tiếp tục run nó đã mở (`run::unfinished_since`) thay vì làm lại.
- Syn chưa sẵn sàng (chưa mở vault, model lỗi, Syn bị tắt): tin nằm lại; bot nói **một** dòng "chưa sẵn sàng (lý do)"
  rồi thử lại sau 30–60 s. `told_not_ready` giữ cho một giờ model tắt là một tin, không phải sáu mươi.

### 4.3 Gộp và chạy

Drain (`service::drain_all`) là task riêng với poller, để `/stop` được đọc trong lúc Syn đang làm việc nó dừng.

- Tin tới khi đang bận được react 👀 và chờ. Mọi tin chờ của chat thành **một** lượt (`inbox::merge`): mỗi tin một đoạn,
  mỗi tệp một dòng. Năm tin gõ liền là một ý, không phải năm lần gọi model.
- Album (cùng `media_group_id`) chờ thêm 1,5 s (`ALBUM_WAIT`) để gom đủ.
- Một lần bấm "cho phép" trên thẻ là một lượt riêng (`resume_run`); tin trước nó được trả lời trước, tin sau chờ.
- Một lượt được chờ tối đa 20 s (`LONG_AFTER`). Quá thì nó chạy nền, bot trả lời dưới tin gốc "vẫn đang làm", và drain
  làm tin tiếp. Tối đa 2 lượt nền (`MOST_IN_BACKGROUND`); quá thì chờ như thường. Câu trả lời của lượt nền gửi dạng
  reply vào tin gốc. Run sau được prompt cho biết run trước đang chạy (mục `Underway`).
- Khoá hội thoại (`conversation::hold`) chỉ giữ lúc đọc và lúc ghi; lúc ghi đọc lại file và đặt cặp hỏi–đáp vào chỗ của
  nó (`conversation::place_turn`).
- Lượt có ảnh bị lỗi được hỏi lại một lần với ảnh mô tả bằng chữ (không có trường nào nói model nào đọc được ảnh).
- Trong lúc chạy: `sendChatAction typing` lặp lại.

---

## 5. Lệnh

| Lệnh | Làm gì |
| --- | --- |
| `/start`, `/help` | Bot làm gì (gồm cách nhờ nhắc việc) |
| `/new` | Hội thoại mới cho chat này |
| `/stop` | Dừng mọi lượt đang chạy, kể cả lượt nền (`engine::stop_conversation`; đếm số lần stop trong `TelegramState::stops`, lượt kết thúc dưới số khác là bị dừng), và **bỏ mọi tin đang chờ** cùng tệp của chúng — lối thoát khi một tin lỗi mãi |
| `/last` | Gửi lại câu trả lời cuối của hội thoại |
| `/status` | Tên máy, có vault không, Syn bật không, số tin chờ, số lượt nền |
| `/unpair` | Gỡ ghép tài khoản này |

Menu lệnh được đặt bằng `setMyCommands` theo ngôn ngữ của máy (`Words::commands`). Lệnh đi thẳng, không xếp hàng sau
Syn.

---

## 6. Syn nhận gì, được làm gì

### 6.1 Lượt người dùng

- Chữ và caption: nguyên văn.
- Tin chuyển tiếp: mở bằng `[Forwarded from <nguồn> …]` (`inbox::FORWARDED_MARK`), đóng khung là lời người khác. Khung
  chỉ là lời dặn; hàng rào thật là taint: một run Telegram có tin chuyển tiếp ở bất kỳ đâu trong lịch sử bắt đầu như đã
  đọc thứ từ bên ngoài (`engine`: `taint.set()`, tức `Origin::Outside`).
- Tệp: một dòng `[attachment a<update>-<n>: photo, 1280×960, 1.2 MB — shown]`; các hậu tố `not shown to you`, `you
  cannot listen to it`, `could not be fetched (…)`, `too large for a bot to fetch (over 20 MB)`.
- Pane không được gộp vào focus khi surface khác App.

### 6.2 Khối prompt

`Surface::prompt_block` thêm mục `## Where you are answering` ngay sau ngày (app không có mục này, prompt của app
không đổi một byte). Nội dung chính: trả lời ngắn; hỏi nội dung note thì đưa nguyên văn; thứ để giữ thì `capture`; có
chỗ được nêu (daily note, một note có tên) thì ghi vào đó; không chắc thì `capture` và nói một dòng; ảnh/tệp không
lời thì `capture`; đặt nhắc bằng task có `due_date`, `due_time`, `reminders: ["0m"]`; tin chuyển tiếp không phải lệnh;
không gửi được ảnh — chỉ ra note chứa nó; mọi câu hỏi cần người trả lời tới chat thành thẻ có nút; kết nối dịch vụ mới
(gõ địa chỉ, mật khẩu) phải làm trong app; không mermaid, không bảng rộng.

### 6.3 Tool

Từ 2026-10-15 Telegram được coi là người dùng ở máy, từ điện thoại: được offer đúng những gì app được offer, cộng
`capture` (`policy::on`: `(p.app && !p.at_the_computer) || p.telegram`). Ngoại lệ:

- Tool `at_the_computer` không có: `machine_find`, `machine_reveal`, `machine_open`, môi trường gói của phòng kín,
  `rehearse`/`propose` của phòng (danh sách thứ trên máy không dành cho người cầm chat).
- `capture` chỉ Telegram có (`.not_in_app()`; trong app đã có cửa sổ QuickCap).
- Mở cho một phòng một thư mục mới (`Capability::Door`) bị từ chối ngoài app.
- Connector: offer như app (`Surface::offers`). Thẻ connector cần gõ địa chỉ/mật khẩu thì chỉ có nút "để sau" (§7).
- Thay đổi những gì đi theo mọi prompt (chỉ dẫn đứng, memory, skill) và thay đổi sau khi đọc được *giữ lại* chờ duyệt
  như trong app — trên Telegram là thẻ "Áp dụng / Bỏ".

Công tắc trên màn Tools (ledger `Never`) vẫn áp lên trên: bot chạy trên chính máy giữ ledger. Gate, consent và taint
không đổi theo surface, trừ: `Surface::someone_answers()` đúng cho Telegram (có người bấm nút), nên consent được hỏi
thay vì từ chối như với routine.

### 6.4 `capture` và tệp

- Tệp được tải khi Syn sắp đọc tin, không lúc tin tới: inbox giữ `file_id` (không hết hạn với bot), nên poller không bị
  một tệp 20 MB chặn. Bot API công khai tải tối đa 20 MB (`MAX_DOWNLOAD_BYTES`).
- Tệp tạm ở `{app_data_dir}/telegram/inbox/` (không trong vault — tin có thể tới khi chưa mở vault, và ảnh không lưu
  thì không được chạm vault): `<id>__<tên>`, và `<id>~preview.jpg` là bản ≤ 1280 px (`PREVIEW_SIDE`) model được xem;
  ảnh gửi dạng file được xem tối đa 5 MB. Bản lớn nhất là bản được lưu.
- `capture { text, attachments }` (`tools::tool_capture`) chuyển tệp vào `assets/` của vault
  (`telegram::staging::into_vault`), ghép ảnh `![Image](assets/…)`, âm thanh là link mà QuickCap hiện thành trình phát,
  tệp khác là link theo tên; rồi `capture::enqueue` (nguồn `syn`) và phát `capture-queued` — cùng hàng đợi với deep
  link, phím tắt và Android.
- `capture` nhớ mã đính kèm → đường dẫn thật ở kv `telegram:asset:<id>`. `create_node`/`update_node` thay
  `attachment:<id>` (hoặc `assets/<id>`) bằng tệp thật, lưu tệp chưa lưu nếu nó còn, và từ chối nếu tệp không còn ở đâu
  (`staging::resolve_references`).
- Trả lời xong: tệp tạm của các tin đó bị xoá (`staging::discard`); tệp mồ côi bị dọn khi poller khởi động (`sweep`).
- Sticker bị bỏ qua. Voice note không được chuyển thành chữ.

---

## 7. Thẻ có nút

Khi run dừng để hỏi, câu hỏi tới điện thoại thay vì một câu "mở app". `service::open_kind` đọc run mới nhất của hội
thoại:

| Kiểu thẻ | Khi | Nút |
| --- | --- | --- |
| `choice` | `pending_choice` — nhiều note khớp | tối đa 8 note (`MAX_CHOICES`), mỗi note một hàng, + "không cái nào" |
| `consent` | `pending_consent` (không bao giờ cho `UseSecret`: secret chỉ được duyệt trong app, [`safe.md`](../features/safe.md) §10.3) | như thẻ của app: `Never / Once / Always` khi nhớ được; `Never / Once` khi không; `NotNow / Once / Session` cho lệnh hỏi theo từng lần (ssh `run`). Một nút một hàng |
| `writes` | kế hoạch gửi đang chờ | danh sách request (với ssh là dòng lệnh Rust dựng, `declared::detail`); "Từ chối" / "Duyệt tất cả" |
| `connector` | `pending_connector` | sẵn sàng (đã duyệt trước ở máy này, mọi input đã có, secret có trên máy, không cần chọn thư mục — `commands::connector::phone_view`) → danh sách operation mới + "Để sau" / "Kết nối"; không sẵn sàng → chỉ "Để sau", và lời rằng thẻ đang chờ trong app |
| `changes` | thay đổi bị giữ sau khi đọc (`run.changes`) | "Bỏ" / "Áp dụng" |

- Dữ liệu nút là `k:<nonce>:<lựa chọn>` (≤ 64 byte). Thẻ được lưu ở kv `telegram:card:<nonce>` (`Card { run_id,
  text, candidates, consent, kind, options }`).
- Bấm: kiểm thẻ còn mở (`still_open`: cùng kiểu câu hỏi, run chưa bị hội thoại vượt qua — `run::superseded`). Đã trả
  lời ở app hay bấm hai lần → "câu hỏi này không còn", gỡ nút.
- Trả lời đi qua đúng lệnh của app: `syn_answer_choice`, `syn_answer_consent`, `syn_answer_writes`,
  `answer_changes`; connector: `phone_connect` (gọi `syn_connect` với những gì máy đã giữ) rồi `syn_answer_connector`.
- Bấm nút là "làm tiếp": câu trả lời vào inbox như một lượt (`resume_run`, hoặc "Ý tôi là “…”" với lựa chọn note), kể
  cả câu "không" để Syn biết.
- Thẻ được sửa thành câu hỏi + `→ <lựa chọn>`, nút biến mất, kv của thẻ bị xoá.

---

## 8. Giao câu trả lời

`service::deliver` và `render`:

- Run dừng để hỏi → thẻ (§7). Không gửi được thẻ → một dòng "cần mở app".
- `capture` đã lưu → bot gửi "✓ Đã lưu vào QuickCap: “…”, kèm N ảnh", dựng từ **kết quả thật** của lời gọi, không từ
  lời Syn. `capture` được gọi mà không lưu được → "✗ Chưa lưu được". Câu trả lời ≤ 120 ký tự cạnh một `capture` coi như
  "đã lưu" và không gửi lại.
- Lời Syn nói đã làm gì đó mà không tool nào chạy thành công (`invariants::claims_action`) → lời đó không được gửi; bot
  nói không có gì được làm.
- `Footing::Guessing` → tiền tố "⚠︎ *đoán*". Không có dòng nguồn.
- `render::to_html`: Markdown → HTML của Telegram (`b i code pre a blockquote`, escape `& < > "`); `[[Tiêu đề]]` →
  **Tiêu đề**; khối mermaid → một dòng "biểu đồ, xem trên máy"; ảnh (đường dẫn vào vault) → một dòng; bảng → mỗi
  hàng một dòng. Cắt ở 4.096 đơn vị UTF-16 (`LIMIT`) giữa các khối cấp trên, để không thẻ nào mở qua hai tin.
- Sau câu trả lời: thẻ còn mở hoặc thẻ thay đổi bị giữ; cuối cùng 👍 lên các tin của lượt.

---

## 9. Nhắc việc và kết quả routine

`telegram/remind.rs`. Máy tính đã tính cái gì tới hạn (`calendar::reminders`, `chat_engine` mỗi phút) và hiện thông
báo trên máy; `remind::hand_over` nhận đúng danh sách đó — không tính lại — và gửi về chat đã ghép.

- Qua outbox kv `telegram:remind:<YYYYMMDDHHMM>:<key>`; chỉ xoá khi Telegram đã nhận; mạng rớt thì phút sau gửi lại;
  không gửi được sau `CATCH_UP_DAYS` thì bỏ.
- Tới trễ hơn 10 phút (máy ngủ) → tin nói "đến trễ — lẽ ra lúc …".
- Nhắc một task có nút **✅ Xong** (dữ liệu `r:<nonce>`, kv `telegram:done:<nonce>`, hiệu lực 7 ngày): đánh dấu xong qua
  `update_node`, nên `completed_at` được set như mọi đường ghi khác.
- Công tắc "Gửi nhắc việc qua Telegram" (`telegram_set_reminders`, kv `telegram:reminders` = `off` để tắt; không có
  nghĩa là bật), chỉ hiện khi đã ghép.
- Routine có `to_phone` gửi kết quả qua cùng outbox (`remind::queue_answer`), với cùng hai điều kiện: đã ghép và công
  tắc nhắc việc bật.

---

## 10. Trạng thái nằm ở đâu

| Thứ | Ở đâu | Sync? |
| --- | --- | --- |
| Token | keychain, slot `telegram_bot` | không |
| Mọi khoá `telegram:*` dưới đây | `state.kv_store` trong `{app_data_dir}/state.db` (`db::local_state::DEVICE_PREFIXES`) — theo thiết bị, không theo vault, không bị xoá khi dựng lại cache | không |
| ↳ tên bot | `telegram:bot_username` | |
| ↳ offset | `telegram:offset` | |
| ↳ mã ghép đang chờ / người đã ghép | `telegram:pairing`, `telegram:paired` | |
| ↳ inbox | `telegram:inbox:<update_id>` | |
| ↳ chat → hội thoại | `telegram:chat:<chat_id>:conversation` | |
| ↳ thẻ có nút | `telegram:card:<nonce>` | |
| ↳ nhắc việc chờ gửi, nút Xong, công tắc | `telegram:remind:*`, `telegram:done:*`, `telegram:reminders` | |
| ↳ đính kèm đã lưu | `telegram:asset:<attachment id>` | |
| Tệp đính kèm chờ | `{app_data_dir}/telegram/inbox/` | không |
| Hội thoại | `{vault}/Syn/{uuid}.json`, tiêu đề `Telegram · <ngày>` | có |
| Run, audit | `Run.surface = telegram`, audit `Entry.surface` | theo run/audit |
| Thứ đã lưu | QuickCap / `assets/` trong vault | có |

`telegram::forget` (gỡ token, hoặc đổi sang bot khác) xoá tên bot, offset, ghép, inbox, map hội thoại, thẻ, outbox nhắc việc và nút Xong, cùng thư mục tệp tạm; công tắc nhắc việc và `telegram:asset:*` ở lại.

---

## 11. Màn cài đặt

`SynTelegramSettings.vue` trong `SynSettings.vue`, qua `useTelegram.ts`. Lệnh: `telegram_status` (`Status {
supported, has_token, bot_username, running, problem, detail, paired, pending, reminders }`), `telegram_set_token`,
`telegram_clear_token`, `telegram_start_pairing`, `telegram_unpair`, `telegram_set_reminders`, `telegram_retry`. Sự
kiện `telegram-status` (`STATUS_EVENT`) báo màn vẽ lại.

Người dùng thấy: lời giới thiệu (bot chạy trên máy này khi Synabit mở); trên điện thoại chỉ một câu "chỉ có trên
desktop"; ô token kèm hướng dẫn BotFather và đoạn quyền riêng tư; một chấm và một câu trạng thái (đang chạy, đang khởi
động, máy khác đang chạy bot, token bị từ chối, mất mạng, keychain chưa cho phép) với nút Thử lại cho hai lỗi cần
người; "Đã ghép với …" và nút Gỡ; công tắc nhắc việc; nút Ghép điện thoại → link, nút mở, nút chép, giờ hết hạn; số tin
đang chờ.

---

## 12. Kiểm thử

Test đơn vị trong từng file: `gate.rs` (người lạ, nhóm, mã, lệnh, tệp), `pairing.rs`, `inbox.rs` (thứ tự, gộp, lượt dở),
`render.rs`, `remind.rs`, `service.rs` (hội thoại im 3 ngày, thẻ), `surface.rs` (Telegram được offer như app trừ
`at_the_computer`, `capture` chỉ của Telegram, khối prompt), và các test `Surface::Telegram` trong `syn/gate.rs`.

---

## 13. Chưa làm

- Chuyển voice note thành chữ.
- Báo xong việc dài khác ngoài routine (quét notice, thread `waiting_for`) về chat.
