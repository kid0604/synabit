# Ngữ pháp truy vấn

Một câu hỏi gửi cho vault là **một biểu thức lọc kiểu Lucene/GitHub, rồi một ống dẫn kiểu Splunk**:

```
[nguồn]  <lọc>  |  <giai đoạn>  |  <giai đoạn>  …
```

Tài liệu này mô tả ngữ pháp **như code đang chạy** (`src-tauri/src/query.rs`, `pipeline.rs`, `db/node_query.rs`,
`timeline/query.rs`). Nexus dùng nó ra sao: [`features/nexus.md`](features/nexus.md). Dòng thời gian và bảng
`events`: [`features/timeline.md`](features/timeline.md).

---

## 1. Đường đi của một câu hỏi

```
chữ ──query::parse──► Query { source, filter: Expr, stages, sort, columns, limit, refused, … }
                        │
                        ├─ source_of() == Nodes  ─► DbBridge::run_node_query      (SQL trên nodes, vault_cache.db)
                        └─ source_of() == Events ─► timeline::query::run          (SQL trên events, timeline.db)
                                                          │
                                            QueryResult { columns, rows, total, note }
                                                          │
                                         pipeline::run_around(query, result, Around)
                                                          │
                                                     QueryResult
```

| File | Vai trò |
| --- | --- |
| `query.rs` | Bộ tách token, bộ đọc đệ quy, kiểu `Source`/`Field`/`Value`/`Term`/`Expr`/`Stage`/`Query`. `parse` **không bao giờ lỗi**: cái không đọc được nằm trong `Query.refused`. |
| `db/node_query.rs` | Dựng `WHERE` từ cây cho bảng `nodes`; `QueryRow`, `QueryResult`. |
| `timeline/query.rs` | Như trên cho bảng `events` (khoảnh khắc). Cùng `QueryResult`. |
| `pipeline.rs` | Chạy các giai đoạn sau `|` trong Rust, trên những dòng đã lấy về. |
| `search.rs` | `ParsedQuery`: hình chiếu phẳng của cây, cho ô tìm kiếm FTS (§5.5). |
| `refusal.rs` | `Refusal` = mã + tham số; `SAYINGS` giữ câu tiếng Anh (§6). |
| `commands/nexus.rs` | Lệnh `run_node_query` và hàm `answer` nối mọi thứ lại (§5.4). |
| `src/shared/queryChips.ts` | Chip ↔ chữ phía giao diện (§7). |
| `src/shared/refusal.ts` | `refusalText`: dịch lời từ chối sang ngôn ngữ người dùng. |

Vì sao ống dẫn chạy trong Rust chứ không thành `GROUP BY`: `seq gaps` không viết được bằng SQL mà app dám dựa vào, và
viết nửa ống dẫn bằng SQL, nửa bằng Rust là hai chỗ một giai đoạn có thể mang nghĩa. Giá phải trả là trần 5.000 dòng
(§8), và chạm trần thì câu trả lời nói ra.

---

## 2. Nguồn

| Viết | Bảng | Ghi chú |
| --- | --- | --- |
| `nodes` | `nodes` — mọi thứ vault giữ: note, task, người, sách, loại tự đặt | |
| `moments` | `events` trong `timeline.db` — những gì đã xảy ra | `Source::Events.word()` là `moments` |
| `events` | như `moments` | bí danh, giữ vì thấu kính và câu trợ lý đã viết dùng nó |
| `notes` | — | **từ chối** `renamed` (`'notes' is now 'nodes'`) |

Luật (`query::parse`, `Query::source_of`):

- Nguồn chỉ là nguồn khi là **từ đầu tiên và câu có hơn một token**. `nodes`, `moments`, `events`, `notes` đứng một mình
  là một từ để tìm, vì các ô tìm chữ trần (`search_notes`…) đưa thẳng chữ người gõ vào bộ đọc này. Muốn cả dòng thời
  gian: `moments sort:-when`, `moments limit:200`.
- Không nêu nguồn thì **từ khoá quyết định**: câu có `when:`, `when:same-day-as()`, `with:`, `place:`, `about:`,
  `shape:` hoặc `size:` ở bất kỳ đâu trong cây (kể cả dưới `NOT`, trong ngoặc) hỏi `events`; còn lại hỏi `nodes`.
- Nguồn nêu ra **đè** lên suy đoán. Một trường không thuộc nguồn đang hỏi bị từ chối, không bị bỏ qua (§3.2, §3.3).

```
when:2019              → events
is:note when:2019      → events, chỉ khoảnh khắc đọc ra từ note
nodes when:2019        → nodes mang ngày 2019
#gia-đình when:2019    → từ chối: #tag hỏi về node
```

---

## 3. Bộ lọc

### 3.1 Từ và cụm

| Viết | Nghĩa |
| --- | --- |
| `báo` | từ trần, khớp chữ |
| `"công văn"`, `“công văn”` | cụm đúng thứ tự; ngoặc cong được nắn thẳng; ngoặc chưa đóng thì lấy tới hết câu |
| `-báo`, `NOT báo` | không chứa từ ấy |

