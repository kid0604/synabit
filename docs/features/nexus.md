# Nexus

Nexus là màn hình nhìn cả vault một lượt: một ô hỏi, một cột câu trả lời chia hai tab (mục và dòng thời gian), và
một khung vẽ bên phải — đồ thị liên kết, hoặc dòng thời gian khi không hỏi gì. Ngôn ngữ của ô hỏi:
[`../query-grammar.md`](../query-grammar.md). Dòng thời gian, khoảnh khắc và đề xuất: [`timeline.md`](timeline.md).

---

## 1. File

| File | Vai trò |
| --- | --- |
| `src/mini-apps/nexus/NexusApp.vue` | toàn bộ màn hình: ô hỏi, hai tab, khung vẽ, cửa dòng thời gian, màn duyệt đề xuất |
| `src/mini-apps/nexus/components/GraphView.vue` | đồ thị lực d3 vẽ trên `<canvas>` |
| `src/mini-apps/nexus/components/nodeIcons.ts` | biểu tượng theo loại node cho đồ thị |
| `src/mini-apps/nexus/components/NexusTagManager.vue` | quản lý thẻ: `get_all_tags`, `rename_tag`, `delete_tag` |
| `src/mini-apps/nexus/components/ExtractTray.vue` | danh sách đề xuất khoảnh khắc để duyệt (xem `timeline.md`) |
| `src/mini-apps/nexus/components/MediaSurrogates.vue` | công tắc transcript/caption, dùng trong `shared/components/TimelineSettings.vue` |
| `src-tauri/src/commands/nexus.rs` | `get_nexus_graph_data`, `search_nexus`, `search_nexus_ids`, `run_node_query`, `get_nexus_item`, `list_observed_types`, các `search_*` có phạm vi |
| `src/shared/views/` | view primitive và hợp đồng của chúng (§6) |
| `src/shared/lenses.ts` | thấu kính: định dạng và đường ghi (§5) |
| `src/mini-apps/messages/components/KeepAsLens.vue` | nút "Lưu" dưới câu trả lời của Syn (§7) |

---

## 2. Màn hình

```
┌ ô hỏi ─────────────────────────────── [Aa] [💡] [×] ┐ [thẻ]
│                                                      │
├ cột trả lời (khi có câu hỏi) ┬ khung vẽ ─────────────┤
│ [Mục n] [Dòng thời gian n]   │ đồ thị  |  dòng thời gian
│ …                            │                       │
│                              │ [Ghi lại][Đề xuất n][⚙]│
└──────────────────────────────┴───────────────────────┘
```

- **Ô hỏi** nổi trên cùng, có nút phân biệt hoa thường (`caseSensitive`, chỉ đường FTS đọc), nút mở mẹo cú pháp
  (`nexus.syntax_*`, chỉ mở khi bấm) và nút xoá. Gõ xong 250 ms thì hỏi.
- **Cột trả lời** chỉ hiện khi có câu hỏi. Rộng kéo được (`useSidebarResize`, tối thiểu 320 px, chừa 360 px cho khung
  vẽ, nhớ theo máy ở khoá `nexus.answers.width`), mũi tên trái/phải cũng dời được mép. Dưới `sm` cột chiếm cả màn.
- **Khung vẽ** (`paneShows`):
  - không có câu hỏi: theo nút `Đồ thị | Dòng thời gian` (`shownAs`);
  - có câu hỏi: theo tab — tab *Mục* vẽ đồ thị, tab *Dòng thời gian* vẽ các khoảnh khắc khớp theo thời gian. Nút
    `shownAs` ẩn đi khi có câu hỏi để chữ "Dòng thời gian" không xuất hiện hai lần cho cùng một thứ.
- **Cửa dòng thời gian** ở góc dưới trái, luôn có: `EventCompose` (ghi một khoảnh khắc bằng tay), *Đề xuất khoảnh
  khắc* kèm số đang chờ (mở màn duyệt toàn khung với `ExtractTray`), và nút bánh răng mở Cài đặt › Dòng thời gian
  (`openSettings('timeline')`). Số chờ hỏi `timeline_extract_status`; số chưa đọc (`timeline_reading_left`) hỏi sau,
  vì nó đắt hơn và không được làm đồ thị phải chờ.
- **Vault rỗng**: thay vì canvas trống là vài dòng chữ và ba cửa vào Note, Task, QuickCap.
- **Quản lý thẻ** (`currentView = 'tag_manager'`) thay cả màn hình; chọn một thẻ thì quay lại và hỏi `tag:"<thẻ>"`.

