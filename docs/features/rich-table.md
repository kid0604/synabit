# Rich Table

Rich Table là một kiểu khối trong note: dữ liệu nằm trong một bảng pipe GFM mà mọi trình đọc Markdown đều hiện đúng,
cấu hình (kiểu cột, công thức, view, biểu đồ) nằm trong một chú thích HTML `<!-- rich-table … -->` ngay dưới bảng.
Mở note bằng trình khác thì thấy một bảng có số đúng; mở bằng Synabit thì thấy một lưới có kiểu, công thức, bộ lọc,
biểu đồ.

Tài liệu liên quan: [`../data-model.md`](../data-model.md) (note và file trong vault),
[`../syn/overview.md`](../syn/overview.md) (công cụ và nhóm công cụ của Syn).

---

## 1. Phạm vi và file

### 1.1. Rich Table và bảng thường

Rich Table **đứng cạnh** bảng thường (`@tiptap/extension-table`), không thay nó. Bảng thường là cho bố cục (gộp ô,
danh sách trong ô); Rich Table là cho dữ liệu (mỗi cột một kiểu, mỗi ô một giá trị). Hai thứ không lẫn nhau:

- Slash command riêng "Rich Table" bên cạnh "Bảng", node ProseMirror riêng `richTable`, đánh dấu riêng trong file.
- Bảng pipe không có `<!-- rich-table` theo sau là bảng thường và đi đường cũ. Không có nút chuyển và không tự nâng
  cấp. Muốn đưa bảng cũ sang: chép rồi dán vào một Rich Table (đường dán HTML `<table>`, §8.3).
- Bộ sưu tập của Things **không** dùng bộ máy này; chúng có lưới và kiểu trường riêng.

### 1.2. File

| Ở đâu | Làm gì |
| --- | --- |
| `src/shared/rich-table/model.ts` | Kiểu `RichTable`, `Column`, `View`, `ChartSpec`, `PivotSpec`, `BoardSpec`, `Rule`; đọc/ghi/hiện/so sánh một ô theo kiểu |
| `src/shared/rich-table/markdown.ts` | `parseRichTable`, `serializeRichTable`, `shareRows`; `FORMAT_VERSION = 1` |
| `src/shared/rich-table/markdownIt.ts` | Luật markdown-it: `richTablePlugin`, `richChartPlugin` |
| `src/shared/rich-table/formulas.ts` | Cột công thức: `computeTable`, `schemaOf`, `formulaFilter`, `noteTables` |
| `src/shared/rich-table/filter.ts` | Bộ lọc dạng viên: `Condition`, `parseFilter`, `filterText`, `passes` |
| `src/shared/rich-table/view.ts` | `shownRows`: lọc, tìm nhanh, sắp xếp |
| `src/shared/rich-table/summary.ts` | Chân bảng: `SummaryKind`, `summarize`, `selectionStats` |
| `src/shared/rich-table/aggregate.ts` | Nhóm và đo: `By`, `Measure`, `groupRows`, `measure` |
| `src/shared/rich-table/chartData.ts` | `chartModel`: dữ liệu đã gom cho `ChartView` |
| `src/shared/rich-table/rules.ts` | Luật tô màu: `ruleStyles`, `ruleProblem` |
| `src/shared/rich-table/ops.ts` | Mọi thay đổi bảng, mỗi cái là hàm thuần `RichTable → RichTable`; `fillValues` |
| `src/shared/rich-table/merge.ts` | `rebase`: hoàn tác khi bảng vừa bị sửa từ ngoài |
| `src/shared/rich-table/clipboard.ts`, `export.ts` | TSV/HTML vào ra; CSV, hàng cho xlsx |
| `src/shared/rich-table/components/` | `RichTableGrid.vue`, `ColumnMenu.vue`, `FilterBar.vue`, `FormulaEditor.vue`, `RowSheet.vue`, `ViewMenu.vue`, `ChartView.vue`, `PivotView.vue`, `BoardView.vue` … |
| `src/shared/formula/` | Ngôn ngữ công thức: `parser.ts`, `compile.ts`, `functions.ts`, `values.ts`, `docs.ts` (§4) |
| `src/mini-apps/note/extensions/RichTableExtension.ts` | Node `richTable`, node `richTableOrphan`, plugin tính lại, serialize |
| `src/mini-apps/note/extensions/RichChartExtension.ts`, `InlineFormula.ts` | Khối biểu đồ đứng riêng, công thức giữa câu |
| `src/mini-apps/note/nodes/RichTableNodeView.vue`, `RichChartNodeView.vue` | Node view |
| `src-tauri/src/syn/rich_table.rs` | Công cụ `table_rows` của Syn (§9) |
| `src-tauri/src/commands/tables.rs` | Lệnh `export_table_xlsx` |

Bộ máy công thức viết bằng TypeScript chứ không bằng Rust vì bảng phải tính lại trong lúc gõ, trong WebView. Hệ quả:
Syn ghi file mà không tính được công thức (§5.3).

---

## 2. Định dạng trên đĩa

### 2.1. Hình dạng

```
| Ngày | Khoản | Loại | Số tiền | Thuế |
| --- | --- | --- | ---: | ---: |
| 2026-10-01 | Cà phê | Ăn uống | 45000 | 4500 |
| 2026-10-02 | Grab | Đi lại | 62000 | 6200 |
<!-- rich-table
name: chi-tieu
version: 1
columns:
  Ngày: date
  Loại: { type: select, options: [ Ăn uống, Đi lại, Nhà ] }
  Số tiền: { type: number, format: vnd }
  Thuế: { type: formula, expr: "[Số tiền] * 0.1", format: vnd }
views:
  - name: Tất cả
    sort: [ -Ngày ]
    summary: { Số tiền: sum, Thuế: sum }
  - name: Theo loại
    layout: chart
    chart: { kind: bar, x: Loại, y: "sum([Số tiền])" }
-->
```

