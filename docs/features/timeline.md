# Timeline

Dòng thời gian giữ những gì đã xảy ra với chủ vault: ai, khi nào, ở đâu, lấy gì làm bằng. Tài liệu này mô tả
code như hiện nay — `src-tauri/src/timeline/`, `src-tauri/src/commands/timeline.rs`, `src-tauri/src/syn/narrative.rs`,
`src-tauri/src/utils/daily_note_date.rs` và các màn hình đọc chúng.

Liên quan: ngôn ngữ truy vấn `moments`/`events` ở [`../query-grammar.md`](../query-grammar.md); màn hình Nexus ở
[`nexus.md`](nexus.md); cách Syn dựng prompt ở [`../syn/overview.md`](../syn/overview.md); mô hình node chung ở
[`../data-model.md`](../data-model.md).

---

## 1. Tổng quan

### 1.1 Moment và fact

| | **Moment** (khoảnh khắc) | **Fact** (dữ kiện) |
| --- | --- | --- |
| Là gì | một chuyện trong đời chủ vault | một ngày gắn với một node |
| Vào bằng | tự ghi, hoặc duyệt một đề xuất của bộ đọc | tự suy ra từ field của node (`derive.rs`) |
| Lưu ở | file riêng `Moments/<uuid>.md`, `type: moment` (§3) | chính field của node đó |
| Hiện ở | tab Timeline của Nexus, nguồn truy vấn `moments` | trang người, khối timeline cho Syn, đường đời |
| Ví dụ | *Ăn trưa bún chả với Nga*, *Họp UAT v2* | ngày sinh, chức vụ, task đã xong, daily note có ngày |

Cả hai nằm chung bảng `events` của `timeline.db`, phân biệt bằng `kind`. Nguồn truy vấn `moments` (bí danh `events`)
chỉ trả `kind = 'moment'` (`timeline::query::run`): task đã xong, ngày sinh, note có ngày là sự thật về node, không
phải đời người kể theo thời gian. Mọi chỗ khác đọc qua `TimelineStore` (Syn, trang người, đường đời) thấy cả fact.

Tên gọi: **event** là thứ đã lên lịch (node `type: event`), **moment** là thứ đã xảy ra. Tên nội bộ cũ vẫn giữ: bảng
`events`, `Source::Events`, `timeline_write_event`, `EventsOverTime.vue`.

### 1.2 Ba tầng: vault là sự thật, `timeline.db` là bản đọc

| Tầng | Là gì | Ở đâu | Mất thì sao |
| --- | --- | --- | --- |
| 1 | kết quả đắt: đề xuất do model đọc, transcript, caption | `Timeline/<năm>/<tháng>.<device>.json` trong vault | phải gọi model lại |
| 2 | quyết định của người: moment đã giữ, giữ/bỏ đề xuất, sửa, hush | `Moments/`, `Timeline/reviews/`, `Timeline/corrections/`, `Timeline/quiet/` | không lấy lại được |
| 3 | chỉ mục để tra | `timeline.db` trong app data, cạnh `vault_cache.db`, mỗi máy một file | dựng lại từ vault, không gọi model |

Bất biến: xoá `timeline.db` không mất gì cần giữ. Nó được dựng lại từ cache của vault (fact, moment) và từ file tháng
(đề xuất). Ngoại lệ có chủ ý, chỉ là trạng thái cục bộ của máy: `extract_drops` (lý do loại, để chẩn đoán),
`ledger_stat` (cache vân tay), `ledger_tip` (mốc để phát hiện chuỗi bị cắt đuôi, §11).

`timeline.db` tách khỏi `vault_cache.db` để mất cache không kéo theo timeline; mở không được thì app dùng một
`TimelineStore` trong bộ nhớ (`lib.rs`). Khoá: lệnh nào cần cả hai thì luôn khoá `TimelineState` trước, cache sau.

`timeline::is_timeline_path`: file JSON dưới `Timeline/` ở gốc vault là file của timeline và không bao giờ thành
node. Note `.md` người dùng đặt ở đó vẫn là note.

### 1.3 Bản đồ module

| Module | Việc |
| --- | --- |
| `when` | đọc một thời gian thành khoảng có độ chính xác (§6) |
| `derive` | một node → các fact nó ngụ ý; `Shape` (§5) |
| `store` | `timeline.db`: lược đồ, bắt kịp cache, truy vấn (§4) |
| `fold` | daily note thành hộp, ảnh thành bằng chứng (§7.1) |
| `magnitude` | độ lớn của một event (§7.2) |
| `presence` | đường đời: quãng một đối tượng có mặt (§7.3) |
| `moments` | file `Moments/<uuid>.md` (§3) |
| `blocks`, `reader`, `extract` | bộ đọc: khối, túi ngày, model, đề xuất, file tháng, quyết định (§9) |
| `reset` | đập đi xây lại (§9.12) |
| `ledger` | sổ bằng chứng (§11) |
| `media` | transcript và caption (§12) |
| `asked` | nhận ra câu hỏi về thời gian cho Syn (§13.1) |
| `query` | chạy truy vấn `moments` trên `timeline.db` — xem [`../query-grammar.md`](../query-grammar.md) |
| `quiet`, `onthisday`, `year`, `reflect` | thứ app tự nói ra, và quyết định (§14) |
| `syn::narrative` | "Syn kể lại" một mối quan hệ (§13.3) |

### 1.4 Nguyên tắc còn giữ

- **Trích, đừng kể lại.** Chữ hiện ra là chữ của chủ vault, có ngày và đường về nguồn. Code giữ điều này bằng cơ chế,
  không bằng lời dặn: `onthisday` không có model; `year` cho model trả lời bằng số, không có chỗ cho văn xuôi;
  `narrative` và `reflect` xoá câu không trích nguồn.
- **Chưa xảy ra không phải lịch sử.** `due_date`, task chưa xong, ngày sau ngày khung đều không sinh gì. Mọi truy
  vấn cắt ở hôm nay.
- **Đoán không phải ghi chép.** Đề xuất (`source = 'extract'`) bị loại khỏi mọi câu trả lời cho tới khi được giữ.
- **Ghi tham lam, hiện chọn lọc.** Bộ đọc không bỏ thứ tầm thường (bữa ăn, chi tiêu); chọn lọc là việc của truy vấn
  và hiển thị.
- **Không nhận diện khuôn mặt.** `media::tests::nothing_in_the_app_detects_or_recognises_a_face` kiểm cả repo.

---

## 2. Nơi cất trên đĩa

| Đường dẫn | Ai ghi | Nội dung |
| --- | --- | --- |
| `Moments/<uuid>.md` | review, ô soạn, `moments::move_out_of_notes` | một moment (§3) |
| `Timeline/extract.json` | `timeline_extract_configure` | cấu hình bộ đọc (§9.1), sync |
| `Timeline/<YYYY>/<YYYY-MM>.<device>.json` | bộ đọc, media | `items` (đề xuất), `sources` (lần đọc), `surrogates` (§9.8, §12) |
| `Timeline/reviews/<device>.json` | `timeline_extract_review` | `decisions[]`: giữ/bỏ từng đề xuất |
| `Timeline/corrections/<device>.json` | review | các lần sửa, cho lần đọc sau (§10) |
| `Timeline/quiet/<uuid>.json` | `quiet::write_hush` | một hush mỗi file (§14.1) |
| `Timeline/ledger/<device>/<YYYY-MM>.json` | `ledger_sweep` | chuỗi bằng chứng (§11) |
| `Timeline/timeline.json` | tay | `{ "fold": false }` tắt gộp (§7.1) |
| `Timeline/media.json` | `timeline_media_configure` | cấu hình transcript/caption (§12) |
| `Timeline/reflect.json` | tay | bật/tắt chiêm nghiệm (§14.4) |
| `Decisions/*.md` | người dùng | node `type: decision` (§14.4) |
| `<app data>/timeline.db` | app | chỉ mục (§4) |

Quy ước chung cho JSON dưới `Timeline/`: **mỗi máy một file** khi máy đó ghi thêm (file tháng, reviews,
corrections, ledger), **mỗi quyết định một file** khi nhiều máy có thể quyết cùng lúc (quiet). Sync hoà một tài liệu
JSON theo cả file bằng `metadata.updated_at` (`extract::stamp`), nên hai máy ghi chung một file là một bên mất. Ghi
bằng file tạm rồi đổi tên (`extract::write_json`, `path_utils::write_atomic`); tên tạm bắt đầu bằng dấu chấm để sync
bỏ qua. File không đọc được thì không bao giờ bị ghi đè. Trong một tiến trình, `extract::WRITING` tuần tự hoá mọi lần
đọc-sửa-ghi file tháng và reviews.

---

## 3. Moment

`timeline::moments`. Mỗi moment là một file markdown của riêng nó, phẳng trong `Moments/`, để vòng đời của moment
không buộc vào note đã sinh ra nó: xoá note không xoá moment, sửa moment là sửa file của nó.

### 3.1 File `Moments/<uuid>.md`

```yaml
---
type: moment
title: Ăn trưa bún chả với Nga
happened: 2026-07-21            # cú pháp của when::parse: ngày, tháng, năm, hoặc from/to
time: "12:30"                   # HH:MM, khi câu có giờ
people: [People/nga.md, chị Yến] # danh tính (đường dẫn hoặc stable_id) hoặc tên chưa ghép, nguyên văn
where: Hàng Mành                # chữ tự do
about: [UAT v2]                 # dự án, tổ chức, chủ đề
category: meal                  # một loại trong danh sách của vault
amount: { value: 50000, unit: VND }
origin: extract                 # extract | manual
extract: x1a2b…                 # id đề xuất đã giữ, khi origin = extract
source: { node: Notes/2026-07-21.md, quote: "Trưa ăn bún chả với Nga…", block: <hash khối> }
hand: [title, people]           # trường người dùng đã tự sửa; không lần đọc nào đề nghị ghi đè
---
(thân: người dùng viết thêm gì tuỳ ý)
```