Trên `nodes`, mỗi từ là một câu truy vấn con vào FTS5:
`id IN (SELECT item_id FROM search_index WHERE search_index MATCH ?)`. Biểu thức khớp lấy từ
`db::search::fts_match_for` — một định nghĩa duy nhất, dùng chung với ô tìm kiếm. Tokenizer là
`unicode61 remove_diacritics 2`, nên `cong` tìm được `công`; riêng `đ` được gấp qua cột `norm`
(`search_fold::fold_d_stroke_words`), nên `dong` tìm được `đông`.

Trên `events`, từ khớp tiêu đề khoảnh khắc **theo từ, không theo chuỗi con**: `vwords(e.title) LIKE '% ăn %'`.
`vwords`/`vlower` là hai hàm vô hướng `db::text` đăng ký trên mọi kết nối, hạ chữ Unicode (`lower()` của SQLite chỉ
biết ASCII). Trên `events` không bỏ dấu: `an` không tìm thấy `ăn`.

Một câu **chỉ có từ phủ định** (`-báo`) không phải câu hỏi: `Query::asks_nothing` coi nó là rỗng và bộ chạy node từ
chối `nothing_to_match`.

### 3.2 Trường của node

| Viết | `Field` | SQL (`db/node_query.rs`) |
| --- | --- | --- |
| `is:task`, `type:task` | `Kind` | `node_type = ?` — loại nào cũng được, kể cả loại tự đặt |
| `status:done` | `Status` | `vlower(json_extract(properties,'$.status')) = ?` |
| `#gia-đình`, `tag:gia-đình` | `Tag` | `EXISTS` trên `json_each` của `tags` (mảng hoặc chuỗi), so `vlower` |
| `author:Nguyễn`, `pinned:true` | `Prop(key)` | `vlower(CAST(<cột> AS TEXT)) = ?`; `true`/`false` khớp cả chữ lẫn `1`/`0` |
| `priority:>3`, `due_date:<2026-09-01` | `Prop` + so sánh | `<cột> > ?`, giá trị bind theo kiểu (số nguyên, số thực, chữ) |
| `updated_at:>2026-09-01` | `Prop` | `title`, `created_at`, `updated_at`, `type`, `path` là cột thật, không phải frontmatter; ngày trần so với `created_at`/`updated_at` được đổi ra UTC của ngày địa phương |
| `date:2019-11-05` | `Prop("date")` | một khoá frontmatter như mọi khoá khác — `date:` không còn là từ khoá |

Khoá frontmatter phải qua `search::json_path_for`: chỉ chữ ASCII, số, `_`, tối đa 64 ký tự — đó là chỗ duy nhất chữ
người gõ vào SQL dưới dạng code, nên không gì khác lọt qua. Khoá không qua được thì điều kiện thành `1` và ghi log.

Trên `events`, `is:` hỏi loại của node đã sinh ra khoảnh khắc (`e.node_type`). `status:`, `#tag`, khoá frontmatter và
`in:title` bị từ chối `node_field_on_events`.

Bộ chạy node giấu các loại "đồ đạc của app" (`db::internal::KINDS`, cùng danh sách với
`syn::tools::is_internal_type`: `json`, `canvas`, `schema`, `view`, `pdf_highlight`, `syn_memory`, `moment`…, cộng
`finance_%`) **trừ khi** câu hỏi nêu loại ra bằng `is:`/`type:` (`internal::unless_asked_for`).

### 3.3 Trường của khoảnh khắc

| Viết | `Field` | SQL (`timeline/query.rs`) |
| --- | --- | --- |
| `with:khánh`, `with:"Bùi Văn Phương"` | `With` | `EXISTS (… event_links l WHERE l.role='with' AND l.node_id=?)` |
| `place:"Hà Nội"` | `Place` | như trên, `role='where'` |
| `about:synabit` | `About` | như trên, `role='about'` |
| `shape:occasion` | `Shape` | `e.shape = ?` |
| `size:>2` | `Size` | `e.magnitude > ?` |
| `when:…` | `When` | §3.4 |

Tên trong `with:`/`place:`/`about:` giữ nguyên hoa thường như người viết. Trước khi chạy, `commands::nexus::answer`
gom mọi tên trong cây (`timeline::query::names_in`) và đổi mỗi tên thành danh tính mà liên kết của khoảnh khắc dùng
(`identity_of`: `node_id` trong frontmatter, rồi `stable_id`, rồi `id`). Tên không ứng với node nào được dùng nguyên
văn, nên một câu nêu thẳng danh tính vẫn chạy và gõ nhầm thì ra 0, không ra tất cả.

Hai người trong một câu (`with:khánh with:minh`) nghĩa là **cả hai** cùng có mặt.

Trên `nodes`, các trường này bị từ chối `event_field_on_nodes` — chỉ xảy ra khi câu nêu `nodes` ra, vì nếu không thì
chính chúng đã chọn bảng `events`.

Bộ chạy khoảnh khắc chỉ đọc dòng `kind = 'moment'`, chưa bị thay (`superseded_by IS NULL`), không phải đề xuất
(`source != 'extract'`) và chưa gộp (`folded_into IS NULL`).

### 3.4 Ngày: `when:`

Một từ cho cả hai nguồn, đọc bằng `timeline::when::parse`:

| Viết | Khoảng |
| --- | --- |
| `when:2016-05-14` | ngày ấy |
| `when:2016-05` | cả tháng |
| `when:2016` | cả năm |
| `when:2016-05..2016-08` | từ ngày đầu của đầu này tới ngày cuối của đầu kia; `/` vẫn được đọc như `..` |
| `when:~2012` | nới một đơn vị mỗi bên (`~2012` = 2011–2013) |
| `when:today` `yesterday` `tomorrow` `this-week` `last-week` `this-month` `last-month` `this-year` `last-year` | tính theo hôm nay; tuần bắt đầu thứ Hai |
| `when:same-day-as(today)`, `when:same-day-as(2019-11-05)` | `Field::SameDay`: ngày-tháng ấy ở mọi năm |

- Trên `events`: hai khoảng **chồng nhau** — `happened_from <= to AND happened_to >= from`. `same-day-as` so
  `strftime('%m-%d', happened_from)`.
- Trên `nodes`: ngày của node là `date` trong frontmatter (10 ký tự đầu), không có thì là ngày tạo (`created_at`, đổi
  biên ngày địa phương sang UTC). `same-day-as` so `mm-dd` của cùng hai nguồn ấy.
- Không đọc được thì từ chối `not_a_time` / `not_an_anniversary`, kèm `when::HOW_TO_WRITE_ONE`.

Từ trượt theo ngày (`today`, `last-year`) chỉ có trong truy vấn. Seal và hush lưu quãng thời gian bằng
`when::parse_written`, cửa không nhận những từ ấy, vì một file sống lâu hơn ngày nó được viết.

### 3.5 So sánh và độ lớn

| Viết | Nghĩa |
| --- | --- |
| `key:value` | bằng (không phân biệt hoa thường) |
| `key:>4` `key:>=4` `key:<4` `key:<=4` | so sánh (`search::split_comparison`) |
| `size:>=4` | độ lớn của khoảnh khắc, một số thực |
| `size:4` | **từ chối** `size_needs_a_comparison` — độ lớn là số tính ra, `= 4` gần như không bao giờ khớp |
| `size:abc` | từ chối `not_a_size` |

`key:a..b` cho trường thường **không** có: `priority:3..5` là phép bằng với chữ `3..5`.

### 3.6 Toán tử

```
expr  := or
or    := and { "OR" and }
and   := unary { [ "AND" ] unary }       -- đặt cạnh nhau là AND
unary := [ "-" | "NOT" ] atom  |  "-"term
atom  := "(" expr ")" | term
```

- Ưu tiên: `NOT` › `AND` › `OR`; ngoặc đè lên cả ba.
- `OR`, `AND`, `NOT` **phải viết hoa**. `or` viết thường là một từ để tìm (`#a or #b` tìm chữ "or").
- `-x` bóc dấu trừ rồi đọc `x` như một điều kiện thường, nên **cái gì hỏi được thì bỏ-hỏi được**: `-with:khánh`,
  `-when:2019`, `-#tag`, `-status:done`. `--x` là một từ, không phải phủ định.
- `NOT` trong SQL là `COALESCE(<điều kiện>, 0) = 0` ở cả hai bộ chạy: "không biết" tính là "không đúng", nên một task
  chưa từng có `status` vẫn khớp `-status:done`.
- Dấu ngoặc dính ngay sau một cái tên là ngoặc của cái tên: `when:same-day-as(today)` là một token, `(a OR b)` là
  năm (`query::names_a_call`).
- Người đang gõ dở không bị từ chối: ngoặc mở chưa đóng **ở cuối** coi như đã đóng, `OR` cuối câu bị bỏ qua. Ngoặc
  đóng vào hư không (`#a)`) từ chối `nothing_to_join`; `#a OR )` từ chối `or_needs_both_sides`. Lý do: Things và Tasks
  chạy truy vấn sống sau mỗi phím, và ngoặc là chuyện thường trong tiêu đề tiếng Việt.

```
#gia-đình OR #công-việc
is:note (#gia-đình OR #công-việc)
(with:khánh OR with:minh) when:2019
NOT #gia-đình
events -with:khánh
```

### 3.7 Từ định hình

Không nói dòng nào khớp, chỉ nói bảng trả về trông thế nào, nên nằm trên `Query` chứ không trong cây.

| Viết | Nghĩa |
| --- | --- |
| `sort:title`, `sort:-updated_at` | sắp theo khoá, `-` là giảm dần. Khoá phải là cột hoặc khoá frontmatter hợp lệ, không thì từ chối `not_sortable`. Mặc định: `updated_at` giảm dần (node), `when` giảm dần (khoảnh khắc). |
| `columns:title,author` | cột trả về. Trên `nodes`, `title` luôn đứng đầu; mặc định `title,updated_at`. Không còn cột nào hợp lệ thì từ chối `not_a_column`. |
| `limit:20` | số dòng, kẹp vào `1..=500` lúc đọc; không phải số thì từ chối `not_a_row_count` |
| `in:title` | từ trần chỉ khớp tiêu đề (`title : "x"` trong FTS); trên `events` bị từ chối |