Chú thích nằm **ngay dòng dưới** hàng cuối. Chú thích đặt sau bảng để người đọc file thô thấy dữ liệu trước. Chỉ
bảng ở cấp cao nhất của note (hoặc trong khối Details ở cấp cao nhất) là Rich Table; trong danh sách hay trích dẫn
thì không (§8.1).

Lý do chọn định dạng này, vẫn còn đúng: giá trị không bao giờ nằm trong phần có thể hỏng (YAML lỗi chỉ mất cấu hình,
§2.5); Syn, tìm kiếm toàn văn và RAG đọc được bảng như văn bản; sửa hai hàng khác nhau là sửa hai dòng khác nhau, nên
CRDT theo ký tự của sync trộn sạch.

### 2.2. Bảng pipe

- **Hàng đầu là tên cột, và tên là danh tính của cột.** Tên không rỗng, không trùng, không chứa `|`, `[`, `]`,
  xuống dòng, và không trùng tên một cấu hình mồ côi (`validColumnName`).
- Dòng phân cách sinh ra **từ kiểu**: `---:` cho `number` và cho cột `formula` mà mọi giá trị đều là số, `:---:` cho
  `checkbox`, `---` cho còn lại.
- Trong ô: `|` ghi thành `\|`, xuống dòng thành `<br>` (`escapeCell` / `unescapeCell`).
- Bộ ghi **không đệm khoảng trắng** để thẳng cột: đệm làm sửa một ô thành sửa cả cột trong file.
- Hàng nhiều ô hơn tiêu đề: ô thừa được gộp vào ô cuối, nối bằng ` | `, kèm cảnh báo `extra-cells` (GFM thì vứt đi,
  và lần lưu sau sẽ mất). Hàng ít ô hơn được đệm ô trống.
- Mở rồi lưu không đổi một byte: node giữ nguyên nguồn cho tới khi có người sửa bảng.

### 2.3. Giá trị trong ô

Mọi ô được giữ đúng **chuỗi trong file** và chỉ được gán kiểu lúc đọc. Giá trị không khớp kiểu (`abc` trong cột số)
được giữ nguyên, hiện với dấu đánh dấu, xếp sau các giá trị khớp, và bị bỏ qua khi tính tổng.

| Kiểu | File ghi | Ví dụ |
| --- | --- | --- |
| `text` | Như gõ; Markdown inline và wikilink được render khi hiện | `**Gấp** — [[Hợp đồng]]` |
| `number` | Số thô, dấu chấm thập phân, không phân cách nghìn (`/^-?(\d+(\.\d*)?\|\.\d+)([eE][-+]?\d+)?$/`) | `45000`, `0.075` |
| `select` | Tên lựa chọn | `Ăn uống` |
| `multi` | Các tên, cách nhau `, ` | `Đi lại, Công tác` |
| `date` | ISO `YYYY-MM-DD`, có giờ khi cột `time: true` (`YYYY-MM-DD HH:MM`) | `2026-10-01 14:30` |
| `checkbox` | `[x]` / `[ ]` | `[x]` |
| `url` | URL | `https://…` |
| `note` | Wikilink, có thể kèm tiêu đề | `[[Notes/x.md\|Sapiens]]` |
| `formula` | Giá trị đã tính, hoặc mã lỗi tiếng Anh | `4500`, `#DIV0` |

Ngày hợp lệ được kiểm qua `Date` (`2026-02-31` bị từ chối). Định dạng hiển thị (`format: vnd`) chỉ là chuyện hiển thị.

### 2.4. YAML trong chú thích

Khoá cấp cao nhất (`TOP_KEYS`):

| Khoá | Nghĩa |
| --- | --- |
| `name` | Tên bảng, để công thức và khối biểu đồ khác trong cùng note trỏ tới. Khớp `TABLE_NAME`: một từ, gạch nối giữa các phần (`chi-tieu`), không `--`, không kết thúc bằng `-` |
| `version` | Bộ ghi luôn ghi `1` |
| `columns` | Tên cột → kiểu (viết tắt `Ngày: date`) hoặc object. Cột không có ở đây là `text` |
| `freeze` | Số cột dính bên trái |
| `views` | Danh sách view; luôn có ít nhất một (view trống `{}` khi không ghi) |

Khoá của một cột (`COLUMN_KEYS`): `type`, `options` (thứ tự cũng là thứ tự sắp), `colors` (lựa chọn → tên màu trong
`OPTION_COLORS`: `gray red orange yellow green blue purple pink`), `format` (§3.2), `time`, `width`, `wrap`, `expr`
(chỉ cho `formula`).

Khoá của một view (`VIEW_KEYS`):