- `moments::frontmatter` dựng frontmatter từ một entry dạng cũ (`moments[]`), giữ mọi khoá kể cả khoá bản này không
  hiểu, bỏ `id` (đã là tên file), thêm `origin` và `source` khi có note nguồn.
- `moments::write` đi qua `commands::nodes::write_node_inner`; file đã có thì được ghi thêm, không thay cả file.
- `moments::Kept` là moment như được đọc lại từ cache: `path`, `title`, `source_node`, `quote`, `block`, `hand`,
  `fields`. `moments::kept` liệt kê mọi node `type: moment`.
- `moments::apply` (áp một đề xuất sửa, §9.10) bỏ qua mọi trường trong `hand`; `moments::edit` (người dùng sửa, §8.3)
  ghi mọi trường được gửi và thêm trường đã đổi vào `hand`.

### 3.2 Id

Tên file là UUID và không bao giờ đổi, vì id của node là đường dẫn: đặt tên theo tiêu đề hay ngày thì mỗi lần sửa là
đổi danh tính. Cùng lý do, không chia thư mục theo năm. `moments::settled_id(parts)` cho một UUID cố định từ các phần:
giữ một đề xuất là `["kept", item.id]`, chuyển từ note cũ là `["moved", note, vị trí, title, happened]` — hai máy làm
cùng một việc ra cùng một file. Ô soạn dùng `Uuid::new_v4`.

### 3.3 Không phải node của đồ thị

`moment` nằm trong danh sách loại bị ẩn trừ khi hỏi đích danh (`db::internal`, `syn::tools::is_internal_type`): tab
Node, truy vấn `nodes`, đồ thị và Things không thấy nó. Bộ đọc không đọc lại nó (`extract::never`), nếu không mỗi
moment sinh ra một đề xuất trùng chính nó. `people`, `where`, `about`, `source` của moment không thành cạnh đồ thị;
chúng là `event_links` trong `timeline.db` (§5.3).

### 3.4 `moments[]` cũ trong note

Bản cũ giữ moment trong `moments[]` ở frontmatter của note. `moments::move_out_of_notes` chạy sau mỗi lần quét vault
(`commands::nodes`), chuyển từng entry thành file, và chỉ gỡ `moments[]` khỏi note khi **mọi** entry đã thành file.
Entry không có tiêu đề làm note giữ nguyên danh sách. `derive` vẫn đọc `moments[]` (`derive::moments`) cho note đến
từ máy chạy bản cũ.

---

## 4. `timeline.db`

`timeline::store`.

### 4.1 Bảng

| Bảng | Ghi bởi | Nội dung |
| --- | --- | --- |
| `meta` | store, fold | `derive_version`, `fold_days` (bản sao của `Timeline/timeline.json`) |
| `events` | `store::apply` (fact, moment), `extract::load` (đề xuất) | mọi event, §4.2 |
| `event_links` | như trên, và `fold` | `(event_id, node_id, role, label)`, khoá chính cả ba cột đầu; index theo `node_id` |
| `node_sources` | `store::apply` | `(node_id, signature)`: hash đầu vào của mỗi node đã suy |
| `month_files` | `extract::load` | `(path, content_hash, loaded_at)` của file tháng đã nạp |
| `extract_runs` | `extract::load` | bản sao `sources` của file tháng: `month_file, device, node_id, hash, version, model, at, items, dropped, chars, ms, blocks` |
| `extract_drops` | `extract::remember_drops` | `(node_id, hash, model, at, gate, raw)`, chỉ máy này |
| `media_surrogates` | `extract::load` | bản sao `surrogates`, thêm cột `mirrored` (§12) |
| `ledger_stat`, `ledger_tip` | `ledger` | §11 |

### 4.2 `events`

`store::Event` là hàng đọc ra; cột chính:

| Cột | Ý nghĩa |
| --- | --- |
| `id` | fact: `<node>#<kind>#<n>`; ảnh định ngày theo note: `<file>#media#note`; đề xuất: `<item id>@<file tháng>` |
| `kind` | chữ mô tả: `moment`, `note`, `task_done`, `event`, `interaction`, `experience`, `connection`, `birthday`, `death`, `important_date`, `project_start`, `decision`, `decision_review`, `media`, `field` |
| `shape` | tập đóng app sở hữu, §5.2; mặc định `occasion` |
| `happened_from`, `happened_to` | ISO `YYYY-MM-DD`, cả hai đầu tính vào; việc chưa kết thúc chạy tới `9999-12-31` (`when::open_end`) |
| `precision` | `day`, `month`, `year`, `range`, `approx` |
| `time_source` | `frontmatter`, `user` (moment), `filename`, `exif`, `note` (ảnh lấy ngày của note), `extract`, `review` |
| `source` | `derived` (mọi thứ suy từ node, kể cả moment file), `extract` (đề xuất), `user` (moment cũ giữ từ hội thoại, §9.8) |
| `node_id`, `node_type`, `node_title` | node đã sinh ra nó |
| `title` | tên **sự kiện**; không có thì mượn tên node |
| `container_node` | note đã ghi nó ra: note nguồn của moment, hoặc daily note của ngày (§7.1) |
| `folded_into` | event nó được xếp vào; `NULL` = tự đứng |
| `magnitude` | §7.2 |
| `props` | JSON: mọi khoá bản này không hiểu, §5.4 |
| `confidence`, `evidence`, `month_file`, `recorded_at`, `superseded_by` | dùng cho đề xuất: `evidence` giữ toàn bộ `Extracted` dạng JSON |

`props` là một cục JSON chứ không phải bảng `(key, value)`: EAV biến mọi câu hỏi thành chuỗi self-join và mất kiểu.

### 4.3 Bắt kịp vault

Không node nào phải tự báo cho timeline. `store::catch_up_in(cache, timeline, vault)`:

1. Nếu biết vault thì `fold::mirror` chép `Timeline/timeline.json` vào `meta`; đổi thì phải chạy lại gộp.
2. Hỏi `sqlite3_total_changes` của kết nối cache; bằng số lần trước (`is_current`) thì không làm gì. Mọi lệnh ghi
   trong app đi qua kết nối đó nên con số không sót.
3. `Snapshot::read` đọc `id, node_type, title, properties` của mọi node (trừ file timeline) và cạnh `attachment`,
   trong một lần khoá cache.
4. `TimelineStore::apply`: với mỗi node, `signature` = blake3 của `DERIVE_VERSION`, loại, tiêu đề, properties, và
   các khoá ngày từ schema của loại đó. Chữ ký không đổi thì bỏ qua; đổi thì xoá fact cũ của node và gọi
   `derive::derive`. Node biến mất thì xoá fact của nó. Rồi `place_media_by_note` (ảnh không có ngày lấy ngày của
   note sớm nhất nhúng nó), rồi `fold::fold_days`, tất cả trong một transaction.

`rebuild` xoá mọi hàng `derived` và chạy lại từ đầu. Đề xuất không đi qua đây: `extract::load` nạp chúng từ file
tháng, chỉ đọc lại file có hash đổi.

Ai gọi catch-up: mọi lệnh timeline đọc dữ liệu, `run_node_query` với nguồn `moments`, khối timeline của Syn, công cụ
`timeline` của Syn, `syn_narrate_person`.

### 4.4 Đọc ra

Mọi hàm đọc bỏ `source = 'extract'`, `superseded_by IS NOT NULL` và (trừ `including_folded`) hàng đã gộp, và gắn
`links` bằng một truy vấn cho cả lô (`attach_links`).

| Hàm | Trả |
| --- | --- |
| `query(span, today)` | event **chồng lấn** `span`, cắt ở hôm nay; hẹp nhất trước (biết chính xác nhất trước) |
| `including_folded(span, today)` | như trên, kể cả hàng đã gộp |
| `about(names, today)` | event của một node theo mọi tên (đường dẫn, `stable_id`): node đó sinh ra, hoặc có link tới nó |
| `anniversaries(today)` | event bắt đầu đúng tháng-ngày này ở năm trước, chỉ khi `precision = 'day'` (§14.2) |
| `days_with_people(today)` | mỗi người một hàng cho mỗi ngày có mặt (vai `with`) |
| `days_about_things(today)` | mỗi thứ một hàng cho mỗi ngày được nhắc (mọi vai trừ `evidence`, cộng node gốc) |
| `all_items(today)` | mọi thứ tới hôm nay |
| `snapshot_lines()` | toàn bảng thành dòng chuẩn, để chứng minh một refactor không đổi gì |

`store::names_in` / `names_for` đổi `node_id` của link thành tên hiển thị; `store::node_for` đổi một tên thành node.

### 4.5 Nâng cấp lược đồ

`TimelineStore::init` làm, theo thứ tự: đổi `timeline_items` thành `events` (chỉ khi `events` chưa có hoặc rỗng —
không bao giờ DROP bảng mà không đếm được); thêm cột còn thiếu (`magnitude`, `props`, `container_node`,
`folded_into`, `node_title`, `shape`); chuyển `label` sang `title` rồi bỏ `sealed`, `related_id`, `label`; bỏ bảng
`object_presence` và các index cũ. `DERIVE_VERSION` (hiện `"7"`) khác giá trị trong `meta` thì xoá mọi hàng
`derived`, `node_sources`, `month_files` để mọi máy suy lại ở lần mở sau. Tăng nó mỗi khi `derive` đọc một node không
đổi theo cách khác.

---

## 5. Fact: suy từ field

`timeline::derive` là hàm thuần của một node cộng schema của vault. Không model, không đoán: node không có ngày đọc
được thì không sinh gì.

### 5.1 Nguồn theo loại node