Làm mới: `vault:file-modified`, `vault:file-created-deleted`, `vault:sync-completed`, `node:created|updated|deleted`
(qua `useVaultReload`, gộp và chờ màn hình hiện lại) đọc lại đồ thị và chạy lại câu hỏi đang mở. `timeline:changed`
xoá dòng thời gian đã nạp, chạy lại câu hỏi và đếm lại đề xuất (`eventsChanged`).

---

## 3. Tìm kiếm: một ô, hai tab

Mỗi câu gõ vào được hỏi **cả hai nửa** của vault, cùng lúc, và mỗi nửa thất bại riêng (`performSearch`):

| Tab | Lệnh | Câu gửi đi |
| --- | --- | --- |
| *Mục* (`nodes`) | `search_nexus` (trang đầu, có xếp hạng bm25 và snippet `<mark>`) và `search_nexus_ids` (mọi id khớp, tối đa 5.000, để thu hẹp đồ thị) | nguyên văn |
| *Dòng thời gian* (`events`) | `run_node_query` | `withRoomFor(onSource(q, 'moments'), 1000)` — đổi nguồn thành `moments` và xin thêm dòng nếu câu chưa nói `limit:` |

Hệ quả cần biết:

- Tab *Mục* đi đường FTS (`search_fts`), nên chỉ hiểu một phần ngữ pháp. Câu có `OR`, `|`, `-#tag`, so sánh, hay từ
  của dòng thời gian bị từ chối ở tab này và vẫn có thể có câu trả lời ở tab kia (ngữ pháp §5.5).
- Tab *Dòng thời gian* đi đường đầy đủ: `OR`, ngoặc, `when:`, `with:`, ống dẫn đều chạy. Câu hỏi về trường của node
  (`#tag`, `status:`) bị từ chối ở tab này.
- Lời từ chối hiện bằng `refusalText` ngay trong tab của nó; tab bị từ chối không có số đếm, vì từ chối không phải 0.
- Bắt đầu hỏi thì tab chọn theo khung đang nhìn (đang xem dòng thời gian → tab *Dòng thời gian*); xoá ô thì khung vẽ
  quay về hình dạng khớp với tab vừa đọc.
- Mỗi lượt hỏi có một số thứ tự (`currentSearchId`): câu trả lời về muộn của câu cũ bị bỏ.

Kết quả tab *Mục*: tiêu đề, biểu tượng và màu theo loại, snippet đã lọc qua DOMPurify (chỉ giữ `<mark>`), thẻ, ngày.
Note được khoá bằng App Lock hiện ổ khoá thay cho snippet. Bấm một dòng phát `edit-item` kèm câu hỏi, để một file mở
đúng trang có cụm từ.

Kết quả tab *Dòng thời gian*: danh sách `DatedView` theo cửa sổ thời gian đang chọn; nếu còn đề xuất chờ duyệt hoặc
note chưa đọc, một dòng nói số đếm này là **sàn, không phải tổng** và mở màn duyệt.

---

## 4. Đồ thị

### 4.1 Dữ liệu: `get_nexus_graph_data`

`commands::nexus::graph_data(db)`:

1. Mỗi node của vault thành một nút `GraphNode { id, item_type, title, tags }`, **trừ** những gì
   `left_out_of_nexus` loại: loại nội bộ (`syn::tools::is_internal_type`, cùng danh sách `db::internal` dùng để giấu
   khỏi tìm kiếm), `quickcap`, `message`, `notification`, mọi thứ dưới `Messages/` và `Syn/`. Khoảnh khắc cũng nằm
   trong danh sách nội bộ: chúng là thứ đọc ra từ node, vẽ ra thì mỗi note hiện hai lần.
2. Mỗi thẻ thành một nút `tag-<thẻ chữ thường>` (tiêu đề `#thẻ`) và một cạnh từ node tới nó.
3. Cạnh từ `node_edges`. Cạnh gọi hai đầu bằng danh tính ổn định (`node_id`), đồ thị gọi nút bằng path, nên đầu cạnh
   được đổi qua `paths_by_stable_id`. Đích `ghost:<tên>` thành nút `ghost-<tên>` (liên kết tới note chưa có). Cạnh trỏ
   ra ngoài đồ thị bị bỏ; cạnh trùng bị bỏ.

Đo chi phí trên vault thật: `commands::nexus::what_opening_nexus_costs` (`#[ignore]`, chạy tay với
`SYN_EVAL_CACHE=<bản sao vault_cache.db>`).

### 4.2 Vẽ: `GraphView.vue`

- Nhận `graphData` và `matchIds`; không tự hỏi gì. `matchIds = null` là không lọc; `[]` là câu hỏi không khớp gì, vẽ
  thành đồ thị rỗng. Khi lọc, nút thẻ và nút ma nối với một nút khớp được giữ lại (`derivedNodesToKeep`).