| Khoá | Nghĩa |
| --- | --- |
| `name` | Tên tab |
| `layout` | `table` (mặc định) \| `chart` \| `pivot` \| `board` |
| `filter` | Một biểu thức đúng/sai trong ngôn ngữ công thức (§6.2) |
| `sort` | Danh sách tên cột, `-` phía trước là giảm dần; một chuỗi cũng được đọc |
| `group` | Một cột, cột ngày kèm khoảng: `Ngày by month` (`day week month year`) |
| `hide` | Các cột view không hiện |
| `summary` | Tên cột → loại chân bảng (§6.4) |
| `rules` | Luật tô màu (§6.5) |
| `chart` | Với `layout: chart` là biểu đồ của view; với view bảng là biểu đồ ghim trên lưới (§7) |
| `pivot` | `{ rows, columns, value }` |
| `board` | `{ by, title, show }`: `by` là một cột `select`, `title` mặc định là cột văn bản đầu, `show` là các cột hiện trên thẻ |
| `rowHeight` | `short` (mặc định, không ghi) \| `medium` \| `tall` \| `extra` |
| `widths` | Tên cột → độ rộng riêng của view; cột không có ở đây dùng `width` của cột |

Bộ ghi (`metaYaml`) viết mỗi cột trên một dòng dạng flow (`{ type: …, … }`), cũng như `sort`, `summary`, `hide`,
`chart`, `pivot`, `board`, `widths` và `style`/`columns`/`scale` của luật. Chuỗi `-->` trong YAML được ghi thành
`--\>` và đọc trả lại.

Những thứ **không** được ghi vào file: view đang chọn, nhóm đang thu gọn, ô tìm nhanh, lọc tạm khi bấm vào biểu đồ
ghim. Mở và nhìn một note không làm file đổi.

### 2.5. Giữ lại những gì không hiểu

- **Khoá lạ** ở mọi cấp được giữ nguyên trong `rest` và ghi lại.
- **Kiểu lạ** (từ một bản sau) thành `foreignType`: cột hiện như văn bản, không sửa được, ghi lại đúng như khai báo.
- **Cấu hình mồ côi** (khai báo cho cột không còn trong bảng, ví dụ tiêu đề bị sửa ở trình khác) được giữ trong
  `orphans` và ghi lại, kèm cảnh báo `orphan-column`. Tên đó bị chặn khi đặt tên cột.
- **Chỉ đọc** (`ParseResult.readOnly`): `meta` khi YAML không parse được, không phải object, chú thích không đóng
  hoặc có chữ sau `-->`; `version` khi `version` lớn hơn `FORMAT_VERSION`. Bảng hiện như dữ liệu thô và không bao giờ
  được ghi lại, vì ghi lại là viết chú thích từ phần đã hiểu, tức mất cấu hình.
- **Chú thích mất bảng** (bảng hỏng, hoặc lọt vào danh sách): node `richTableOrphan` giữ nguyên văn chú thích thành
  khối riêng có ghi chú, thay vì bị xoá khi lưu.

### 2.6. Khối biểu đồ đứng riêng

```
<!-- rich-chart of="chi-tieu" view="Theo loại" -->
```

Một dòng chú thích ở bất kỳ đâu trong note (cấp cao nhất), vô hình ở trình khác. `of` là `name:` của bảng, `view` là
tên view; biểu đồ là biểu đồ của view ấy, vẽ từ bảng như hiện tại. Thuộc tính lạ được giữ (`rest`). Trong giá trị,
`&`, `"` và `-` đứng trước `-` được mã hoá (`&amp;`, `&quot;`, `&#45;`). Chèn khối biểu đồ vào bảng chưa có tên thì
bảng được đặt tên. Slash command: "Chart of a table".

### 2.7. Công thức giữa câu

`` `=SUM(chi-tieu[Số tiền])` `` — code nội dòng bắt đầu bằng `=` **và biên dịch được** với các bảng có tên trong note
hiện thành giá trị sống (`InlineFormula.ts`); con trỏ vào trong thì hiện lại mã. Code khác bắt đầu bằng `=` vẫn là
code. Ở trình khác nó vẫn là code đọc được.

---

## 3. Kiểu cột

### 3.1. Từng kiểu

| Kiểu | Hiện | Sửa | Phép lọc (`opsFor`) | Chân bảng (`summariesFor`) |
| --- | --- | --- | --- | --- |
| `text` | Markdown inline đã render (`cellHtml`) | Ô chữ | chứa, không chứa, =, ≠, trống, có | chung |
| `number` | `Intl.NumberFormat` theo `format` | Ô chữ, đọc theo ngôn ngữ (§3.3) | = ≠ > ≥ < ≤, trống, có | tổng, TB, trung vị, min, max, khoảng + chung |
| `select` | Viên màu | Danh sách, gõ tên mới để thêm | =, ≠, trống, có | chung |
| `multi` | Các viên màu | Như trên, nhiều lựa chọn | chứa, không chứa, trống, có | chung |
| `date` | Ngày theo ngôn ngữ (UTC) | Ô chữ / lịch | = < > ≤ ≥, trống, có | sớm nhất, muộn nhất, khoảng + chung |
| `checkbox` | ✓ | Bấm hoặc `Space` | = | đã đánh, chưa đánh, % đã đánh, đếm |
| `url` | Liên kết | Ô chữ | như `text` | chung |
| `note` | Tiêu đề của wikilink | Bộ chọn note (như `@`), ghi `[[đường dẫn\|Tiêu đề]]` | như `text` | chung |
| `formula` | Theo giá trị của từng ô (`formulaKind`: số, ngày, ✓, lỗi, chữ) | Không sửa ô; sửa công thức ở menu cột | mọi phép | như `number` |

"Chung" là `count filled empty unique percent_filled percent_empty`.

### 3.2. Định dạng số

`NUMBER_FORMATS`: `number` (mặc định, tối đa 6 chữ số lẻ), `integer`, `decimal:1`, `decimal:2`, `percent`, `vnd`,
`usd`, `eur`. Áp cho cột `number` và cho ô số của cột `formula`.