Cột của `events` (`timeline/query.rs::column_sql`, `role_column`): `when`/`from`, `to`, `title`, `note`/`source`,
`kind`, `shape`, `magnitude`/`size`, `precision`, và ba vai `who`, `place`, `about` (gom từ `event_links`). Mặc định
`when,title,who`. Tên lạ bị bỏ, không từ chối.

`offset` không phải cú pháp: nó là tham số của lệnh `run_node_query`, vì một thấu kính đã lưu mang `offset:500` sẽ mở
ra ở trang hai mãi mãi.

### 3.8 Hoa thường, dấu, ngoặc kép

- Khoá luôn chữ thường. Giá trị của `is:`, `status:`, `tag:`, `shape:` và khoá frontmatter bị hạ chữ lúc đọc và so
  bằng `vlower` — so khớp không phân biệt hoa thường ở cả hai vế, kể cả chữ Việt.
- `#tag`, `with:`/`place:`/`about:` và từ trần giữ nguyên chữ người viết.
- Ngoặc thẳng và ngoặc cong (`“ ”`) như nhau; bóc ngoặc đi theo ký tự, không theo byte (`search::strip_quotes`).

---

## 4. Ống dẫn

Mọi thứ sau `|` đầu tiên là giai đoạn; `|` luôn là một token riêng (trừ trong ngoặc kép). Mỗi giai đoạn nhận một
`QueryResult` và trả một `QueryResult`; giai đoạn quyết định cột ra.

| Giai đoạn | Cột ra |
| --- | --- |
| `stats <tally>[, <tally>…] [by <khoá>]` | `<khoá>, <tally…>` |
| `eval <tên> = <biểu thức>` | thêm hoặc thay cột `<tên>` |
| `where <phép thử>` | không đổi, ít dòng hơn |
| `sort <cột> [desc]` | không đổi |
| `head <n>` | không đổi |
| `top <n> by <cột>` | đường ngọt của `sort <cột> desc \| head <n>` |
| `seq gaps by <khoá>` | `<khoá>, times, first, last, span, quiet, longest` |
| `explode sentences` | `day, note, text` |
| `ask <n>` | không đổi, ≤ n dòng |

Tên giai đoạn lạ: `not_a_stage`. Tên hàm lạ trong một ô (`seq wibble`, `explode wibble`, `stats foo`):
`stage_cannot_yet`. Thiếu phần sau tên: `stage_needs_what`, `pipe_needs_a_stage`.

Mọi từ của giai đoạn bị hạ chữ khi đọc (trừ `eval`, đọc nguyên văn vì múi giờ và chữ trong ngoặc phải giữ dạng).

### 4.1 `stats`

```
| stats count by month
| stats count, sum(amount) by category
| stats sum(amount)                          -- không có by: một đống, cột nhãn tên "all"
```

- Tally (`query::Tally`): `count`, `sum(x)`, `avg(x)` (`mean`), `min(x)`, `max(x)`, `distinct(x)` (`dc`). Cột ra:
  `count`, `sum_x`, `avg_x`, `min_x`, `max_x`, `distinct_x` — một từ, để `sort sum_amount desc` đọc lại được.
- `by day|week|month|year` là khoá **đặc biệt**: gom theo cột ngày của dòng — cột đầu tiên mà ≥80% ô có nội dung là
  `YYYY-MM-DD…` (`pipeline::dated_column`, cùng luật với `shapeFor.dateColumn` phía TS). `week` ghi ngày thứ Hai của
  tuần. Không có cột ngày thì từ chối `no_day_to_gather_by`.
- `by <cột>` khác phải là một cột của câu trả lời đang có, không thì `not_a_column_of_this_answer` — muốn gom theo
  `shape` thì xin nó trước: `moments columns:when,shape | stats count by shape`.
- `by` chỉ nhận một khoá; viết khác đi là `stats_needs_by`.
- Số đọc bằng `pipeline::number_in`: `1500000`, `1,500,000`, `1 500 000`, `1.500.000` (dấu chấm hàng nghìn kiểu Việt).
- Nhãn giữ thứ tự xuất hiện đầu tiên; muốn thứ tự khác thì `| sort`.
- Dòng không có nhãn và ô không đọc ra số **được nói ra** trong `QueryResult.note` (`5 with no year`), không bị bỏ im.

### 4.2 `eval`

```
| eval md = spent_s / 28800
| eval h = hour(_time, "Asia/Ho_Chi_Minh")
| eval n = extract(text, "[+-][0-9.,]+")
```

Số, cột, chữ trong ngoặc, `+ - * /`, ngoặc, và hàm trong `query::ARITH_CALLS`: `round(x[, chữ số])`, `abs`, `lower`,
`hour`/`day`/`month`/`weekday(t[, múi giờ])` (thứ Hai = 1), `extract(chữ, regex)` (khớp đầu tiên hoặc nhóm đầu tiên;
regex có giới hạn kích thước). Không có `if`, không biến nào ngoài cột của dòng. Chia cho 0 hoặc thiếu giá trị cho ô
rỗng, và số ô rỗng được ghi vào `note`. Tên phải là chữ/số/`_` (`eval_needs_a_name`); biểu thức hỏng: `eval_cannot`.

### 4.3 `where`