- Bỏ `pdf_*`. Bảng cài đặt ba tab: *Lọc* (note, task, event, thẻ, người, file — file tắt sẵn, nút mồ côi), *Hiển thị*
  (nhãn, cỡ nút, độ dày cạnh, ngưỡng zoom làm mờ nhãn), *Lực* (đẩy, độ dài cạnh).
- Mô phỏng `d3.forceSimulation` (link, charge, center, x/y, collide), vẽ trên canvas theo `devicePixelRatio`. Vị trí
  các nút được nhớ trong bộ nhớ (`positions`); khi hơn nửa số nút đã có chỗ thì chỉ nhích bố cục thay vì chạy lại từ
  đầu. Đổi kích thước khung chỉ vẽ lại, không mô phỏng lại.
- Bấm nút (`openPreviewFromGraph`): thẻ → ô hỏi thành `#thẻ`; người → ô hỏi thành **tên** người ấy (không phải
  `with:`, vì `with:` chỉ dòng thời gian trả lời được); nút khác → mở node.

---

## 5. Thấu kính

### 5.1 Là gì

Một thấu kính là **một câu hỏi đã lưu, dưới dạng một node thường**: nó sync, gắn thẻ, tìm kiếm được và hiện trên đồ
thị như mọi node khác, nên không cần bảng, lệnh hay đường sync riêng.

```yaml
# Lens/<uuid>.md
---
type: lens
title: moments when:2019 | stats count by month
query: moments when:2019 | stats count by month
render: bars        # chỉ ghi khi đã chọn, không bao giờ ghi "auto"
icon: activity      # chỉ ghi khi đã chọn
---
```

`src/shared/lenses.ts`:

| Tên | Làm gì |
| --- | --- |
| `LENS_FOLDER`, `lensPath()` | `Lens/<uuid>.md` |
| `Lens`, `Render` | `{ id, title, query, render, icon }`; `render` ∈ `auto dated list table quotes bars one`, lạ thì về `auto` (`normalise`) |
| `propertiesOf(lens)` | frontmatter ghi ra: `query`, và `render`/`icon` chỉ khi khác mặc định |
| `nameFor(query)` | tên mặc định là chính câu hỏi, cắt ở 60 ký tự |
| `SHELF_QUERY`, `readShelf`, `lensesFrom` | đọc kệ bằng một truy vấn thường: `nodes type:lens columns:title,query,render,icon sort:title limit:100` |
| `STARTERS`, `lensesOn`, `isStarter` | hai gợi ý không có file (`Năm nay`, `Nhịp sống`), khớp với thấu kính đã lưu theo câu hỏi chứ không theo tên |

`lens` nằm trong `timeline::derive::is_the_apps_own`: một thấu kính không bao giờ thành một khoảnh khắc. Nó **không**
nằm trong `db::internal::KINDS`, nên hiện trong tìm kiếm và đồ thị.

### 5.2 Kệ

Hiện **không có kệ trên màn hình nào**. `LensBar` và `LensShelf` đã bị gỡ khỏi Nexus cùng chế độ "Tua lại"; trong
`lenses.ts` chỉ `lensPath`, `nameFor`, `propertiesOf` còn được gọi (từ `KeepAsLens`). `readShelf`, `STARTERS`,
`lensesOn` chỉ còn test. Một thấu kính đã lưu mở ra như một node bình thường; không có nút nào chạy lại câu hỏi của nó.

---

## 6. Hình dạng kết quả và view primitive

### 6.1 Hợp đồng (`src/shared/views/types.ts`)

`QueryRow` và `QueryResult` là bản TS của struct cùng tên trong `db/node_query.rs`. Mỗi view primitive giữ hai luật:

1. **Được đưa một kết quả, không tự đi lấy.** Ai sở hữu câu hỏi thì sở hữu trạng thái nạp và cuộc đua giữa câu trả
   lời chậm và nhanh.
2. **Không hỏi loại của một dòng để quyết định hành vi** — chỉ để vẽ biểu tượng.

Mở một dòng là `row.open ?? row.id`: node để `open` trống, khoảnh khắc mang node chứa nó trong `open`.

### 6.2 `shapeFor.ts`

Câu trả lời tự nói nó muốn được vẽ thế nào, và **ô là bằng chứng, tên cột chỉ là gợi ý**:

- `dateColumn(result)`: cột đầu tiên mà ≥80% ô có nội dung là `YYYY-MM-DD`; khi không có dòng nào thì mới xét tên
  (`when`, `from`, `date`, `day`, `happened_from`). Một cột tên `date` đầy "hôm qua" không phải cột ngày. Đây cũng là
  luật `pipeline::dated_column` dùng phía Rust.
- `isTally(result)`: đúng hai cột, cột hai tên `count`/`sum`/`avg`/`min`/`max` và toàn số.
- `shapeFor(result)`: `bars` nếu là tally (xét trước ngày, vì `stats count by month` có ngày dọc một bên), rồi `dated`
  nếu có cột ngày, `table` nếu hơn hai cột, còn lại `list`. `chosenShape` tôn trọng lựa chọn của người dùng, `auto`
  thì để câu trả lời chọn.

Hiện chỉ `dateColumn` được dùng (bởi `DatedView` và `overTime.ts`). `shapeFor`, `chosenShape`, `SHAPES`, `isTally`
không có màn hình nào gọi, và không có renderer `bars`.

### 6.3 Các view

| View | Ai dùng | Vẽ gì |
| --- | --- | --- |
| `DatedView.vue` | Nexus (dòng thời gian, tab *Dòng thời gian*) | các dòng gom dưới ngày của chúng, **không sắp lại** (thứ tự là một phần của câu hỏi); dòng bắt đầu trước cửa sổ mà còn kéo dài vào trong được ghim lên đầu (`range`, `row.until`); "còn N dòng nữa" khi `total > rows.length` |
| `EventsOverTime.vue` | Nexus | cột đếm theo khoảng thời gian và chấm cho từng dòng trên cùng một trục; kéo hoặc bấm để thu hẹp danh sách bên cạnh |
| `TimeWindowPicker.vue`, `overTime.ts` | Nexus | cửa sổ thời gian (`autoWindow`: tất cả khi ít, năm gần nhất khi nhiều), dùng chung cho biểu đồ và danh sách |
| `TableView.vue`, `ListView.vue`, `ObjectDetail.vue` | Things, khối truy vấn trong note (`QueryResultTable.vue`) | bảng/danh sách/chi tiết của câu trả lời node |

---

## 7. Dòng thời gian trong Nexus

Chi tiết ở [`timeline.md`](timeline.md). Phần thuộc Nexus:

- **Không có câu hỏi, hình dạng Dòng thời gian**: nạp một lần `moments sort:-when limit:1000` qua `run_node_query`
  (`loadWholeTimeline`; `limit:` bị kẹp còn 500, ngữ pháp §8), rồi `TimeWindowPicker` + `EventsOverTime` + `DatedView`.
  Bị xoá khi `timeline:changed`.
- **Có câu hỏi, tab Dòng thời gian**: cùng ba view trên `eventsAnswer`.
- Bấm một dòng khoảnh khắc (`node_type === 'moment'`) mở `MomentSheet` trên file của nó (phần trước `#` đầu tiên của
  id) để sửa hoặc bỏ; dòng khác mở node gốc.
- Cửa sổ thời gian đã chọn giữ qua các câu hỏi; khoảng đã kéo trên biểu đồ bị quên khi câu hỏi đổi.

---

## 8. Syn: giữ câu hỏi thành thấu kính

Trợ lý **viết** truy vấn, không thay thế nó. Dưới mỗi câu trả lời của Syn có dùng công cụ `query_nodes`,
`MessageBubble.vue` gắn `KeepAsLens.vue`:

1. Lấy `tool_args.query` của mọi lời gọi `query_nodes` trong lượt, bỏ trùng (một lượt hay hỏi hẹp rồi hỏi rộng).
2. Hiện **nguyên văn** câu truy vấn, kèm nút *Lưu*.
3. Bấm *Lưu*: `useNodeService().writeNode` tạo `Lens/<uuid>.md`, `type: lens`, tiêu đề `nameFor(query)`, frontmatter
   `propertiesOf(...)` (chỉ `query`). Nút đổi thành *Đã lên kệ*.

`query_nodes` (`syn/tools.rs::tool_query_nodes`) gọi thẳng `DbBridge::run_node_query`: chỉ bảng `nodes`, không chạy
ống dẫn, không đi qua `commands::nexus::answer`. Khi đòi mọi từ ra 0 dòng và câu có hơn một từ, nó hỏi lại bằng
`Query::any_word()` và báo `matched_any_word`.

---

## 9. Chưa làm

- Một chỗ để mở lại và chạy một thấu kính đã lưu (kệ), nếu còn muốn; `lenses.ts` đã có phần đọc.
- Vẽ `bars` và chọn hình dạng bằng tay (`shapeFor`/`chosenShape` đã có, chưa có renderer và nút).