### 3.3. Đọc thứ người ta gõ

`rawFromInput` biến thứ gõ vào thành dạng của file; không đọc được thì giữ nguyên như gõ.

- **Số** (`parseNumberInput`) đọc theo dấu của ngôn ngữ giao diện: tiếng Việt `45.000` là bốn mươi lăm nghìn, `1,5`
  là một phẩy năm; tiếng Anh ngược lại. Nhận `%` (chia 100), ký hiệu `₫ $ €`, `VND USD EUR đ`. Chưa nhận `45k`.
- **Ngày** (`parseDateInput`): ISO, hoặc `1/10/2026` với ngày trước ở mọi ngôn ngữ trừ tiếng Anh.
- **Hộp kiểm**: `x`, `true`, `yes`, `1`, `có`, `✓` là `[x]`; còn lại `[ ]`.
- **Note**: thêm `[[…]]` nếu thiếu.
- Ô sửa mở ra với số viết theo ngôn ngữ, không phân cách nghìn (`draftOf`), để đọc lại ra đúng số đó.

Dán một cột vào bảng trống thì kiểu được đoán (`inferType`): hộp kiểm, số, ngày, hoặc văn bản.

---

## 4. Ngôn ngữ công thức

Dùng chung cho cột công thức, bộ lọc nâng cao, luật tô màu và công thức giữa câu. Tham chiếu theo **tên cột**, không
có `A1`, không có công thức ở một ô lẻ: một cột hoặc là dữ liệu, hoặc là một công thức áp cho mọi hàng.

### 4.1. Tham chiếu

| Viết | Nghĩa |
| --- | --- |
| `[Số tiền]` | Giá trị của cột ở hàng này |
| `Gia` | Như `[Gia]` khi tên là một từ (`isBareName`) và không phải tên hàm, không phải tên `LET` |
| `table[Số tiền]` | Cả cột, mọi hàng của bảng này theo thứ tự trong file. Tên riêng của bảng (`name:`) dùng thay `table` được |
| `gia[Giá]`, `chi-tieu[Số tiền]` | Cả cột của bảng có `name:` đó **trong cùng note**. Gạch nối chỉ được đọc là một phần tên khi dính ngay vào `[` |
| `PREV([Số dư], 0)` | Giá trị ở hàng ngay trên (thứ tự trong file); đối số thứ hai cho hàng đầu |

Công thức cột luôn nhìn **mọi hàng**, không nhìn bộ lọc của view: giá trị ghi vào file không đổi theo view đang mở.
Thứ theo bộ lọc là chân bảng (§6.4).

### 4.2. Cú pháp

Pratt parser (`parse` trong `parser.ts`); mỗi node giữ `Span` để lỗi gạch đúng phần sai. Token: số, chuỗi `"…"` (thoát
`\"`, `\n`), `[tên]`, định danh, toán tử, `( ) ,`, chú thích `//` tới hết dòng. Từ khoá và tên hàm không phân biệt hoa
thường. Dấu thập phân luôn là `.`, dấu phân cách đối số luôn là `,`, không theo ngôn ngữ.

| Ưu tiên (cao → thấp) | Toán tử |
| --- | --- |
| 9 | `-x`, `+x` (một ngôi) |
| 8 | `^` (kết hợp phải) |
| 7 | `*` `/` `%` |
| 6 | `+` `-` |
| 5 | `&` (nối chuỗi) |
| 4 | `=` `!=` `<` `<=` `>` `>=` (`<>` là `!=`, `==` là `=`) |
| 3 | `not` |
| 2 | `and` |
| 1 | `or` |

`=` là so sánh; không có phép gán. `true`/`false` là hằng.

### 4.3. Giá trị, rỗng, lỗi

`Value` (`values.ts`): số, chuỗi, đúng/sai, `null`, `FDate`, `FError`, danh sách. `table[X]` là một danh sách; so sánh
danh sách với một giá trị ra danh sách đúng/sai, là cách `SUMIF`, `COUNTIF`, `FILTER` nhận điều kiện. Một điều kiện
trên danh sách (ô `multi`) là "có phần tử nào đúng".

- **Rỗng trong số học là rỗng**, hàm gộp bỏ qua rỗng. Muốn 0 thì `COALESCE([X], 0)`.
- So sánh thứ tự với ô trống ra trống; trống bằng trống và bằng `""`.
- So sánh thứ tự giữa số và chữ ra sai, không ra lỗi; số học với chữ thì `#TYPE`.
- `IFERROR` trên danh sách thay từng phần tử lỗi.
- Đúng/sai được ghi thành `[x]`/`[ ]`, nên cột công thức trả đúng/sai hiện như hộp kiểm.
- Số nguyên lớn giữ đủ chữ số; số lẻ cắt ở 12 chữ số có nghĩa, không cắt vào phần nguyên (`numberText`).

| Mã (`ErrorCode`) | Khi |
| --- | --- |
| `#NAME` | Cột, bảng hoặc hàm không tồn tại |
| `#TYPE` | Sai kiểu: `"abc" * 2` |
| `#DIV0` | Chia cho 0 |
| `#CYCLE` | Cột phụ thuộc chính nó qua các cột khác |
| `#VALUE` | Đối số sai, ví dụ `DATE(2026, 13, 1)`; cũng là mọi ngoại lệ khi chạy |

Lỗi hiện trong ô kèm tooltip, được **ghi vào file** bằng mã tiếng Anh, bị bỏ qua khi gộp. Chữ `#DIV0` gõ trong ô
văn bản vẫn là chữ.