```
| where quiet > longest
| where times >= 5 and span >= 183d and quiet > 90d
| where status = "done" or not (amount < 0)
```

Bộ đọc thứ hai, cố ý (`query::read_test`): nửa lọc hỏi về một node hay một khoảnh khắc, `where` hỏi về **một dòng
của câu trả lời** và so được hai cột của cùng dòng.

- Toán tử: `>` `>=` `<` `<=` `=` `==` `is` `!=` `<>`; nối bằng `and`, `or`, `not`, ngoặc. Mỗi phần phải cách nhau
  bằng dấu cách.
- Vế: số; độ dài `30d` `3w` `6mo` `2y` (đổi ra ngày: tháng 30, năm 365); ngày `2026-01-01` (so như chữ); chữ trong
  ngoặc; từ trần là **tên cột**. Cột không tồn tại đọc ra rỗng.
- Ô rỗng không lớn hơn, không nhỏ hơn thứ gì. Hai vế đều là số thì so số, không thì so chữ. `=` không phân biệt hoa
  thường.

### 4.4 `sort`, `head`, `top`

`sort <cột> [desc]` so số nếu cả hai ô là số, không thì so chữ; cột không có trong câu trả lời thì để nguyên thứ tự.
`head <n>` cắt. `top <n> by <cột>` = `sort <cột> desc | head <n>`. Thiếu tham số: `sort_needs_a_key`,
`head_needs_a_number`, `top_needs_a_number_and_key`.

`sort:` (dấu hai chấm, nửa lọc) sắp dòng nguồn; `| sort` sắp kết quả sau khi gom.

### 4.5 `seq gaps`

```
moments | seq gaps by who | where times >= 5 and span >= 183d and quiet > longest and quiet > 90d
moments columns:when,about | seq gaps by about | where quiet > 6mo
```

Với mỗi nhãn: `times` (số lần), `first`, `last`, `span` (first→last, ngày), `quiet` (last→**hôm nay**, ngày),
`longest` (khoảng trống dài nhất giữa hai lần). Ô nhãn có dấu phẩy (`Khánh, Minh`) được tách, mỗi người một chuỗi.
Cần cột ngày (`no_day_to_follow`) và cột nhãn (`not_a_column_of_this_answer`). Dòng thiếu nhãn được nói ra trong
`note`. "Hôm nay" là `Around.today`.

Trước ống dẫn, `answer` đổi danh tính trong cột `who` về tên người (`name_the_people`), để `seq gaps by who` gom theo
tên chứ không theo uuid.

### 4.6 `explode sentences`

Mỗi dòng thành các câu của node nó trỏ tới (`row.open ?? row.id`): cột `day, note, text`. Mỗi node đọc **một lần**
dù bao nhiêu dòng dẫn về nó, tối đa 3 câu một node (`MOST_PER_NOTE`), tối đa 2.000 dòng (`MOST_LINES`) — quá thì lấy
**cách quãng** (`pipeline::thinned`) để các tháng giữ đúng tỉ lệ, và nói ra trong `note`.

Chữ đến qua trait `pipeline::Words`, không qua `&DbBridge`. Bản thật là `commands::nexus::VaultWords`: ngày bị hush,
khoảnh khắc bị hush và câu bị hush bị bỏ **trước khi đọc**, không phải lọc khỏi câu trả lời. Test:
`commands::nexus::consent_gate`. Không có `Words` (ví dụ trong `crunch`) thì từ chối `needs_the_vault`.

### 4.7 `ask`

`| ask <n>` cho model chọn n dòng: nó nhận danh sách đánh số và chỉ trả về số (`pipeline::Asks`,
`keeping_picked`): số không có trong danh sách bị bỏ, số trùng tính một lần, dòng giữ theo thứ tự được mời chứ không
theo thứ tự model liệt kê. Không có chỗ cho văn xuôi trong câu trả lời.

Hàng rào nằm trong kiểu dữ liệu: `Around.asker` mặc định `None`. Dòng ≤ n thì trả nguyên, không gọi gì. Dòng > n mà
không có `asker` thì từ chối `would_spend` kèm giá (`ask 15 would send 208 lines…`). **Hiện không đường nào trong app
truyền `asker`**, nên trên thực tế `| ask` chỉ chạy được khi không cần gọi model.

### 4.8 `crunch` của Syn

`syn/crunch.rs` chạy **nửa ống dẫn** trên một bảng Syn đã lấy về (`resultset`), bằng chính `query::parse("| …")` và
`pipeline::run`: `where`, `stats`, `eval`, `sort`, `head`, `top`. Thêm hai từ riêng của nó: `join rN on a [= b]`
(left join) và `union rN`. Tên cột được chuẩn hoá bằng `crunch::column_key` (chữ thường, `_` thay dấu cách và dấu
câu), cột số kiểu `1.265.000` được gỡ dấu chấm trước. `explode` và `ask` bị từ chối từ cấu trúc vì `Around::bare`
không có gì để với tới. Lời từ chối được bọc thành `crunch: …` cho model.

---

## 5. Từ chữ tới cây tới SQL

### 5.1 Kiểu dữ liệu (`query.rs`)