| `node_type` | Sinh ra | `kind` / `Shape` |
| --- | --- | --- |
| `note` | `date` | `note` / occasion |
| `interaction` | `date`, link `with` tới `person_id`, tiêu đề là `interaction_type` | `interaction` / occasion |
| `person` | `experiences[]` (`start`, `end`, `current`) | `experience` / spell |
| | `birthday` | `birthday` / marker |
| | `connections[]` (`since`, `until`, `person_id`), không `until` thì còn tiếp | `connection` / bond |
| | `died_on` | `death` / ending |
| | `important_dates[]` | `important_date` / noted |
| `event` | `start_at`…`end_at`, tiêu đề là `location`; **lặp lại thì không sinh gì** | `event` / occasion |
| `task` | `completed_at` (không phải `due_date`) | `task_done` / chore |
| `decision` | `decided_on`, mỗi `reviews[].on` | `decision`, `decision_review` / occasion |
| `moment` | `happened` (§3) | `moment` / occasion |
| `project` | `start_date` | `project_start` / occasion |
| `file` (ảnh, ghi âm, video) | `shot_at` (EXIF), hoặc ngày trong tên file (`date_in_filename`), hoặc ngày của note nhúng nó (`place_media_by_note`) | `media` / occasion |
| loại người dùng tự đặt | mọi khoá `kind: date` trong schema của loại đó (`date_fields_from_schema`) | `field` / occasion |
| mọi node | `moments[]` cũ (§3.4) | `moment` / occasion |

Không bao giờ có ngày: loại của app (`is_the_apps_own`: `finance_*`, `syn_*`, `pdf_*`, `schema`, `filter`, `view`,
`json`, `lens`), `quickcap`, `whiteboard`, `canvas`, `place`. `date_in_filename` chỉ nhận ngày khi phần trước nó rỗng
hoặc là một chữ (`IMG_`, `PXL_`, `Screenshot `), để UUID và tem upload không thành ngày.

### 5.2 `Shape`

`kind` là chữ tự do người dùng có thể đặt ra; `Shape` là tập đóng app quyết **một lần** lúc suy, để không chỗ đọc nào
phải so `kind` với một danh sách cứng. Giá trị: `Occasion`, `Bond`, `Spell`, `Marker`, `Noted`, `Ending`, `Chore`.
`Shape::read` đọc giá trị lạ (kể cả hàng của bản cũ) thành `Occasion`, để một event lạ hiện ra thay vì lặng lẽ mất.

Vị từ: `hosts_evidence` (occasion, chore — ảnh trong ngày làm bằng chứng được), `is_a_memory` (occasion, bond,
spell), `is_an_arrival`, `fills_the_strip`, `happened_in_time`. Câu SQL của `fold` dựng từ chính vị từ
(`Shape::hosting_list`) để hai bản của một luật không lệch nhau; test `every_predicate_answers_exactly_what_its_list_used_to`
giữ tương đương với các danh sách `kind` cũ.

### 5.3 Vai và liên kết

Quan hệ event–đối tượng là nhiều–nhiều và có vai, `derive::Link`:

| Vai | Nghĩa | Đến từ |
| --- | --- | --- |
| `with` | tham gia | `people` của moment, `person_id` của interaction và connection, `payload.people` của đề xuất |
| `where` | nơi chốn: node `Places/` hoặc chữ tự do | `where` của moment, `payload.place` |
| `about` | nói về, không tham gia | `about` của moment |
| `evidence` | thứ chứng minh nó xảy ra | `source.node` của moment, ảnh được gộp vào (§7.1), note định ngày cho ảnh, `evidence[]` của đề xuất |

Tách vai vì ảnh không dự đám cưới: gộp cả bốn thành một là lý do 50 tấm ảnh thành 50 dòng còn chuyến đi không có dòng
nào. Mọi người được nêu đều thành link (`derive::cast`), không chỉ người đầu. `node_id` của link có thể là chữ chưa
ghép được với node nào (một tên, một nơi) — người đọc phải chịu được điều đó. Trang người gộp hai nửa của một mối
quan hệ khai ở cả hai bên thành một (`commands::timeline::one_side_of_each_relationship`).

### 5.4 Phần tự do

Khoá moment mà app hiểu là `derive::KNOWN_KEYS` (`id, title, happened, people, where, about, type, source`); mọi khoá
khác — kể cả `category`, `amount`, `time`, `hand` — đi nguyên vào `props`. Bốn luật: không hiểu thì giữ, không vứt;
kiểu suy từ giá trị; schema chỉ gợi ý, không chặn; một khoá tự do chỉ lên lõi khi có thứ trong app phải cư xử khác vì
nó. Độ lớn không đọc `props` (§7.2).

---

## 6. Thời gian

### 6.1 `when.rs`

Mọi thời gian là một **khoảng có độ chính xác** (`Span { from, to, precision }`), và câu hỏi được trả lời bằng chồng
lấn, không bằng bằng nhau: hỏi tháng 5/2016 thì `2016-05-14`, `2016-05` và `2016` đều trả lời.

| Viết | Khoảng | `Precision` |
| --- | --- | --- |
| `2016-05-14`, `2016-05-14T09:00` | ngày đó | `day` |
| `2018-07` | cả tháng | `month` |
| `2012` | cả năm | `year` |
| `2009-09..2014-06` (cũ: `2009-09/2014-06`) | đầu đơn vị này tới cuối đơn vị kia | `range` |
| `~2012` | nới một đơn vị mỗi bên | `approx` |
| `today`, `yesterday`, `this-week`, `last-month`, `last-year`… | tính theo hôm nay | — |

- `parse` = `parse_on(text, hôm nay)`; `parse_on` nhận hôm nay làm tham số để test không phụ thuộc đồng hồ.
- `parse_written` từ chối chữ tương đối. Quyết định lưu lâu (hush) phải viết bằng ngày cố định: `last-year` trong một
  hush sẽ trượt sang năm khác mỗi tháng Giêng.
- `this-month` ở đây là cả tháng; `asked::span_in` đọc "tháng này" là mùng 1 **tới hôm nay**, vì nó mô tả cái đã xảy
  ra. Hai bộ đọc tách nhau có chủ ý.
- `open_end()` = `9999-12-31` cho việc còn đang diễn ra; `same_day_as` cho `same-day-as(today)` của ngôn ngữ truy vấn;
  `HOW_TO_WRITE_ONE` là câu hướng dẫn cú pháp duy nhất cho mọi thông báo lỗi.

### 6.2 Ngày của daily note

`utils::daily_note_date`. Daily note mới được ghi kèm `date: "YYYY-MM-DD"` (`commands::nodes`). Note cũ chỉ có ngày
trong tiêu đề, đọc theo mẫu `dailyNoteFormat` đang dùng — đổi mẫu là mất ngày của mọi note trước đó. Nên
`migrate_daily_note_dates` (`commands::migration`) cấp `date:` một lần, qua đường migration im lặng không báo sync. Vì
mỗi máy tự chạy, hai máy phải ra cùng đáp án hoặc cùng bỏ qua: `date_from_title` chỉ nhận tiêu đề đọc lại đúng nguyên
văn theo mẫu (hoặc `YYYY-MM-DD`), từ chối năm hai chữ số, và từ chối khi đổi chỗ ngày–tháng ra một ngày hợp lệ khác
(`03/04/2026` bỏ qua, `25/04/2026` nhận). `with_date` chèn dòng `date:` vào frontmatter, không đụng note đã có.

---

## 7. Gộp, độ lớn, đường đời

### 7.1 Gộp (`fold.rs`)

Một daily note là cái hộp đựng chuyện của một ngày; một tấm ảnh là bằng chứng của một chuyện. `fold::fold_days` chạy
cuối mỗi catch-up:

1. Xoá mọi dấu gộp (idempotent).
2. Mỗi event có thể làm chủ nhận `container_node` = daily note cùng ngày.
3. Daily note của một ngày có event khác thì `folded_into` = event đó (hẹp nhất, lớn nhất). Ngày **chỉ** có note và
   ảnh thì note giữ dòng của nó, để ngày đã viết vẫn ở lại trên dải.
4. Mỗi ảnh (`kind = 'media'`) gắn vào event lớn nhất còn đứng trong ngày của nó, thành link `evidence`, và bị gộp.
   Không có gì khác trong ngày thì ảnh tự đứng.
5. `resize`: tính lại độ lớn mọi hàng, vì số bằng chứng đã đổi.

Event làm chủ được phải: `shape` thuộc `Shape::hosting_list()` (không phải phông nền như công việc, quan hệ, sinh
nhật), `precision` là `day` hoặc `range`, và dài không quá `LONGEST_HOST_DAYS` = 31 ngày. Khớp theo chồng lấn, nên
ảnh ngày thứ ba của chuyến đi ba ngày tìm được chuyến đi. Đề xuất không làm chủ và không bị gộp.

**Gộp là đánh dấu, không phải xoá**: hàng gộp vẫn trong bảng. Xoá thì catch-up tăng dần không dựng lại, ngày có chữ
viết mất vĩnh viễn khi event kia bị xoá, và thư viện ảnh trống. Tắt gộp bằng `{ "fold": false }` trong
`Timeline/timeline.json`; bản sao ở `meta.fold_days` vì `derive` chạy không cầm đường dẫn vault.

### 7.2 Độ lớn (`magnitude.rs`)

Không có làn đời sống/công việc/hành chính; thứ phân biệt đám cưới với bữa trưa là độ lớn. Tính lúc dựng index, chỉ
từ lõi (`Signals`: khoảng, số `with`, số `evidence`, tiêu đề, `source`) — kiểu dữ liệu không cho `props` chạm tới:

```
1 + 0.9·ln(1+ngày) + 1.2·ln(1+người) + 0.6·ln(1+bằng chứng) + 0.5·ln(1+số chữ tiêu đề) + tay
```