### 4.4. Hàm

`FUNCTIONS` trong `functions.ts`. Tên theo Excel. Bảng này mở mãi mà không đổi cú pháp; tài liệu cho gợi ý (chữ ký, ví
dụ, mô tả Việt/Anh) nằm ở `FUNCTION_DOCS` trong `docs.ts`.

| Nhóm | Hàm |
| --- | --- |
| Logic | `IF` `IFS` `SWITCH` `AND` `OR` `NOT` `ISBLANK` `ISERROR` `ISNUMBER` `IFERROR` `COALESCE` |
| Số | `ROUND` `ROUNDUP` `ROUNDDOWN` `FLOOR` `CEILING` `INT` `ABS` `SQRT` `EXP` `LN` `LOG10` `SIGN` `MOD` `POWER` `CLAMP` `PI` |
| Gộp | `SUM` `AVERAGE` `MEDIAN` `MIN` `MAX` `STDEV` `COUNT` `COUNTA` `COUNTUNIQUE` — nhận cả danh sách lẫn nhiều đối số |
| Có điều kiện, danh sách | `SUMIF` `AVERAGEIF` `COUNTIF` `FILTER` `UNIQUE` `SORT` `LIST` `INDEX` |
| Tra cứu | `LOOKUP(khoá, cột_khoá, cột_giá_trị, [mặc định])` thay cho `VLOOKUP`/`XLOOKUP`/`INDEX+MATCH` |
| Chuỗi | `CONCAT` `JOIN` `LEN` `LEFT` `RIGHT` `MID` `UPPER` `LOWER` `TRIM` `REPLACE` `CONTAINS` `STARTSWITH` `SPLIT` `TEXT` `VALUE` |
| Ngày | `TODAY` `NOW` `DATE` `YEAR` `MONTH` `DAY` `HOUR` `MINUTE` `WEEKDAY` `WEEKNUM` `ISOWEEKNUM` `DAYS` `DATEADD` `EOMONTH` `NETWORKDAYS` |
| Tài chính | `PMT` `FV` `PV` `NPV` `IRR` |
| Hàng, biến | `PREV` `ROW` `LET` |
| Tên khác | `AVG` = `AVERAGE`, `SUBSTITUTE` = `REPLACE`, `CONCATENATE` = `CONCAT`, `TEXTJOIN` = `JOIN` |

Chi tiết đáng biết: `WEEKDAY` theo Excel (1 = Chủ nhật); `WEEKNUM` theo Excel, `ISOWEEKNUM` theo ISO; `TEXT` dùng dấu
của mẫu chứ không của giao diện (`TEXT(1234.5, "#,##0.00")` là `1,234.50` ở mọi máy) và hiểu mẫu ngày kiểu Excel
(`dd/mm/yyyy`, `hh:mm`, `mmm`). Không có `RAND()`: một giá trị đổi mỗi lần mở là file đổi mỗi lần mở.

### 4.5. Biên dịch và tính

- `compile(text, schema)` (`compile.ts`) tra mọi tên một lần, lúc gõ, và trả `Compiled { tree, deps, volatile }` hoặc
  `Problem { code, key, span }`. `Schema` là các cột của bảng, `self` (tên bảng) và `tables` (các bảng có tên khác
  trong note). `Deps` tách cột đọc ở hàng này (`row`), đọc cả cột (`whole`), đọc qua `PREV` (`prev`) và bảng khác
  (`tables`).
- `computeTable` (`formulas.ts`) sắp topo các cột công thức theo `deps`. Một cột cần chính nó qua `table[Self]` hay
  qua một vòng cột là `#CYCLE`, mọi cột trong vòng, phát hiện lúc biên dịch. `PREV([Y])` trong chính cột Y không phải
  vòng: tính từ trên xuống.
- Phần công thức đọc cả cột mà chỉ nối với hàng qua các ô nó nhắc (không `PREV`, không `ROW()`, không tên `LET` từ
  ngoài) được **nhớ theo giá trị các ô ấy** (`markMemo` trong `compile.ts`): `SUMIF(table[Giá], table[Loại] = [Loại])`
  tính một lần cho mỗi Loại khác nhau, không một lần cho mỗi hàng.
- `TODAY()` và `NOW()` là hàm bay hơi (`isVolatile`).

### 4.6. Bảng đọc bảng

`noteTables` xem mọi Rich Table trong note và quyết định bảng nào **không được ghi** (`held`): bảng đọc một tên mà hai
bảng cùng mang (`ambiguous`), đọc một bảng không đọc được vì chỉ đọc (`unreadable`), hoặc hai bảng đọc vòng nhau
(`cycle`, nếu ghi thì số tăng mỗi lần mở). Bảng bị giữ được để nguyên như file có, kèm thông báo trên bảng; ô "Tên
bảng" báo "đã có bảng tên này".

### 4.7. Đổi tên cột

Đổi tên viết lại mọi công thức nhắc tới cột, **theo token**, giữ nguyên khoảng trắng và chú thích (`renameInFormula`):
`[Cũ]`, `Cũ` trần, `table[Cũ]` và `<tên bảng này>[Cũ]`. Không đụng tới cột cùng tên của bảng khác hay biến `LET` trùng
tên. Bảng khác trong note đọc cột ấy qua tên bảng (`gia[Giá]`) cũng được viết lại (`renameQualified`,
`renameForeignColumn`), trong cùng một bước hoàn tác. Tên cột trong `sort`, `group`, `summary`, biểu đồ, pivot, board,
luật cũng đi theo.