```rust
enum Source { Nodes, Events }
enum Field  { Kind, Status, Tag, Prop(String), Text, When, SameDay, With, Place, About, Shape, Size }
enum Value  { Text(String), Compare(Comparison, String), Number(Comparison, f64) }
struct Term { field: Field, value: Value }
enum Expr   { Term(Term), Not(Box<Expr>), And(Vec<Expr>), Or(Vec<Expr>) }   // And(vec![]) = không hỏi gì
enum Stage  { Stats{tallies, by}, Eval{name, expr}, Sort{key, descending}, Seq{sequence, by},
              Where(Test), Explode(Opened), Ask(u32), Head(u32) }
struct Query { source: Option<Source>, filter: Expr, title_only, sort: Option<SortOrder>,
               columns: Vec<String>, limit: Option<u32>, refused: Vec<Refusal>, offset: u32, stages: Vec<Stage> }
```

`Field` ghi *trường*, không ghi *từ*: `is:`/`type:` là một trường, `#x`/`tag:x` là một trường. Từ định hình không vào
cây để mọi bộ duyệt khỏi phải bỏ qua chúng.

Thứ tự đọc một token trong `Reader::read_term`: `when:` → `with:`/`place:`/`about:` → từ đã đổi tên (`where:`,
`magnitude:` → `renamed`) → `shape:` → `size:` → `is:`/`type:` → `status:` → `in:title` → `#tag`/`tag:` → `sort:` →
`columns:` → `limit:` → mọi `key:value` khác → từ trần. Đọc từ của dòng thời gian trước để `with:` không bao giờ bị
hiểu là khoá frontmatter tên `with`.

`Query::any_word()` gom các từ trần ở tầng trên cùng thành một nhóm `OR`, giữ mọi bộ lọc khác bắt buộc; công cụ
`query_nodes` của Syn dùng nó để thử lại khi đòi mọi từ ra 0 dòng.

### 5.2 Bộ chạy node (`db/node_query.rs`)

`DbBridge::run_node_query(&Query)`:

1. `refused` không rỗng → trả lời từ chối đầu tiên. `asks_nothing()` → `nothing_to_match`.
2. `Where::condition` duyệt cây thành một mệnh đề có tham số đánh số `?N`; `And`/`Or` thành ngoặc, `Not` thành
   `COALESCE(…, 0) = 0`, `And([])` là `1`, `Or([])` là `0`. Toán tử so sánh lấy từ tập cố định (`Comparison::as_sql`),
   chỉ giá trị được bind.
3. `FROM nodes WHERE (<điều kiện>)` + `internal::unless_asked_for`. Một câu `COUNT(*)` riêng cho `total` (số khớp
   thật, không phụ thuộc `limit`).
4. `ORDER BY` theo `sort:` (qua `value_expression`, cùng resolver với bộ lọc), `LIMIT` = `limit:` hoặc 500 khi không
   có ống dẫn, `CEILING` (5.000) khi có; `OFFSET` khi được truyền.
5. Mỗi dòng: `QueryRow { id (= path), node_type, title, cells, open: None, until: None }`; mảng frontmatter thành
   `a, b`.

### 5.3 Bộ chạy khoảnh khắc (`timeline/query.rs`)

`timeline::query::run(&TimelineStore, &Query, &Named)`: cùng cách dựng `WHERE`, trên `FROM events e`. Vai (`with`,
`where`, `about`) đọc từ `event_links` bằng câu con trong cùng câu lệnh. `id` của dòng là id khoảnh khắc
(`<path>#<kind>#<n>`, duy nhất); `open` là node chứa nó (`container_node`, không có thì `node_id`); `until` là
`happened_to` khi khác `happened_from`. Mặc định 200 dòng (`A_PAGEFUL`), trần `AT_MOST` 1.000 (thực tế 500, §8),
5.000 khi có ống dẫn. Sắp mặc định `happened_from` giảm dần, rồi `e.id`.

### 5.4 Lệnh `run_node_query`

`commands::nexus::run_node_query(vault_path?, query, offset?)` → `query::parse` → `answer`:

- Nguồn `Nodes`: chạy trên read pool, rồi `pipeline::run_around` với `VaultWords` của kết nối ghi (bộ đệm `quiet` gắn
  với số đếm thay đổi của kết nối ghi).
- Nguồn `Events`: đổi tên thành danh tính (`names_in` + `identity_of`), `timeline::store::catch_up_in` cho
  `timeline.db` bắt kịp vault, `timeline::query::run`, `name_the_people`, rồi ống dẫn.
- `asker` luôn `None` (§4.7).

Cả hai nguồn trả **cùng `QueryResult`**, nên view nào vẽ được câu trả lời node thì vẽ được câu trả lời khoảnh khắc
mà không cần biết khoảnh khắc là gì.

### 5.5 Hình chiếu phẳng và ô tìm kiếm

`search::parse_query(raw)` = `ParsedQuery::of(query::parse(raw))`. Chỉ có **một** bộ đọc; `ParsedQuery` là một góc
nhìn phẳng (`fts_terms`, `type_filter`, `tag_filters`, `status_filter`, `property_filters`, `property_ranges`,
`exclude_terms`, `tag_exclusions`, `property_exclusions`, `when`/`with`/`place`/`about`/`shape`/`size`,
`has_pipeline`, `match_any`, `case_sensitive`…). Thứ hình phẳng không chứa được (`OR`, `NOT` của một nhóm hay của một
trường dòng thời gian) bị **từ chối bằng lời** (`or_in_the_query_bar`, `ask_in_the_query_bar`), không bị bỏ một vế.