`ngày` có trần `LONGEST` = 3650 (việc chưa kết thúc chạy tới năm 9999). `tay` = 1.0 cho `source = 'user'`, 0.3 cho
`extract`, 0 cho `derived`. Trọng số là phỏng đoán; test giữ **thứ tự** trên một tập dựng tay, không giữ con số.
**Lớn không phải là quan trọng**: một dòng mười chữ có thể là điều nặng nhất năm. Truy vấn đọc độ lớn qua
`magnitude:` và sắp xếp (xem [`../query-grammar.md`](../query-grammar.md)).

### 7.3 Đường đời (`presence.rs`)

Một người, một nơi, một hệ thống có những **quãng** họ có mặt trong đời, suy từ mọi event nêu họ ở bất kỳ vai nào và
event chính node đó ngụ ý. Quan hệ không còn là một loại cạnh có ngày mà là hai đường đời chạy sát nhau. 
`presence::merge(spans, today)` gộp các khoảng thành quãng; im hơn `GAP_DAYS` = 180 ngày thì cắt đôi; không gì chạy
quá hôm nay (việc còn đang làm giữ đầu mở `9999-12-31`); ngày tương lai và chữ không đọc được bị bỏ. Đối tượng không
event nào nhắc thì không có quãng nào — không rỗng, không đoán.

Tính lúc hỏi, không lưu bảng: `timeline_presence(node_id)` gọi `store.about` rồi `merge`. `Worldline.vue` vẽ nó trong
tab Timeline của trang người.

---

## 8. Hai cửa vào

Moment chỉ vào dòng thời gian qua hai cửa, và cả hai ghi cùng một thứ: một file `Moments/<uuid>.md`.

### 8.1 Tự ghi

`EventCompose.vue`: một form bốn ô (tiêu đề, khi nào, với ai, ở đâu), luôn sửa được. Có model thì thêm một dòng để gõ
(*"hôm qua ăn trưa với Khánh ở Kim Mã"*): `timeline_read_line` dựng một túi một khối (`reader::bag_of_line`, khối
loại `quickcap`, ngày khung hôm nay) và đọc nó qua **cùng lời dặn, cùng khuôn, cùng cửa kiểm** với bộ đọc (§9),
rồi trả `ComposedView` để điền form. Không model, hoặc model không ở trên máy mà vault chưa `allow_cloud`, thì form
vẫn dùng được, chỉ không tự điền.

`timeline_write_event` → `write_event_inner`: ghi moment `origin: manual`, không `source`. Mỗi người trong `with`
có ngày không ở tương lai được cập nhật `last_contacted` trong note của họ, như form interaction của People.

### 8.2 Duyệt đề xuất

`ExtractTray.vue` (màn hình riêng trong Nexus) → `timeline_extract_review(item_id, accept, node_id, edits, assigned)`:

- **Bỏ**: ghi `Decision { decision: "declined" }` vào `Timeline/reviews/<device>.json`. Không máy nào đề xuất lại.
- **Giữ** một đề xuất mới:
  1. `extract::as_kept(proposal, Edits)` áp những gì người dùng sửa (tiêu đề, từ/đến, độ chính xác, giờ, người, nơi,
     loại, số tiền, chủ đề) và trả danh sách trường vào `hand`. Tiêu đề rỗng bị từ chối. **Câu trích không sửa
     được**: nó là bằng chứng.
  2. Note nguồn phải còn và còn chứa câu trích (`still_reads_as_read`), trừ khi nguồn là hội thoại `Syn/`.
  3. `moments::write` với `moment_entry_with(item, hand)` và `source { node, quote, block }`.
- **Giữ** một đề xuất sửa (§9.10): `changed` → `moments::apply` (không đụng `hand`, làm mới `source`); `retracted`
  hoặc `gone` → chuyển moment vào thùng rác.
- Rồi `learn_from` (§10) và ghi `Decision { decision: "accepted" }`.

Quyết định của mọi máy được đọc bằng `extract::reviewed`: cùng một đề xuất thì quyết định có `at` mới nhất thắng.

### 8.3 Sửa và xoá moment đã giữ

Bấm một moment trên dòng thời gian mở `MomentSheet.vue`: `timeline_moment(path)` đọc từ cache của vault (không từ
index), trả `MomentDetail` kèm danh sách loại và danh bạ. `timeline_moment_write(path, Edits)` → `moments::edit`:
mọi trường người dùng đổi vào `hand`. Câu trích và note nguồn chỉ xem, không sửa. `timeline_moment_delete(path)`
chuyển file vào thùng rác của vault (`commands::trash::apply_trash`), có Undo.

---

## 9. Bộ đọc

`timeline::reader` (đọc), `timeline::blocks` (khối), `timeline::extract` (cấu hình, file tháng, quyết định, hàng đợi).
Đơn vị đọc là **khối**, không phải file; mỗi khối được xếp vào **ngày nó kể về**; mỗi ngày là **một lần gọi model**.
`extract::EXTRACTOR_VERSION` = 3.

### 9.1 Cấu hình và cửa gửi đi

`Timeline/extract.json`, `extract::Config`, sync:

| Khoá | Mặc định | Nghĩa |
| --- | --- | --- |
| `enabled` | `false` | đọc tắt cho tới khi chủ vault bật |
| `allow_cloud` | `false` | cho phép model không chạy trên máy này đọc note |
| `model`, `provider` | trống | model đọc riêng; trống thì dùng của Syn (`extract::reader`) |
| `folders`, `tags` | `[]` | loại node khác cũng được đọc nếu nằm trong thư mục / có tag này |
| `conversations` | `false` | đọc lượt `user` trong `Syn/*.json` |
| `categories` | `[]` | loại moment của vault; trống thì `reader::DEFAULT_CATEGORIES` |
| (còn lại) | | giữ nguyên, kể cả `metadata` của sync |

Danh sách loại: `meal, spending, meeting, work, health, trip, family, feeling, thought, milestone, other`.
`Config::categories` cắt trắng, chữ thường, bỏ trùng và luôn có `other`; model bị ép vào đúng danh sách đó, loại lạ
thành `other`. Sửa danh sách ở màn duyệt (thêm ngay tại ô chọn) hoặc trong cài đặt (`timelineReading.ts`:
`withKind`, `saveKinds`).

Cửa gửi đi: model đọc nhật ký mà không chạy trên máy này (`media::runs_here`) thì vault phải bật `allow_cloud`. Cặp
`model` + `provider` riêng tồn tại để nhật ký có thể đọc bằng model trên máy trong khi trợ lý thường ngày vẫn dùng
model khác — câu hỏi gửi Syn không đổi gì khi bật đọc. Syn bị tắt thì bộ đọc cũng không chạy.

### 9.2 Đọc gì

`extract::wanted(node_type, properties, id, config)`:

- Không bao giờ (`extract::never`): `syn_*`, `finance_*`, `pdf_*`, `whiteboard`, `filter`, `view`, `schema`,
  `canvas`, `json`, `file`, `project`, `moment`.
- `timeline: false` trong frontmatter luôn chặn; `timeline: true` luôn cho.
- Luôn đọc: `note`, `interaction`, `person`, `quickcap`, `event`, `task`.
- Loại khác: chỉ khi nằm dưới một `folders` hoặc có một `tags`.
- Hội thoại Syn (`conversations: true`): `extract::conversation_days` lấy lượt `user` theo ngày, khoá
  `Syn/<file>#<ngày>`. Không bao giờ đọc lời Syn, vì đó là phỏng đoán của trợ lý chứ không phải ký ức của người.

`extract::recorded` cho ngày của node: `date` (note, interaction), `start_at`/`event_date` (event), `completed_at`
(task — task còn mở là kế hoạch, không có ngày), còn lại là ngày tạo file.

### 9.3 Khối (`blocks.rs`)

- `split(body)` dùng `pulldown_cmark`: đoạn văn, mỗi mục danh sách cấp 1 kèm các dòng con, bảng, trích dẫn, HTML
  (toggle) là một khối; tiêu đề mục là nhãn `heading` cho khối bên dưới; khối code bị bỏ. Khối ngắn hơn `SHORTEST`
  = 6 ký tự hoặc chứa một "từ" dài hơn `LONGEST_WORD` = 200 ký tự (ảnh base64 dán vào) bị bỏ.
- `of_title(title)`: tên của task và lịch hẹn (kèm giờ, `title_with_time`) là một khối `from_title`, vì chúng thường
  không có thân.