---

## 5. Cột công thức được ghi vào file

### 5.1. Vì sao ghi

Để note đọc ở bất kỳ đâu — GitHub, Obsidian, Syn, chỉ mục tìm kiếm — đều có số đúng mà không cần chạy công thức.
Chân bảng thì **không** ghi: nó thuộc về view, và một bảng có nhiều view.

### 5.2. Khi nào ghi

- Plugin `richTableCompute` (`appendTransaction` trong `RichTableExtension.ts`): mọi giao dịch đổi một Rich Table
  được nối thêm một bước tính lại mọi bảng có công thức trong note. Lần sửa và giá trị mới nằm trong cùng một bước
  hoàn tác; bảng A đọc `gia[Giá]` theo kịp khi bảng `gia` đổi.
- `computeTable` chỉ ghi ô nào khác giá trị đang có (`sameCell` coi `<br>` và xuống dòng, khoảng trắng hai đầu là
  như nhau). Bảng đã đúng thì trả lại chính object ấy, và note không bị chạm.
- Khi một bảng có công thức được hiện ra, lệnh `refreshRichTables` gửi một lần làm mới **ngoài lịch sử hoàn tác**: cho
  `TODAY()`, và cho giá trị Syn hay máy khác ghi mà không tính. `NOW()` không được ghi lại chỉ vì mở note; chỉ khi sửa.

### 5.3. Giá trị có thể cũ

File được sửa ngoài trình soạn (Syn, sync, sửa tay) thì cột công thức cũ cho tới khi note được mở trong app. Mô tả
công cụ của Syn nói rõ điều này (§9).

---

## 6. View, lọc, sắp xếp, nhóm, chân bảng, luật màu

### 6.1. View

Tab phía trên bảng; thanh tab chỉ hiện khi có từ hai view. Mỗi view có bố cục, bộ lọc, sắp xếp, nhóm, cột ẩn, độ
rộng, độ cao hàng, chân bảng, luật màu (§2.4). Thêm, xoá, đổi thứ tự view bằng `addView`, `removeView`, `moveView`;
tuỳ chỉnh trong `ViewMenu.vue`.

### 6.2. Bộ lọc

`filter` của view là **một biểu thức** trong ngôn ngữ công thức. Thanh lọc (`FilterBar.vue`) hiện nó thành viên khi
được: `parseFilter` đọc đúng phần con "một cột, một phép so sánh, nối bằng `and`" mà `filterText` viết ra:

```
[Số tiền] > 100000 and [Loại] = "Ăn uống" and not ISBLANK([Hạn])
CONTAINS([Nhãn], "Công tác")      [Hạn] < DATE(2026, 10, 1)      [Đã trả] = true
```

Biểu thức nhiều hơn thế (`or`, phép tính, hàm) không thành viên được thì chạy như công thức (`formulaFilter`), sửa
dạng chữ từ nút Σ trên thanh lọc. Biểu thức không biên dịch được thì **không áp dụng gì** và báo (`filterUnread`):
áp nửa bộ lọc của người ta tệ hơn hiện hết. Ô tìm nhanh lọc trên mọi ô và không bao giờ lưu. Hàng vừa thêm vẫn hiện
dưới bộ lọc tới khi đổi bộ lọc (`keep`).

### 6.3. Sắp xếp và nhóm

Sắp nhiều khoá; ô trống luôn cuối, giá trị không khớp kiểu ngay trước ô trống; `select` sắp theo thứ tự `options`.
**Sắp trong view không đổi thứ tự hàng trong file** (thứ tự file là thứ `PREV` dùng); muốn đổi thì kéo hàng, hoặc "Áp
thứ tự này vào bảng" (`reorderRows`). Hàng chỉ kéo được khi view không sắp, không nhóm.

Nhóm một tầng theo một cột (`groupRows`), có tổng phụ ở chân nhóm, thu gọn được; cột ngày gom `by day/week/month/year`.
Lưới nhóm ô `multi` theo giá trị đầu, để mỗi hàng chỉ ở một chỗ; biểu đồ và board thì đếm hàng ở mọi nhóm của nó.

### 6.4. Chân bảng

Một loại gộp mỗi cột (`SummaryKind`, theo kiểu ở §3.1), **trên các hàng view đang hiện**. Chọn vùng thì thanh trạng
thái hiện Tổng · TB · Đếm · Min · Max của các ô số (`selectionStats`).

### 6.5. Luật tô màu

`Rule` (`rules.ts`), luật đầu tiên tô một hàng (hay một ô) thắng:

```yaml
rules:
  - { when: "[Số tiền] > 1000000", style: { row: red } }
  - { when: "[Hạn] < TODAY()", style: { cell: orange }, columns: [ Hạn ] }
  - { scale: [ green, red ], column: Số tiền }
```

`style.cell` mặc định tô các cột mà điều kiện nhắc tới. `scale` tô một cột số từ màu đầu ở giá trị nhỏ nhất tới màu
sau ở giá trị lớn nhất. Màu là tên trong `OPTION_COLORS`. Luật không biên dịch được thì không tô gì và hiện là hỏng
trong cài đặt view.

---

## 7. Biểu đồ, pivot, board

### 7.1. Nhóm và đo

`aggregate.ts` là một chỗ duy nhất làm ra cột biểu đồ, ô pivot và tổng phụ, nên chúng không bao giờ lệch nhau.