Người dùng `ParsedQuery`: `DbBridge::search_fts` (lệnh `search_nexus` — cũng là menu `@` của editor —,
`search_nexus_ids`, `search_notes`, `search_files`, `search_quickcaps`, và tìm sự kiện lịch trong
`commands/nodes.rs`), RAG của Syn (`syn/rag.rs`, đặt `match_any`), và tìm bài feed (`commands/feeds.rs`, dựng biểu thức
FTS bằng `search::build_fts_match` trên `feed_articles_fts`).

`search_fts` là đường FTS có xếp hạng: `bm25(search_index, 0, 0, 10, 5, 1, 3)` (title×10, tags×5, content×1,
properties×3) và `snippet(…, '<mark>', '</mark>', '…', 48)`. Nó chỉ hiểu một phần ngữ pháp — từ, cụm, `-từ`,
`is:`/`type:`, `#tag` (khớp `LIKE '%tag%'` trên cột `tags`), `status:`, `key:value`, `in:title` — và **từ chối** phần
còn lại thay vì trả về cả vault:

| Gặp | Mã |
| --- | --- |
| `when:` `with:` `place:` `about:` `shape:` `size:` | `on_the_timeline_tab` |
| `\|`, `-#tag`, `-field:value`, so sánh `rating:>3` | `beyond_the_search_box` |
| `OR` | `or_in_the_query_bar` |
| `NOT` của một nhóm / của trường dòng thời gian | `ask_in_the_query_bar` |

`sort:`, `columns:`, `limit:` bị đường này lờ đi.

---

## 6. Từ chối

### 6.1 Trên dây

Một lời từ chối là `refusal::Refusal { code, args }`, không phải một chuỗi. `AppError::Refused` tuần tự hoá thành
`{ code: "REFUSED:<code>", message: <tiếng Anh>, args: [...] }` và chỉ ghi log mức debug — người ta gõ một câu cỗ
máy không hỏi được, tức là cỗ máy đang chạy đúng.

Phía giao diện, `refusalText(error, t?)` (`src/shared/refusal.ts`) tra `query.refused.<code>` trong locale với
`{0}`, `{1}` theo thứ tự (list interpolation của vue-i18n), rơi về `said(error)` khi không có mã. Bộ dịch là tham số,
không phải `useI18n()`, để gọi được từ composable ngoài `setup`.

Hai cổng:

- `refusal::tests::every_refusal_is_translated` đọc `en.json`, `vi.json`: đỏ nếu thiếu mã **hoặc** câu tiếng Anh trong
  JSON khác câu trong `SAYINGS`.
- `error::tests::a_refusal_crosses_with_its_code_and_its_arguments` chốt hình dạng trên dây.

### 6.2 Các mã

42 mã trong `refusal::SAYINGS`.

| Nhóm | Mã |
| --- | --- |
| Nửa lọc | `renamed`, `nothing_to_join`, `or_needs_both_sides`, `not_sortable`, `not_a_column`, `not_a_row_count`, `size_needs_a_comparison`, `not_a_size`, `same_day_needs_a_day` |
| Đọc ống dẫn | `pipe_needs_a_stage`, `not_a_stage`, `stage_cannot_yet`, `stage_needs_what`, `stats_needs_by`, `eval_needs_a_name`, `eval_cannot`, `seq_needs_by`, `ask_needs_a_number`, `sort_needs_a_key`, `head_needs_a_number`, `top_needs_a_number_and_key` |
| `where` | `where_needs_a_comparison`, `where_not_a_comparison`, `where_nothing_on_the_right`, `where_unknown_operator`, `where_bracket_open`, `where_nothing_to_join` |
| Sai chỗ | `nothing_to_match`, `or_in_the_query_bar`, `ask_in_the_query_bar`, `beyond_the_search_box`, `on_the_timeline_tab`, `event_field_on_nodes`, `node_field_on_events` |
| Thời gian | `not_a_time`, `not_an_anniversary` |
| Chạy ống dẫn | `no_day_to_gather_by`, `no_day_to_follow`, `not_a_column_of_this_answer`, `needs_the_vault`, `would_spend`, `ask_only_once` |

`ask_only_once` có câu và bản dịch nhưng không chỗ nào dựng nó: hai `| ask` trong một câu hiện không bị từ chối.

`QueryResult.note` không phải lời từ chối: nó là câu một câu trả lời *đúng* phải tự khai (chạm trần, dòng không có
nhãn, ô không phải số). Nó là chuỗi tiếng Anh, không có mã.

---

## 7. Chip ↔ chữ

`src/shared/queryChips.ts`. **Chữ là trạng thái duy nhất**; chip là một lát của chữ, nên đi hai chiều không cần một
bộ ghi ngược. Không có bộ đọc thứ hai phía TS — Rust đọc.