- `plain(text)` bỏ markup (link thành nhãn, `[[đích|nhãn]]`, thẻ HTML, dấu danh sách, `**`, `~~`, `` ` ``) và trả kèm
  bản đồ vị trí về bản gốc. Model đọc bản trơn; câu trích được kiểm trên bản trơn và bôi vàng trên bản gốc.
- `key(text)`: blake3 (24 hex) của chữ đã gộp khoảng trắng và chữ thường. Thêm in đậm không đổi khối.
- `similar(a, b)`: Dice trên túi từ. `SAME_BLOCK` = 0.8: giống một khối cũ của **cùng note** từ 80% là khối cũ bị sửa,
  không đọc lại.
- `History::of(loro_doc)`: đi qua mọi phiên bản trong lịch sử Loro của note, ghi lần đầu mỗi khối xuất hiện
  (`first`, unix ms), chữ của mọi khối từng có (`text`), và lúc lịch sử bắt đầu (`began`). Thay đổi không có tem giờ
  thì ít nhất cũ bằng thay đổi có tem đầu tiên.

### 9.4 Ngày khung

Mỗi khối có một **ngày khung**: ngày "hôm nay / hôm qua" trong khối nghĩa là gì, và là túi nó vào (`reader::source`):

1. Node có ngày của riêng nó — note hay interaction có `date` (daily note), event, task đã xong — và quickcap: ngày
   đó (`recorded`), dù gõ muộn bao lâu.
2. Node khác (note không có `date`, trang người…): ngày khối xuất hiện lần đầu trong lịch sử Loro.
3. Khối có từ lúc lịch sử bắt đầu, hoặc không có lịch sử: ngày tạo file, gắn cờ **ước lượng**.

Ngày khung không bao giờ sau hôm nay. Khối ước lượng làm đề xuất kém chắc hơn (§9.7).

### 9.5 Đã đọc chưa

`reader::Read::so_far` đọc `extract_runs`: khối đã đọc bởi bộ đọc này (theo `blocks`), vân tay cả note và lúc đọc của
bộ đọc cũ đọc nguyên file, và moment đã hỏi (§9.10). `standing(source, block, read)`:

- `Read`: hash khối đã đọc, hoặc khối là bản sửa (≥ 0.8) của một khối cũ đã đọc trong lịch sử của chính note đó.
- `ReadBefore`: chỉ bộ đọc trước (đọc nguyên note) đã đọc — note còn nguyên vân tay, hoặc khối đã có trước lần đọc đó.
- `New`.

Ghi theo khối nên sửa một chỗ khác trong note không gửi cả note đi đọc lại, và note dời thư mục không bị đọc lại.
Lịch sử Loro là cần thiết cho mọi loại note, kể cả note một ngày: `standing` dùng nó để nhận bản sửa.

### 9.6 Túi ngày và lời nhắn

`reader::plan` gom khối `New` theo ngày khung thành `Plan.pending`, khối `ReadBefore` thành `Plan.old_version`, mới
nhất trước. `bags_of` cắt một ngày thành nhiều lần gọi khi chữ vượt `MOST_READ` = 6000 ký tự (khoá túi
`2026-07-21#2`); một khối dài hơn `MOST_BLOCK` = 2000 bị cắt. Thứ tự trong túi: chữ người viết trước, lịch hẹn rồi
task sau (`told_by`).

Mỗi `Bag` mang:

- khối **đọc** (`b1`, `b2`…, nhãn: tiêu đề note › tiêu đề mục · loại như `task, finished`, `calendar`,
  `quick note`, `written to the assistant`);
- khối **ngữ cảnh** (`x1`…): 2 khối trước và 1 khối sau mỗi khối đọc, tối đa 3000 ký tự, chỉ để hiểu;
- danh bạ của túi (`p1`…, tối đa 40, người nhà luôn có, §10); người viết;
- tiêu đề moment đã giữ ngày đó (`reader::days`), để không đề xuất lại;
- tối đa 20 lần sửa gần nhất (§10) và danh sách loại của vault;
- `hash`: blake3 của khoá túi và hash các khối, dùng làm khoá lần đọc và khoá lỗi.

Lời dặn cố định `reader::INSTRUCTIONS` (system, tiếng Anh, sáu ví dụ tiếng Việt): một moment là chuyện **đã xảy ra**,
người viết **tham gia hoặc bị ảnh hưởng trực tiếp**, **đặt được vào một ngày hay một quãng**, và **đáng thấy lại**; không
phải kế hoạch, kiến thức, chuyện người khác kể lại (trừ gia đình), chữ chép từ nơi khác, khối CONTEXT, hay thứ đã có
ở ALREADY KEPT; thường ngày không chi tiết thì bỏ, có chi tiết (với ai, ở đâu, bao nhiêu tiền) thì giữ; một moment
là một việc với một nhóm người ở một lúc; task và câu cùng nghĩa là một moment (`also`); `{"moments": []}` là câu trả
lời tốt. `reader::message(bag)` dựng user message: `WRITER`, `DAY` (kèm thứ), `KINDS`, `PEOPLE`,
`CORRECTIONS THE WRITER MADE BEFORE`, `ALREADY KEPT THIS DAY`, rồi các khối `[b1 · READ]` và `[x1 · CONTEXT]`.

Khuôn trả về `reader::schema(categories)`: `moments[]` với `title`, `date`, `date_to`, `ongoing`, `precision`
(`day|week|month|year`), `time`, `date_basis` (`explicit|relative|the_day|inferred`), `people[] {ref|name}`, `place`,
`about[]`, `category` (enum của vault), `amount {value, unit}`, `quote {source, text}`, `also[]`. Gửi qua
`ChatRequest.json_schema`, `temperature: 0`; provider từ chối trường đó thì hỏi lại một lần không khuôn. `parse_reply`
lấy đoạn từ `{` đầu tới `}` cuối; không phải JSON thì lần đọc thất bại.

### 9.7 Kiểm câu trả lời

`reader::settle(bag, raw, directory, model)` cho từng moment, theo thứ tự; mỗi cửa đếm vào `extract::Dropped` và giữ
nguyên văn mục bị loại:

| Cửa | Loại khi |
| --- | --- |
| `untitled` | không có tiêu đề |
| `no_quote` | `quote.source` không phải một khối READ, hoặc câu trích không có trong khối (`extract::find_quote`: nguyên văn, rồi trên bản trơn, rồi bỏ qua khoảng trắng và hoa thường; dưới 4 ký tự là không có) |
| `undated` | `date` không đọc được |
| `not_yet` | bắt đầu sau ngày khung: kế hoạch |
| `repeated` | trùng tiêu đề một moment đã giữ ngày đó, hoặc trùng tiêu đề và ngày với một mục khác trong cùng câu trả lời |

Qua cửa thì: quãng `ongoing` chạy tới ngày khung, quãng khác bị cắt ở ngày khung (`extract::up_to`); `precision:
week` là bảy ngày từ `date`. Người: `ref` tra trong danh bạ của túi, `name` tra `Directory::find` (chỉ khi khớp đúng
một người); người viết bị bỏ; tên không ghép được giữ nguyên ở `payload.names`. `category` lạ thành `other`; `time`
chuẩn hoá `HH:MM`; `about` tối đa ba; `also` đổi mã khối thành node. **Độ chắc do app tính**, không do model: bắt đầu
1.0, trừ 0.2 nếu câu trích chỉ khớp sau khi bỏ khoảng trắng/hoa thường, 0.4 nếu `inferred`, 0.1 nếu `relative`, 0.2
nếu ngày khung ước lượng, 0.05 mỗi tên không ghép được. Chỉ dùng để sắp thứ tự duyệt, không dùng để loại. Id đề xuất
= `x` + 20 hex đầu của blake3(`bag.hash`, version, thứ tự).

`extract::Extracted` (một đề xuất): `id, kind, happened_from, happened_to, precision, recorded` (ngày khung), `source`,
`evidence[] {node, hash (khối), span}`, `extractor {version, model}`, `confidence`, `payload {title, people, names,
place, quote, category, amount, about, time, date_basis, also}`, `superseded_by`, và cho đề xuất sửa `about_moment`,
`verdict`.

Mỗi mục bị loại được ghi vào `extract_drops` (`remember_drops`), chỉ trên máy đã đọc; lần đọc mới của một túi thay
lần cũ. Chưa có màn hình xem; đọc bằng SQL.

### 9.8 Ghi kết quả: file tháng

`Timeline/<YYYY>/<YYYY-MM>.<device>.json`, `extract::MonthFile`:

```json
{ "format": 1, "month": "2026-07", "device": "<device id>",
  "items":      [ /* Extracted, xếp theo tháng của happened_from */ ],
  "sources":    [ { "node": "day:2026-07-21", "hash": "…", "version": 3, "model": "…", "at": "…",
                    "items": ["x…"], "dropped": 2, "chars": 1830, "ms": 4200, "blocks": ["<hash>", "…"] } ],
  "surrogates": [ /* §12 */ ],
  "metadata": { "updated_at": "…" } }
```

`extract::record` ghi đề xuất vào tháng chúng xảy ra **trước**, rồi bản ghi lần đọc vào tháng đọc — lần đọc đứt giữa
chừng sẽ được đọc lại chứ không bị ghi là xong mà không có gì. Một máy chỉ ghi file của mình, nên sync không bao giờ
phải hoà. Máy khác thấy khối đã được ai đó đọc thì không đọc lại (test sync
`what_one_device_read_from_a_note_is_not_read_again_on_another`).

`extract::load` đưa file tháng vào `timeline.db`: chỉ đọc file có hash đổi; mỗi đề xuất thành một hàng `events`
`source = 'extract'`, id `<item>@<file>` (hai bản sao của một đề xuất từ hai file không xoá lẫn nhau), toàn bộ JSON ở
cột `evidence`, link `with`, `evidence`, `where`; `sources` thành `extract_runs`; `surrogates` thành
`media_surrogates`. Quyết định cũ có kèm `moment` (moment giữ từ hội thoại trước khi moment thành file) được nạp lại
thành hàng `source = 'user'`, `time_source = 'review'`.

### 9.9 Hàng đợi đề xuất

`extract::proposals(conn, note, decided, title_of)` → `Proposal[]` cho màn duyệt. Lấy mọi mục của mọi lần đọc, bỏ:
mục đã có quyết định; mục mà một lần đọc mới hơn của cùng khối đã thay (đọc nguyên note: lần đọc khớp vân tay hiện
tại, hoặc khối của nó đã được đọc lại); mục mà note nguồn đã mất (trừ hội thoại và đề xuất sửa); mục trùng tiêu đề +
ngày hoặc trùng câu trích với một mục đã quyết (`same_moment_keys`). Note dời chỗ được tìm lại theo câu trích
(`FindNote`). Câu trích không còn trong note thì đề xuất ở lại, gắn `stale`, và nút Giữ khoá. Bỏ trùng theo id, sắp
mới nhất trước rồi chắc nhất trước.

`timeline_extract_status` trả cấu hình, loại, provider, model, có chạy trên máy không, file tháng không đọc được,
hàng đợi, danh bạ, và `MomentView` của các moment đang có đề xuất sửa. Nó không dựng kế hoạch đọc.

### 9.10 Khi nguồn của moment đã giữ đổi

Moment đã giữ là quyết định của người; nguồn là bằng chứng. App không âm thầm sửa quyết định, nhưng cũng không im khi
bằng chứng đổi. `reader::changes(sources, kept, read, directory)` cho mỗi moment có `source.node` và `source.quote`:

| Nguồn hiện nay | `Became` | Hỏi model? |
| --- | --- | --- |
| khối `source.block` còn nguyên (hoặc, không có `block`, câu trích còn trong một khối) | — | không, im lặng |
| có khối giống câu trích ≥ `STILL_THE_SAME_WORDS` = 0.4 | `Edited(khối đó)` | có |
| không khối nào giống | `Retracted` | không |
| note không còn | `NoteGone` | không |

`read_change` gửi `ABOUT_A_CHANGE` cùng moment hiện tại và khối mới; model trả `unchanged`, `changed` (kèm moment đã
sửa) hoặc `retracted`. `changed`, `retracted`, `gone` thành một đề xuất có `about_moment` và `verdict` trong hàng đợi:
`changed` hiện chênh lệch từng trường (Áp dụng / Giữ nguyên), hai loại kia hiện Giữ moment / Xoá moment. Trường trong
`hand` không bao giờ bị đề nghị đổi. Mỗi trạng thái của nguồn chỉ hỏi một lần: lần hỏi được ghi vào `sources` với
`node = moment:<path>` và `hash` của trạng thái; sửa tiếp là trạng thái mới.

### 9.11 Chạy

`timeline_extract_run(scope, auto, limit)`:

- Cửa chung: `enabled`; Syn bật; model chạy trên máy hoặc `allow_cloud`; có model; không lần chạy nào khác đang chạy
  (`EXTRACTING`). Chạy tự động thì im lặng bỏ qua (`skipped`: `off`, `phone`, `syn_off`, `cloud`, `no_model`,
  `running`, `scope`); chạy tay thì báo lỗi nói vì sao.
- Tự động (`App.vue` `readNotesInBackground`, desktop): sau lần quét vault lúc mở, và 30 giây sau mỗi đợt file đổi, tối
  đa mỗi 10 phút một lần; `scope: new`; chỉ note để yên `SETTLE_MINUTES` = 120 phút; tối đa `AUTO_LIMIT` = 10 túi;
  túi lỗi liên tiếp nghỉ nửa giờ, nhân đôi, tối đa một ngày (`extract::backoff`, chỉ trong tiến trình). Rồi tới
  `timeline_media_run`.
- Bằng tay (Cài đặt → Timeline): `new`, `old` (khối chỉ bộ đọc cũ đã đọc), `all`; `stale` không còn gì để làm vì sửa
  là khối mới.
- Moment có nguồn đổi được hỏi trước, trong cùng hạn mức. `reader::read_all` ghi từng túi ngay khi đọc xong, nên
  dừng giữa chừng mất nhiều nhất một túi.
- Trước khi chạy, `move_legacy_corrections` chuyển bảng `reader_corrections` cũ trong `timeline.db` vào vault.

`timeline_reading_left` trả số ngày còn chưa đọc mà **không mở note nào** (`reader::left_to_read`): ngày có chữ
(`recorded` + `length(content)` của node được đọc) trừ ngày đã có lần đọc `day:<ngày>` ở phiên bản hiện tại. Nó là con
số đang chờ, không phải lời hứa: ngày đọc dở tính là đã đọc, và note tính vào ngày nó nói về trong khi kế hoạch thật
có thể rải một note ra nhiều ngày. Kế hoạch đầy đủ chỉ dựng khi bấm Đọc. `extract::estimate_ms` ước thời gian từ
`chars`/`ms` đã đo trên máy này (từ 2000 ký tự trở lên), không thì đoán chậm: 12 ms/ký tự cho model trên máy, 3 cho
cloud.

### 9.12 Đập đi xây lại

`timeline::reset`, từ ô đỏ cuối Cài đặt → Timeline, hai lần bấm. `timeline_reset_plan` đếm trước: moment, đề xuất, lần
đọc, quyết định, file tháng, bản thế chỗ. `timeline_reset(expect_moments)` từ chối nếu số moment đã khác số người dùng
được cho xem. Rồi: mọi `Moments/*.md` và mọi `Timeline/reviews/*.json` vào thùng rác của vault; mỗi file tháng được
ghi lại không còn `items` và `sources` nhưng giữ `surrogates` (`extract::forget_readings`); xoá `events`,
`event_links`, `extract_runs`, `extract_drops`, `month_files`, `node_sources`; nạp lại. Giữ nguyên: note, người, task,
`Timeline/extract.json`, `Timeline/ledger/`, `Timeline/corrections/`. `TimelineSettings` phát `timeline:changed` trên
event bus để Nexus nạp lại.

---

## 10. Người: danh bạ và học từ lần sửa

`reader::Directory::read(db)`: mọi node `type: person`.

- Danh tính: `stable_id`, không có thì đường dẫn. Tên: tiêu đề.
- Bí danh: `nickname`, `display_name`, `custom_display`, `aliases`; cộng chữ cuối của tên nhiều chữ (tên gọi tiếng
  Việt) khi không ai khác có cùng chữ đó.
- `relationship_type` có một từ trong `FAMILY` (`bố`, `mẹ`, `con`, `vợ`, `anh`, `chị`…) → người nhà: luôn có trong
  danh bạ của túi, vì họ được gọi bằng vai ("mẹ", "con") nhiều như bằng tên.
- `is_owner: true` → người viết: không bao giờ là người tham gia; "tôi / mình / tao / tớ" cũng vậy.
- `in_text(text)`: người nhà cộng người có tên hoặc bí danh xuất hiện nguyên từ trong túi, tối đa 40.
- `find(name)`: bỏ kính ngữ (`anh`, `chị`, `em`, `cô`, `chú`, `sếp`…) rồi khớp; hai người cùng khớp thì không chọn ai.

Học từ lần sửa (`commands::timeline::learn_from`), sau khi giữ:

- Gán một tên cho ai đó trong màn duyệt (`assigned`) → tên đó thêm vào `aliases` trong note của người đó, nên lần sau
  bộ đọc tự ghép.
- Đổi tiêu đề hay loại, hoặc gán tên → một `reader::Correction { field, before, after }` (`title`, `category`,
  `person`) vào `Timeline/corrections/<device>.json` (tầng 2, mỗi máy giữ 100 mục). Mỗi lần đọc nhận 20 mục mới nhất
  của mọi máy dưới `CORRECTIONS THE WRITER MADE BEFORE`. Reset không xoá chúng.

---

## 11. Sổ bằng chứng

`timeline::ledger`. Ký ức sửa được; bằng chứng thì không. Sổ **phát hiện** thay đổi, không **chặn**: file vẫn là của
người dùng. Nó tăng giá trị làm bằng chứng, không đảm bảo giá trị pháp lý.

- `Timeline/ledger/<device>/<YYYY-MM>.json`: một chuỗi mỗi máy, ghi thêm theo thứ tự (`format`, `device`, `month`,
  `entries`, khoá lạ giữ nguyên). Một máy một chuỗi nên sync không phải hoà.
- `LedgerEntry`: `seq` (liên tục qua mọi tháng), `at`, `path`, `change` (`recorded` | `changed` | `removed`), `hash`,
  `size`, `prev` (vân tay entry trước; entry đầu là `genesis:<device>`), `entry` (blake3 của mọi trường kể cả `prev`).
  Sửa hay xoá một entry làm gãy mọi entry sau.
- Vân tay: file `.md` lấy **thân, không lấy frontmatter**, vì app tự ghi lại frontmatter (`updated_at`, id khi sync,
  tag, ghim) và những thứ đó không đổi điều được viết; file khác lấy nguyên byte. Bỏ qua sổ sách của app
  (`is_bookkeeping`: file timeline, `Syn/`, `Feeds/state/`).
- `sweep(conn, vault, device, now)`: so với `ledger_stat` (size, mtime, hash đã biết), chỉ băm file đổi, ghi entry.
  Gọi qua `ledger_sweep` từ `App.vue` sau lần quét lúc mở và 30 giây sau mỗi đợt file đổi, trên kết nối riêng
  (`LedgerDb`) tới cùng `timeline.db` để lần quét đầu dài không giữ khoá timeline.
- `verify` kiểm mọi chuỗi; `ledger_tip` nhớ chỗ mỗi chuỗi kết thúc lần trước, nên chuỗi bị cắt đuôi cũng bị bắt.
  `history_with(path)` → `FileHistory` (`recorded`, `first_recorded_at`, `times_changed`, `changed_since_record`,
  `trusted`), hiện trong `LedgerNote.vue` ở lịch sử note qua `ledger_history`.
- Giới hạn: không phát hiện được một chuỗi bị viết lại nhất quán từ entry đầu bởi người giữ vault; cần neo vân tay
  chuỗi ra ngoài vault (§17).

Test sync `two_devices_keep_their_own_ledgers_and_meet_without_a_conflict` (`sync/scenarios.rs`): hai máy ghi sổ cùng
tháng, sync, không có file conflict, cả hai chuỗi nguyên vẹn, và việc sync cấp id cho note không bị tính là sửa.

---

## 12. Bản thế chỗ của ảnh và ghi âm

`timeline::media`. Ghi âm có transcript kèm mốc giờ, ảnh có một hai câu caption — thứ làm chúng tìm được, Syn đọc
được, và hiện được trên máy không giữ file. Chúng **không phải bằng chứng** (model có thể sai; vân tay byte trong id
`Files/<blake3>.md` mới là bằng chứng) và không phải bản sao byte.

- `Timeline/media.json` (`media::Config`) bật từng loại. Chỉ trên desktop (`refuse_on_phone`). Transcript gửi tới
  một server phiên âm kiểu OpenAI (`/v1/audio/transcriptions`) mà **địa chỉ phải là chính máy này**
  (`is_loopback`); caption chỉ qua Ollama trên máy. Không thêm thư viện nào.
- Giới hạn: âm thanh `AUDIO_EXTENSIONS` ≤ 50 MB, ảnh `jpg/jpeg/png/webp` ≤ 12 MB; mỗi lượt tự động tối đa
  `AUTO_LIMIT` = 4 file. `SURROGATE_VERSION` = 1.
- `Surrogate` được ghi vào `surrogates` của file tháng lúc làm (`extract::record_surrogate`), nạp vào
  `media_surrogates`, rồi `mirror_into_search` đưa chữ vào chỗ tìm file đọc (`mirrored`).
- Prompt caption dặn không nói ai là ai. Không nhận diện khuôn mặt (§1.4).
- Giao diện: `MediaSurrogates.vue` trong Cài đặt → Timeline (`timeline_media_status`, `_configure`, `_run`).

---

## 13. Syn thấy gì

### 13.1 Câu hỏi về thời gian

`timeline::asked`. Câu hỏi nêu một thời gian thì harness tra timeline **trước** khi hỏi model, không chờ model nhớ ra
mà gọi tool. Việc nhận ra không dùng model.

`span_in(question, today) -> Option<Asked { span, phrase }>`: chữ thường, thử lần lượt `RULES`:

- ngày viết ra: `2016-05-14`, `14/5/2016` (ngày trước tháng, kiểu Việt), `ngày 14 tháng 5 năm 2016`;
- tháng: `tháng 5/2016`, `5/2016`, `2016-05`, `May 2016`;
- đếm lùi: `3 năm trước`, `hai tháng trước`, `5 tuần trước`, `10 ngày trước`, `two years ago` (số chữ tiếng Việt có
  và không dấu; `năm` cũng là năm);
- `năm 2019`, `in 2019`; `hôm kia`, `hôm qua`, `tuần trước`, `tuần này`, `tháng trước`, `tháng này` (mùng 1 tới hôm
  nay), `năm ngoái`, `năm nay`; `dạo này`, `gần đây`, `recently` (30 ngày gần nhất);
- năm trần chỉ khi có từ chỉ thời gian đứng trước (`hồi`, `từ`, `trong`, `khoảng`, `since`…) hoặc nằm cuối câu, và
  không sau năm nay — để "ngân sách 2000 đô" không thành năm 2000.

Không đọc: câu có `mấy / vài / nhiều năm…` (`VAGUE`), và thời gian không có mốc (`hồi đó`, `dạo ấy`): đoán một khoảng
còn tệ hơn không tra. Mọi khoảng cắt ở hôm nay.

`commands::syn` (lúc dựng prompt chat): `span_in` → `catch_up_in` → `store.query(span)` (khoá timeline trước cache)
→ `store::names_in` → `asked::block`. Khối có dạng:

```
=== FROM THE TIMELINE: "tháng 5/2016", 2016-05-01 to 2016-05-31 ===
<lời dặn: đây là mọi thứ vault ghi cho những ngày này; ngắn hay rỗng thì nói thẳng; trích bằng [[Title]]>
- 2016-05-14 · happened · [[Đám cưới Tuấn]] · with Tuấn, Lan · at Hải Phòng
- 2016-05-01 → now · job · [[Network Engineer · MDP]]
…and 12 more. The `timeline` tool with this range lists them, sixty at a time.
=== END TIMELINE ===
```

Tối đa `SHOWN` = 40 dòng, lấy theo thứ tự của store (hẹp nhất trước) rồi mới sắp theo ngày, để năm chục mối quan hệ
kéo dài không đẩy chuyện của chính những ngày được hỏi ra ngoài. Khối gồm cả fact (note, task xong, việc làm, quan hệ,
ảnh), không chỉ moment; đề xuất chưa giữ thì không. `without_locked` bỏ event từ note hay app bị khoá bằng PIN và
link nêu tên chúng (`syn::locks`), ngay trong `block`, nên không dựng được khối có chúng.

### 13.2 Công cụ `timeline`

`syn::tools::tool_timeline` là cửa cho thời gian câu hỏi không nêu: `when` (cú pháp `when::parse`, hoặc chữ thường
qua `span_in`), `about` (node hoặc tiêu đề đúng của một người, qua `store.about`), `offset`; 60 dòng mỗi trang, mỗi
dòng có `with`/`where` đã đổi thành tên. Cùng bộ lọc khoá như khối.

### 13.3 Syn kể lại

`syn::narrative`, lệnh `syn_narrate_person(person_id)`, `SynNarrative.vue` trên trang tổng quan của người. Syn kể,
nhưng không phải là nguồn; một ký ức bịa ra tệ hơn một khoảng trống.

- `sources_for(items, interactions, names)`: event từ `store.about` (trừ interaction) cộng note interaction (kèm tối
  đa 280 ký tự điều đã nói), đánh số từ cũ tới mới, giữ `MAX_SOURCES` = 40 bản ghi mới nhất; note khoá bằng PIN bị bỏ.
- `prompt`: chỉ dùng bản ghi đánh số, đặt số sau mỗi câu, không đoán cảm xúc, không khuyên, ba tới sáu câu.
  Family-safe áp ở đây vì prompt này không đi qua chỉ dẫn thường trực.
- `cited_sentences(reply, n)`: tách câu (biết viết tắt, số thập phân, ngoặc đóng), **xoá câu không trích số nào hoặc
  chỉ trích số không có**, đếm số câu bị xoá (`dropped`). Không còn câu nào thì không hiện gì.

`timeline::reflect` dùng cùng `cited_sentences` cho mẫu hình (§14.4).

---

## 14. Thứ app tự nói ra

Đo bằng số lần im đúng lúc, không bằng số câu nói ra. Ba thứ ở đây có lịch sử là panel riêng; nay phần lớn là truy vấn
trong ngôn ngữ của Nexus, và lớp đồng thuận nằm trong `VaultWords` (`commands::nexus`).

### 14.1 Hush ("đừng nhắc")

`timeline::quiet`. Hush nghĩa là **app không mở lời trước** — người đó vẫn tìm được, mở được, vẽ được; chỉ app thôi gõ
cửa về họ.

- `Subject`: `Person { who }` (đường dẫn hoặc danh tính, khớp cả hai), `Moment { node, day }` (note và ngày, vì id
  event đánh số lại mỗi lần note đổi), `Period { from, to }` (viết bằng `parse_written`), `Line { node, line }` (hash
  blake3 của câu, không chép câu: file hush sống lâu hơn note và không được là bản sao thứ hai của nhật ký).
- `Timeline/quiet/<uuid>.json`: `person` | `node`+`day` | `node`+`line` | `from`+`to`, `made`, `until` (ngày cuối còn
  hiệu lực, trống = mãi mãi), `metadata.updated_at`. Mỗi quyết định một file, vì hai máy hush hai người trong cùng
  một file sẽ làm mất một lời từ chối.
- Người có `died_on` đọc được là ngày thì tự động im, không ai phải khai (`Quiet::dead_people`).
- `Quiet::read` / `quiet::current` (cache theo chữ ký thư mục và số thay đổi của cache) tính hết hạn một lần lúc dựng.
- Kiểu dữ liệu giữ cửa: mọi thứ app định tự đưa ra là một `Nudge { day, node, people }`; màn hình chỉ nhận
  `Offered`, và `Offered` chỉ `quiet::allow` dựng được. `allow` loại nudge vào ngày bị hush, về moment bị hush, hoặc
  nêu bất kỳ người nào bị hush.
- `VaultWords::sentences_of` (nguồn câu cho `explode sentences`) bỏ ngày và moment bị hush **trước khi đọc** note, và
  bỏ câu bị hush; tối đa 3 câu mỗi note.

Test sync `two_devices_can_go_quiet_about_two_people_without_losing_one`: hai máy hush hai người, sync, cả hai còn;
gỡ một bên thì bên kia vẫn còn.

### 14.2 Ngày này, những năm trước

Luật "không nhắc hai lần trong một năm" giữ **bằng số học, không lưu gì**: chỉ đưa ra một thứ vào đúng ngày kỷ niệm
của ngày nó **bắt đầu**, và chỉ khi ngày đó biết chính xác (`TimelineStore::anniversaries`). Một quãng như cả năm
2009 không có ngày kỷ niệm. Ghi lại những gì đã hiện thì không thuộc tầng nào: để ở tầng 3 thì dựng lại index xong app
lặp lại, để ở tầng 2 thì mỗi lần mở là một lần ghi file.

`onthisday::sentences(content)` cắt văn xuôi của một note thành câu trích được: bỏ dòng ngắn hơn 12 ký tự, dòng bắt
đầu bằng ký hiệu markdown hay HTML (`# > | - * + \` ! [ <`, `---`) hoặc `http`, dòng kết thúc bằng `:` (câu dẫn vào
danh sách), và mảnh không có dấu kết câu mà ngắn hơn 40 ký tự (`stands_alone`). Câu dài hơn 220 ký tự bị **bỏ** chứ
không bị cắt, vì câu hiện ra phải khớp từng ký tự với vault. Nó là nguồn câu của
`explode sentences` (§14.1). `onthisday::look_back` (luật đầy đủ: bỏ ngày chỉ toàn task — `Shape::is_a_memory`; bỏ thứ
không trích được; qua `quiet::allow`; ở đây câu quá 220 ký tự được cắt và đánh dấu `…`, vì chỉ hiện một dòng của một ngày dài) hiện
không có lệnh nào gọi; cách tới được trong app là
truy vấn `same-day-as(today)` (xem [`../query-grammar.md`](../query-grammar.md)).

### 14.3 Khoảng lặng, một năm bằng chính lời mình

Đều là truy vấn (chi tiết ở [`../query-grammar.md`](../query-grammar.md)):

- **Khoảng lặng**: `seq gaps by with` (`pipeline::seq`) trả `who, times, first, last, span, quiet, longest`, với
  `quiet` đo tới **hôm nay**. Câu chỉ được đếm và nói ra con số: không khuyên nhắn tin, không đoán lý do.
- **Một năm bằng chính lời mình**: `moments when:this-year | explode sentences | ask 15`. `explode` gom câu qua
  `VaultWords` (đã lọc hush), thưa đều theo tháng thay vì lấy những câu đầu; `ask n` dùng giao thức của
  `timeline::year`: model nhận danh sách câu **đánh số** và trả lời **bằng số**; số không có trong danh sách bị bỏ,
  một số hai lần là một dòng, giữ thứ tự đã đưa. Khuôn trả lời không có chỗ cho văn xuôi, nên model tự viết một câu
  không phải lỗi có thể xảy ra. `ask` không có người trả tiền (`asker`) thì từ chối và nói giá (`Refusal::would_spend`).

### 14.4 Quyết định và chiêm nghiệm

`timeline::reflect`. Quyết định là note `type: decision` trong `Decisions/`: lý do ở thân; frontmatter có
`decided_on`, `expected`, `review_on`, `reviews: [{on, happened, outcome}]` với `outcome` là `as_expected`, `partly`,
`otherwise`. Fact: `decision` vào ngày quyết, `decision_review` mỗi lần nhìn lại (§5.1). Vào ngày `review_on`, nhắc
việc chung hỏi chuyện gì đã thật sự xảy ra (`calendar::reminders::plan_decision`), và hỏi lại mỗi tuần cho tới khi có
trả lời. `Timeline/reflect.json` tắt thì không hỏi ở đâu cả — desktop, điện thoại, Telegram — qua
`reflect::keep_if_on` (`chat_engine`, `calendar::scheduler`).

Mẫu hình (`groups`, `pattern_prompt`, `check_pattern`): chỉ giữa các quyết định chung tag, chỉ khi ít nhất
`MIN_CASES` = 3 đã được nhìn lại; mọi câu phải trích một quyết định, cả đoạn trích ít nhất ba, câu khuyên bị xoá.
Phần này hiện không có lệnh nào gọi (§17).

---

## 15. Giao diện

| Chỗ | Component | Lệnh |
| --- | --- | --- |
| Nexus, tab Timeline | `NexusApp.vue`, `EventsOverTime.vue`, `shared/views/overTime.ts` | `run_node_query` với `moments sort:-when limit:1000` |
| Nexus, ô tìm kiếm, tab Events | như trên | `run_node_query` (nguồn `moments`) |
| Nexus, huy hiệu đề xuất + màn duyệt | `NexusApp.vue`, `ExtractTray.vue` | `timeline_extract_status`, `timeline_reading_left`, `timeline_extract_review` |
| Ghi moment | `EventCompose.vue` | `timeline_read_line`, `timeline_write_event` |
| Mở moment | `MomentSheet.vue` | `timeline_moment`, `_write`, `_delete` |
| Cài đặt → Timeline | `TimelineSettings.vue` (tab `timeline` của `SettingsModal`, ẩn ở simple mode), `MediaSurrogates.vue` | `timeline_extract_status`, `_configure`, `_run`, `timeline_reading_left`, `timeline_reset_plan`, `timeline_reset`, `timeline_media_*` |
| People, tab Timeline | `TimelineTab.vue`, `Worldline.vue` | `timeline_about`, `timeline_presence` |
| People, tổng quan | `SynNarrative.vue` | `syn_narrate_person` |
| Note, lịch sử | `LedgerNote.vue` | `ledger_history` |
| Nền | `App.vue` | `ledger_sweep`, `timeline_extract_run` (auto), `timeline_media_run` (auto) |

- Biểu đồ và danh sách lọc theo **giao nhau** với khung đang xem (`within`, `outside`, `autoWindow`): quãng bắt đầu
  trước khung vẫn hiện. `autoWindow` chọn toàn bộ khi ít, một năm gần nhất khi nhiều. Quãng vẽ thành thanh ngang ở
  làn riêng trên cột, không cộng vào cột đếm; quãng chạy quá mép có mũi tên.
- Màn duyệt: nhóm theo ngày, mới nhất trước, nút *Giữ cả ngày* (bỏ qua đề xuất `stale` và đề xuất sửa); phím `j`/`k`
  đi lại, `Enter` giữ, `e` sửa, `x` bỏ, bỏ qua khi con trỏ trong ô nhập; nguồn đọc tại chỗ, câu trích bôi vàng;
  nhãn *ngày đoán* khi `date_basis = inferred`. Hàng đợi trống thì nói thẳng và chỉ sang cài đặt.
- Huy hiệu: hỏi `timeline_extract_status` sau `loadAllData`, không song song, rồi mới hỏi `timeline_reading_left`.
- `ExtractTray`, `MomentSheet`, `EventCompose` báo `changed` lên `NexusApp`, vốn là cha của chúng. Cài đặt không
  nằm trong cây đó, nên `TimelineSettings` phát `timeline:changed` trên event bus sau mỗi lượt đọc và sau reset
  (`MomentSheet` cũng phát khi Undo một lần xoá); `NexusApp` nghe và gọi `eventsChanged` (nạp lại dòng thời gian,
  câu trả lời đang mở, và huy hiệu).

---

## 16. Kiểm thử và eval

```bash
cd src-tauri
cargo test --lib timeline::                    # toàn bộ module, offline
cargo test --lib sync::scenarios               # gồm ledger hai máy, hush hai máy, đọc một lần
```

| Test | Gác gì |
| --- | --- |
| `timeline::asked::tests::which_questions_are_about_a_time` | nhận ra câu hỏi về thời gian trên bộ 24 câu có / 12 câu không: tra đúng (kể cả rộng hơn) ≥ 9/10, báo nhầm ≤ 2. Lần đo cuối: 23 đúng khoảng, 1 rộng hơn ("mùa hè năm ngoái" → cả năm), 2 báo nhầm ("iPhone 17 ra năm 2025…", "đọc hết feed tuần này…"). Chạy với `-- --nocapture` để in bảng |
| `asked::tests::a_count_in_words_or_a_vague_one_is_read_as_said`, `an_amount_is_not_a_year` | "hai năm trước", "mấy năm trước", "ngân sách 2000 đô" |
| `derive::tests::every_predicate_answers_exactly_what_its_list_used_to` | `Shape` tương đương các danh sách `kind` cũ trên mọi kind |
| `store::tests::the_timeline_outlives_the_cache_and_comes_back_without_it`, `a_rebuild_gives_the_same_timeline` | lời hứa §1.2 |
| `media::tests::nothing_in_the_app_detects_or_recognises_a_face` | §1.4 |

Chạy tay (`#[ignore]`), cần bản sao cache của vault thật; không test nào ghi vào vault:

```bash
cp "$HOME/Library/Application Support/com.synabit.app/vault_cache.db" /tmp/cache.db
# bộ đọc trên vault thật: chi phí kế hoạch, thời gian từng phần, và tập vàng (tốn tiền API)
SYN_EVAL_CACHE=/tmp/cache.db [SYN_EVAL_VAULT=…] cargo test --lib reader::tests::live -- --ignored --nocapture
#   what_the_real_vault_would_cost         số túi, khối, note, ký tự sẽ gửi; không gọi model
#   where_the_time_goes_asking_what_is_waiting  thời gian của load, sources (có/không lịch sử), plan, left_to_read
#   golden_days                            đọc 6 ngày vàng (SYN_EVAL_DAYS=… để đổi) bằng model thật, in đề xuất và mục bị loại kèm cửa
# Syn trả lời đúng khi đã có khối timeline (10 câu, 3 câu về khoảng trống; tốn tiền API; chưa có kết quả ghi lại)
cargo test --lib timeline::asked::tests::live -- --ignored --nocapture
# gộp không làm ngày nào có chữ viết rời dải
SYNABIT_CACHE=/tmp/cache.db cargo test --lib store::tests::on_a_real_vault_folding_keeps_every_day_that_has_writing -- --ignored --nocapture
```

Cũng `#[ignore]`: `query::tests::asking_the_real_vault`, `onthisday::tests::walking_a_real_year`. Tập vàng của bộ đọc
nằm ở `reader::tests::live::GOLDEN_DAYS`; chữ của các ngày đó ở lại trong vault, không chép vào repo. Nâng
`EXTRACTOR_VERSION` chỉ khi tập vàng tốt lên — khi đó màn cài đặt đề nghị đọc lại (`old_version`).

---

## 17. Chưa làm

- Đọc ngược: mở một note thấy các moment có `source.node` trỏ về nó.
- Đổi **tên** một loại đã dùng: các file moment cũ vẫn giữ tên cũ; cần một lần đổi hàng loạt kiểu `rename_property`.
- Quãng làm ngữ cảnh cho model: đọc một ngày nằm trong một quãng (đang học đại học, đang làm ở X) thì model được biết.
- `source.quote` của các moment chuyển từ `moments[]` cũ để trống; lấy lại được từ đề xuất gốc qua `extract`.
- `plan` siêu tuyến tính (`bag` gọi `Directory::in_text` cho mỗi túi, giá ≈ số túi × số người); chỉ trả khi bấm Đọc.
- Màn hình xem `extract_drops`.
- Neo vân tay chuỗi sổ bằng chứng vào một dịch vụ dấu thời gian bên ngoài (RFC 3161).
- Một cách tạo và gỡ hush trong app, và màn hình cho quyết định và mẫu hình (§14.1, §14.4): code đọc và kiểm đã có,
  lệnh để gọi thì đã bị gỡ.