- `By`: một cột, cột ngày kèm khoảng: `Loại`, `Ngày by month` (ngoặc vuông tuỳ ý).
- `Measure`: `count`, hoặc `sum avg min max median` của một cột: `sum([Số tiền])`, `avg(Điểm)`; `average` = `avg`.

### 7.2. Biểu đồ

`ChartSpec`: `kind`, `x`, `y`, `series`, `stack`, `cumulative`.

| `kind` | Cần |
| --- | --- |
| `bar`, `hbar` | `x` (By), `y` (Measure), `series?`, `stack?` |
| `line`, `area` | `x` (thường là ngày), `y`, `series?`, `cumulative?` |
| `donut` | `x`, `y` |
| `scatter` | `x` và `y` đều là cột số, `series?` |
| `number` | `y`: một con số lớn |

`chartModel` gom sẵn dữ liệu; `ChartView.vue` chỉ vẽ (d3), không tự đọc bảng. Màu đi theo **thực thể**: một chuỗi giữ
màu theo vị trí của nó trong cả bảng, nên lọc bớt không đổi màu phần còn lại. Quá tám chuỗi thì gộp "Khác"; phân tán
dừng ở ba, donut ở sáu. Có tooltip, chú giải khi có từ hai chuỗi, nút "Số liệu" (bảng số cùng biểu đồ), xuất PNG
(`html-to-image`). Bấm một cột của **biểu đồ ghim** thu lưới về nhóm đó bằng một lọc tạm không lưu. Biểu đồ chỉ đọc.

### 7.3. Pivot và board

- `pivot`: hàng theo `rows`, cột theo `columns` (đều là By), mỗi ô một `value` (Measure). `PivotView.vue`.
- `board`: Kanban theo một cột `select`, mỗi lựa chọn một làn; kéo thẻ là đổi giá trị. Kéo bằng sự kiện pointer (cảm
  ứng không có kéo-thả HTML); bàn phím: Alt+←/→ chuyển thẻ sang làn bên. `BoardView.vue`.

---

## 8. Trong trình soạn

### 8.1. Node và đường đọc/ghi

- **Đọc:** `richTablePlugin` là một luật `core` của markdown-it: `table_open … table_close` ở cấp 0 mà token ngay sau
  là `html_block` bắt đầu bằng `<!-- rich-table` thì gộp thành một token mang nguồn của cả hai, render thành
  `<div data-type="rich-table" data-source="…">`. Phải gộp trước vì tiptap-markdown đưa khối HTML qua `DOMParser`, và
  chú thích sẽ mất. `richChartPlugin` làm tương tự cho `<!-- rich-chart`.
- **Node:** `richTable` là atom node có một thuộc tính `source` (nguồn Markdown nguyên văn) và một NodeView Vue; không
  phải `table/tableRow/tableCell` của ProseMirror. Mỗi lần sửa là một giao dịch đổi `source`, nên `Cmd+Z` trong và
  ngoài bảng là một ngăn xếp. `serialize` ghi `source` như có.
- **Chỗ đứng:** plugin `richTableTopLevel` từ chối giao dịch nào đặt **thêm** một Rich Table vào danh sách hay trích
  dẫn (ở đó dòng mang `- `/`> ` và không đọc lại được). Note đã có bảng ở chỗ sai vẫn sửa được ở mọi chỗ khác.
- **Hoàn tác khi bảng vừa đổi từ ngoài** (Syn, máy khác): bước hoàn tác được tính lại theo dòng và áp lên bản hiện tại
  (`rebase` trong `merge.ts`, LCS theo dòng); dòng xung đột thì giữ bên kia, bên không mất gì.

### 8.2. Lưới

Lưới là các `<div>` với `role="grid"`, mỗi hàng một CSS grid (`RichTableGrid.vue`, `RichTableRow.vue`); không dùng
`<table>` vì `content-visibility` không áp cho `display: table-row`. Đầu cột và cột dính dùng `position: sticky`. Hàng
dùng `content-visibility: auto` như `TaskListView.vue`: WebView không biết thuộc tính ấy thì vẽ mọi hàng (xem
`CLAUDE.md`). Hàng được memo theo mảng của nó, và `shareRows` giữ lại mảng của hàng không đổi sau mỗi lần đọc lại
nguồn, nên sửa một ô chỉ vẽ lại hàng đó. Menu nổi dùng `position: fixed` + `getBoundingClientRect()` (`FloatingPanel.vue`),
không dùng Popover API hay anchor positioning.

Bàn phím theo Excel/Sheets: mũi tên, `Enter`/`F2` vào sửa, gõ ký tự là thay ô, `Tab`, `Shift+mũi tên` mở rộng vùng,
`Delete`, `Cmd+D` điền xuống, `Cmd+Enter` áp cho cả vùng, `Space` đổi hộp kiểm, `Esc` thoát ra chọn cả khối, Menu key
hoặc `Shift+F10` mở menu ô. Tay kéo điền (`fillValues`): hai số hay hai ngày cách đều thì đi tiếp theo bước đó, một
ngày thì tăng từng ngày, chữ tận cùng bằng số (`Tuần 3`) thì đếm tiếp, còn lại lặp. Cột ẩn vẫn nằm trong DOM
(`display: none`) để chỉ số ô là chỉ số cột.

Trên điện thoại: lưới cuộn ngang, chạm để chọn, chạm lần nữa để sửa; mỗi hàng mở được thành một tờ (`RowSheet.vue`)
liệt kê mọi trường; trên desktop đó là nút ở đầu hàng.

### 8.3. Dán, chép, xuất