- `tokenise` tách y như `query::tokenize`: dấu cách tách, ngoặc kép (thẳng và cong) giữ, `|` luôn đứng riêng, ngoặc
  dính sau tên thì thuộc về tên. Ngoặc kép chưa đóng giữ nguyên như đang gõ.
- `chipsOf(text)`: một chip là **một vế AND ở tầng trên cùng** — mảnh gỡ đi được mà không đổi nghĩa phần còn lại.
  Chip nguồn (`key: 'source'`) đứng đầu; `(a OR b)` là một chip `group`; `a OR b` trần (không ngoặc) là **một** chip
  vì `OR` buộc lỏng nhất; `AND`/`NOT` thuộc chip đứng sau; mỗi `| …` là một chip `stage` gồm cả dấu `|` của nó.
  `negated` ghi dấu `-`/`NOT`.
- `without(text, from, to)` gỡ một khoảng token. `withFilter(text, key, value)` thay khoá trong `SINGULAR` (`is`,
  `type`, `when`, `shape`, `size`, `status`, `sort`, `limit`, `date`) và nối khoá còn lại; bấm lại đúng thứ vừa bấm thì
  gỡ nó. `withTag` tương tự cho `#tag`. Cả hai **đóng ngoặc một phép tuyển trần** trước khi nối, và nối vào phần câu
  hỏi trước `|` đầu tiên, để một cử chỉ không lặng lẽ đổi câu đang có.
- `spends(text)`: câu có giai đoạn `ask` không.
- `onSource(text, source)`: cùng câu hỏi, đổi nguồn ở từ đầu. `withRoomFor(text, n)`: thêm `limit:n` khi câu chưa nói
  và không có `|`.

Trong app hiện tại chỉ `onSource` và `withRoomFor` được gọi (Nexus, tab Dòng thời gian); không màn hình nào vẽ chip.
Phần còn lại được giữ khớp với Rust bằng cổng ở §9.

---

## 8. Giới hạn

| Hằng | Giá trị | Ở đâu |
| --- | --- | --- |
| `search::MAX_QUERY_LIMIT` | 500 | `limit:` bị kẹp vào `1..=500` lúc đọc; mặc định của bộ chạy node |
| `timeline::query::A_PAGEFUL` | 200 | mặc định của bộ chạy khoảnh khắc |
| `timeline::query::AT_MOST` | 1.000 | trần của bộ chạy khoảnh khắc — không với tới được, vì `limit:` đã bị kẹp ở 500 lúc đọc |
| `pipeline::CEILING` | 5.000 | nửa lọc chạy tới đây khi có ống dẫn; chạm trần thì `note` = `over the first 5000 of N matches` (`hit_the_ceiling`) |
| `pipeline::MOST_LINES` | 2.000 | số dòng tối đa `explode sentences` làm ra |
| `commands::nexus::MOST_PER_NOTE` | 3 | câu tối đa mỗi node |
| `json_path_for` | ASCII `[A-Za-z0-9_]`, ≤ 64 | khoá frontmatter |
| `commands::nexus::GRAPH_FILTER_LIMIT` | 5.000 | số id `search_nexus_ids` trả cho đồ thị |
| `search_nexus` | 50 / trang | `search_notes` 100, `search_files`/`search_quickcaps` 200 |

Khi có ống dẫn, `limit:` hiện **không được áp ở đâu cả**: nửa lọc chạy tới `CEILING` và ống dẫn không đọc
`Query.limit`. Muốn cắt kết quả cuối thì dùng `| head n`.

---

## 9. Cổng kiểm

| Test | Canh gì |
| --- | --- |
| `search_gate::what_the_grammar_answers_today` | ~116 câu hỏi (`search_gate.rs::ASKED`) chạy qua bộ đọc, cả hai bộ chạy và ống dẫn trên một vault cố định, ngày cố định 2026-09-20, so từng byte với `search_gate.txt`. Đổi một dòng thì sửa file vàng trong cùng commit. Ghi cả lời từ chối. |
| `src/shared/__tests__/queryChipsGate.spec.ts` | đọc chính `search_gate.txt` và chạy mọi câu qua `chipsOf`/`tokenise`: vòng chữ→chip→chữ khít, gỡ chip nào cũng còn một câu hợp lệ (ngoặc cân, không `OR` cụt), mỗi token thuộc đúng một chip |
| `refusal::tests::*`, `error::tests::a_refusal_crosses_…` | §6.1 |
| `commands::nexus::consent_gate` | §4.6, có ca đối chứng |
| `query::tests`, `pipeline::tests`, `db::node_query::tests`, `timeline::query::tests` | từng phần |

Gate không đi qua `search_fts`: ô tìm kiếm có test riêng trong `db/search.rs`.

---

## 10. Chưa làm

- Khoảng `key:a..b` cho trường thường (hiện chỉ `when:` có `..`).
- Thang chữ cho độ lớn (`size:big`), chờ ngưỡng đo trên vault thật.
- Thêm tên vào các ô đã có: `seq streak | since-prev | running`, `explode tags | people`.
- Một cửa chạy `| ask` có chủ đích (truyền `asker`), cùng luật `ask_only_once`.
- Hiện `QueryResult.note` trên màn hình.