- **Dán** (`readClipboard`): `text/html` có `<table>` được đọc trước (giữ được ô có xuống dòng hay tab), rồi mới tới
  TSV. Dán nhiều hơn chỗ đang có thì tự thêm hàng/cột. Giá trị được ép về kiểu cột; không ép được thì giữ nguyên.
  Dán vào bảng trống có tiêu đề thì đặt tên cột, tên trùng thành `A, A 2, A 3`. Dán ngoài Rich Table vẫn ra bảng thường.
- **Chép ra:** TSV + HTML, để dán vào Sheets ra đúng ô.
- **Xuất** view đang xem (cột, hàng, thứ tự của view): CSV có BOM để Excel đọc đúng tiếng Việt, ô bắt đầu bằng `=`
  `+` `-` `@` mà không phải số được thêm `'` (`toCsv`); Excel qua lệnh `export_table_xlsx` (desktop, ẩn trên điện
  thoại), số là số, hộp kiểm là đúng/sai, ô bắt đầu bằng `=` ghi thành chữ, ghi vào thư mục tạm rồi chép sang chỗ
  người dùng chọn.

---

## 9. Syn sửa bảng

### 9.1. Đọc và viết cả note

`get_node` trả thân note: bảng pipe đọc được, chú thích cho biết kiểu và công thức. Mô tả tham số `body` của
`create_node`/`update_node` (`src-tauri/src/syn/tools.rs`) dặn: giữ chú thích; số ghi thô (`45000`), ngày
`YYYY-MM-DD`, `[x]`/`[ ]`; để trống ô cột `type: formula`, app sẽ tính.

### 9.2. `table_rows`

Thêm, sửa, xoá hàng **theo tên cột** mà không viết lại note (`src-tauri/src/syn/rich_table.rs`, `tool_table_rows` trong
`tools.rs`).

| Tham số | Nghĩa |
| --- | --- |
| `node_id` | Note (chỉ `.md`) |
| `table` | `name:` của bảng, hoặc số thứ tự từ 1; không có thì là bảng đầu. Tên không khớp thì lỗi kèm danh sách tên các bảng |
| `add` | Mảng `{cột: giá trị}` |
| `update` | Mảng `{ where: {…}, set: {…} }`; `where` bắt buộc |
| `delete` | Mảng `{cột: giá trị}`; hàng khớp bất kỳ cái nào bị xoá |

- Khớp là mọi cột được nêu đều bằng, so theo nghĩa (`same`): không phân biệt hoa thường, số theo giá trị, hộp kiểm
  `true/false` với `[x]/[ ]` (ô trống của cột hộp kiểm là chưa đánh), `<br>` như xuống dòng.
- Giá trị JSON được ghi theo §2.3 (`cell_of`): số thô, `true/false` thành `[x]/[ ]`, `|` thoát, xuống dòng thành `<br>`.
- **Giữ nguyên mọi dòng không đổi**, đệm khoảng trắng, `\r\n` và dấu khối (` ^abc123`) đi kèm hàng. Thêm một hàng là
  một dòng mới trong file.
- **Không ghi cột công thức**; các cột ấy được trả lại trong `formula_columns_skipped`. App tính khi note được mở; nếu
  note đang mở thì tính ngay khi nội dung mới được nạp.
- **Chặt hơn app:** bỏ qua bảng trong code fence, trong danh sách hay trích dẫn; chú thích phải ở ngay dòng dưới hàng
  cuối (bảng có dòng trống giữa bảng và chú thích thì app vẫn hiện, nhưng công cụ báo "không có Rich Table"); từ chối
  bảng có YAML hỏng hoặc `version` lớn hơn bản nó biết. Chỗ nào cách đọc theo dòng có thể khác parser của app thì nó
  nói "không có bảng" thay vì đoán.
- Kết quả: `Outcome { table, added, updated, deleted, columns, formula_columns_skipped }`.

Chính sách (`syn/policy.rs`): một công cụ ghi, nhóm `tables` (`syn/toolset.rs`), nên lượt nào không cần bảng thì không
tốn token khai báo; sau khi Syn đọc lời người ngoài thì lời gọi **được giữ lại cho người dùng duyệt** (`staged`);
nằm trong `ASK_BEFORE` của `syn/ambiguity.rs` như `update_node`: khi lượt chạy tìm thấy nhiều note có thể là đích,
Syn hỏi lại trước khi sửa.

---

## 10. Test

- `src/shared/rich-table/__tests__/`: `markdown.spec.ts` (đọc/ghi, giữ byte, chỉ đọc), `model.spec.ts`,
  `filter.spec.ts`, `ops.spec.ts`, `views.spec.ts` (lọc, nhóm, biểu đồ, luật), `merge.spec.ts`, `export.spec.ts`.
- `src/shared/formula/__tests__/formula.spec.ts`: ngôn ngữ và hàm.
- `src/mini-apps/note/editor/__tests__/richTable.spec.ts`: node trong trình soạn, mở-lưu không đổi byte, tính lại,
  hoàn tác.
- Test Rust trong `src-tauri/src/syn/rich_table.rs` cho `table_rows`.

---

## 11. Chưa làm

- Nhóm AND/OR lồng nhau bằng viên; hiện bộ lọc dạng công thức nói được mọi thứ.
- Công thức tuỳ chọn trên `values` cho chân bảng và trục `y` của biểu đồ.
- Ô số nhận `45k`, `1,5tr`.
- Bộ sưu tập Things dùng chung lưới và bộ máy này (gác lại, chưa thấy cần).
