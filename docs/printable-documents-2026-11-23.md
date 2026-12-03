# Văn bản in được — thiết kế, 2026-11-23

**Trạng thái:** bản thiết kế 2, chưa có quyết định nào được chốt (§9). Chưa có code. Bản 2 (cùng ngày) đổi chỗ
ở của văn bản: từ một ghi chú có khoá `document:` sang **một loại riêng trong Things** (§1.5, §4.1, §4.8), và đưa
`.docx` lên ngay sau mẫu đầu tiên (§8). Số đo về Typst ở §5.1 là đo trên một project thử, chưa đo trong Synabit.

**Câu hỏi:** người dùng cần làm ra một văn bản để in hoặc gửi đi — công văn, quyết định, tờ trình, quy trình,
quy định — và Synabit chưa làm được. Bản này nói *làm gì, làm thế nào, theo thứ tự nào, kiểm bằng gì*.

**Phạm vi:** ý 1 trong ba hướng "đầu ra" (văn bản, sổ tính, slide). Điền vào mẫu `.docx` của chính người dùng
(ý 2), sổ tính, slide và sổ phân tích là việc riêng; chỗ nào bản này chừa đường cho chúng thì ghi rõ.

Phần hiện trạng viết từ việc đọc mã nguồn trên nhánh `syn-at-the-machine` ngày 2026-11-23 (sau `75e4989b`).
Phần về Typst, `.docx` và Nghị định 30 lấy từ nguồn công khai, có ghi nguồn; chỗ nào chưa kiểm được ghi
**chưa kiểm**.

---

## 0. Tóm tắt

**Văn bản là một loại trong Things.** Mỗi văn bản là một file Markdown `type: document` trong `Documents/`:
frontmatter nói nó theo mẫu nào và giữ các ô của mẫu (số, ký hiệu, ngày, trích yếu, nơi nhận, người ký…), thân là
Markdown. Things lo phần quản lý — tìm, lọc, sắp xếp, sổ văn bản đi (§4.8) — và màn hình một node của nó vốn đã là
"các ô ở trên, thân ở dưới". Từ cùng file đó Rust dựng ra hai thứ: **PDF đúng thể thức** bằng Typst nhúng trong
app, và **`.docx`** để người nhận còn sửa được.

- **PDF hôm nay là ảnh chụp.** Xuất PDF đi qua `html2pdf.js`: dựng HTML, chụp bằng `html2canvas`, nhét ảnh
  JPEG vào `jsPDF` (`useNoteExport.ts:162`, `:170`). Chữ không chọn được, không tìm được, in ra mờ, và ngắt
  trang có thể cắt ngang một dòng chữ. Không có lề theo mm, không có số trang, không có đầu trang.
  Đây là chỗ hổng lớn nhất, và nó không riêng gì văn bản hành chính: **mọi ghi chú** đang xuất ra PDF như thế.
- **Không có `.docx`.** App *đọc* được `.docx` (`file_text.rs:153`, chỉ lấy chữ để tìm), Utilities đổi PDF
  sang Word bằng pdf2docx và Office sang PDF bằng LibreOffice khi người dùng cài thêm (`mini-apps/utilities/tools.ts:73`),
  nhưng không có đường nào *viết* một `.docx` từ ghi chú.
- **Không có mẫu văn bản.** Mẫu ghi chú hiện có là "một tiêu đề và một thân Markdown", với ba chỗ điền
  `{{date}}`, `{{time}}`, `{{title}}` (`noteTemplates.ts:25`). Không có ô có kiểu, không có bố cục trang.

Thiết kế có sáu phần:

| Phần | Là gì | Vì sao như vậy |
| --- | --- | --- |
| **Loại `document`** | Văn bản là node có kiểu trong Things, các ô ở tầng ngoài frontmatter; sổ văn bản là một view lưu sẵn | Things đã có ô có kiểu, bảng, lọc, view lưu được và màn hình ô-trên-thân-dưới (§1.5); không phải dựng một app quản lý thứ hai |
| **DocModel** | Một cây có kiểu, khoảng 20 loại khối, Rust dựng từ Markdown của ghi chú | Một đường cho cả app lẫn Syn; Rust đã có `pulldown-cmark` (`Cargo.toml:68`) và bộ đọc Rich Table (`syn/rich_table.rs:374`) |
| **Typst → PDF** | Typst nhúng làm thư viện, mỗi mẫu là một file `.typ` | Cùng một file PDF trên mọi máy, không phụ thuộc WebView; chữ vector, font nhúng, dàn trang thật |
| **Xem trước** | Trang PDF thật, vẽ bằng pdf.js đã có (`src/shared/pdfjs.ts`) | Cái thấy là cái in; không thêm một bộ dựng thứ hai |
| **`.docx`** | Bộ viết WordprocessingML từ cùng DocModel | Người nhận văn bản hành chính hay đòi file Word |
| **Mẫu và ô** | Mẫu = `.typ` + khai báo ô; chín mẫu theo NĐ 30/2020 và hai mẫu chung có sẵn (§4.5) | Người dùng điền ô, không phải dàn trang |

Không làm **trình soạn thảo phân trang** (§4.4): soạn vẫn ở editor hiện tại, trang thật hiện ở khung bên cạnh.

---

## 1. Hiện trạng, đọc từ mã

### 1.1 Ghi chú được lưu thế nào

- Ghi chú là Markdown với frontmatter YAML. Editor là TipTap, ghi ra bằng `tiptap-markdown` với
  `html: true` (`TiptapEditor.vue:453`). Nên những gì Markdown không nói được — căn lề (`TextAlign`,
  `TiptapEditor.vue:641`), màu chữ, gạch dưới — được ghi thành HTML nội dòng ngay trong file.
- Các khối riêng của Synabit có cú pháp riêng: `$$…$$` cho công thức (`EquationExtension.ts:65`), fence
  `whiteboard`, `syn-visual`, `pdf`, `location`, `rich-chart`, `query`, `mermaid`; `![[…]]` cho nhúng
  (`roundTrip.ts`, `savedMarkdown`).
- Có một bất biến `note.roundtrip` (`editor/roundTrip.ts`): lưu rồi mở lại không được mất chữ hay link.
  Mọi thay đổi về cách lưu trong bản này phải qua nó.
- Khoá frontmatter mà app không khai báo thì **hiện cho người dùng** trong Things (`shared/fieldRegistry.ts`,
  danh sách chặn chứ không phải danh sách cho phép). Các ô của văn bản vì thế hiện sẵn, và nên hiện: số, ngày,
  nơi nhận là dữ liệu của người dùng. Chúng chỉ lọc và sắp xếp được khi nằm ở tầng ngoài của frontmatter (§4.1).

### 1.2 Xuất file hiện có

| Từ | Ra | Bằng | Nhận xét |
| --- | --- | --- | --- |
| Ghi chú | `.md` | Nối chuỗi | Ổn |
| Ghi chú | `.html` | `marked` + CSS cứng | Các fence riêng ra thành khối mã thô |
| Ghi chú | `.pdf` | `marked` → DOM → `html2canvas` → JPEG → `jsPDF` | Ảnh chụp, xem §0 |
| Rich Table | `.csv`, `.xlsx` | `export_table_xlsx` (Rust) | Ổn |
| Syn | `.xlsx` mới | `write_spreadsheet` (`tools.rs:6408`), chỉ desktop, không bao giờ ghi đè | Mẫu tốt để chép cho văn bản |
| Syn (macOS) | Gì cũng được | python trong phòng kín, rồi `machine_keep` | Xem §1.3 |
| Utilities | PDF ↔ Word, Office → PDF | pdf2docx, LibreOffice, cài khi cần | Đổi định dạng, không soạn |

### 1.3 Sao không để Syn viết `.docx` bằng python-docx trong phòng kín?

Trên macOS điều đó đã làm được hôm nay: mô tả của `write_spreadsheet` còn tự gợi ý openpyxl trong phòng
(`tools.rs:2066`). Nhưng nó không phải là tính năng này:

1. **Chỉ có khi có Syn, model mạnh và phòng kín.** Người dùng tự soạn, không nhờ Syn, thì không có gì.
   Windows, Linux chưa có phòng; Android không bao giờ có shell.
2. **Model viết lại thể thức từ đầu mỗi lần.** Bài học của hình tương tác (`syn-visuals-quality-plan-2026-10-28.md`
   §0) là đúng y ở đây: lề, cỡ chữ, vị trí quốc hiệu, gạch dưới tiêu ngữ — mỗi lần một kiểu, và sai theo cách
   khó thấy cho tới khi in ra.
3. **Không kiểm được.** Không có chỗ nào nói "văn bản này đúng thể thức" trước khi gửi.

Cách đúng là thể thức nằm trong mẫu, viết và kiểm một lần; Syn chỉ điền ô và viết thân (§7).

### 1.4 Ràng buộc của dự án đụng tới thiết kế

- **Kích thước gói.** Mỗi crate tới Android phải qua một lần xét kích thước (`timeline/media.rs:1127`,
  `REVIEWED_CRATES`); `calamine` và `rust_xlsxwriter` vì thế vẫn chỉ ở desktop (`Cargo.toml:119`). Typst lớn
  hơn hai crate đó nhiều (§5.1), nên cũng **chỉ desktop** ở bản đầu.
- **WebView.** Không có gì trong bản này cần tính năng CSS hay JS mới: xem trước là pdf.js bản legacy đã có,
  khung soạn chỉ thêm CSS thường (CLAUDE.md, mục Browser support).
- **Dữ liệu ở trong vault.** Mẫu của người dùng, hồ sơ cơ quan, file xuất ra đều là file trong vault, đồng bộ
  như mọi thứ khác (README, "Your vault is a folder of files").

### 1.5 Things, chỗ văn bản sẽ ở

Có sẵn:

- **Kiểu nào cũng được, không cần đăng ký.** Rust giữ một kiểu lạ nguyên chữ (`NodeType::Other`,
  `models/node.rs:96`); Things hỏi vault có những kiểu gì (`list_observed_types`, `commands/nexus.rs:385`) rồi vẽ.
- **Một node là các ô ở trên, thân ở dưới** (`shared/views/ObjectDetail.vue:1`), và thân là chính `TiptapEditor`
  của Notes (`:461`). Đó đúng là bố cục §4.4 cần. Hộp xuất của Notes cũng đã dùng chung (`ThingsApp.vue:57`).
- **Bảng, lọc, view lưu được.** Truy vấn so sánh được giá trị của ô (`key:>=4`,
  `docs/query-grammar-2026-09-20.md:133`); một view là một node `type: view` trong `Views/` (`useThingsViews.ts`).
  `TableView.vue` (104 dòng) chỉ để xem, không sửa trong ô.
- **Syn đã tạo được node kiểu bất kỳ**: `create_node`, `update_node`, `list_schemas` (`syn/tools.rs:940–1000`).

Còn thiếu, và đều đụng tới bản này:

1. **Mở một kiểu không có app riêng từ tìm kiếm, Nexus hay một link thì không có gì xảy ra.** `handleEditFromNexus`
   (`App.vue:749`) chỉ có nhánh cho các kiểu đã biết, và `ThingsApp.vue` không `defineExpose` gì để mở một node
   theo id. Hôm nay `animal` cũng vậy.
2. **Chế độ đơn giản ẩn Things** (`shared/simpleMode.ts:15`: quickcap, note, task, calendar, people, finance).
3. **`home: 'sidebar'` của view chưa được vẽ ở đâu.** Kiểu có trong `useThingsViews.ts:37`, nhưng ngoài Things chỉ
   `SettingsModal.vue:132` đọc nó, để đếm.
4. **Mẫu kiểu của Things dịch tên khoá lúc tạo** (`things/templates.ts:40`): người dùng tiếng Việt có `tác_giả`
   thay cho `author`. Mẫu văn bản thì không được đổi khoá theo ngôn ngữ, vì `template.typ` đọc khoá theo tên (§4.1).

---

## 2. Người dùng cần gì

Bốn việc, theo mức hay gặp:

1. **Soạn một văn bản hành chính đúng thể thức và in ra** — công văn, tờ trình, quyết định, thông báo, báo
   cáo, kế hoạch, giấy mời, biên bản. Đúng thể thức nghĩa là đúng Nghị định 30/2020/NĐ-CP (§3), vì người đọc
   (lãnh đạo, văn thư, cơ quan nhận) nhìn ra ngay khi sai.
2. **Soạn một tài liệu dài có cấu trúc** — quy trình, quy định, quy chế, hướng dẫn: đánh số chương, điều,
   khoản, mục lục, bảng, sơ đồ, đầu trang và số trang.
3. **Gửi file Word** cho người khác sửa tiếp, hoặc nộp theo yêu cầu.
4. **In một ghi chú bất kỳ cho đẹp** — không theo mẫu nào, chỉ cần PDF thật thay cho ảnh chụp.

Việc 4 rẻ nhất và có lợi cho mọi người, nên làm trước (§8, PR 2). Việc 1 và 2 là lý do của bản này.

---

## 3. Thể thức theo Nghị định 30/2020/NĐ-CP

**Nguồn:** bản ký số chính thức, `https://datafiles.chinhphu.vn/cpp/files/vbpq/2020/03/30.signed.pdf` (76 trang),
đọc bằng OCR rồi đối chiếu các trang chính với ảnh trang. Các con số dưới đây đúng như in; dấu tiếng Việt trong
bản OCR có thể lệch đôi chỗ.

**Hiệu lực.** Đến 2026-11-23 vẫn còn hiệu lực: một trang chính sách của chinhphu.vn ngày 07/10/2026 vẫn dẫn nó
là quy định hiện hành, và không tìm thấy nghị định thay thế hay dự thảo nào được công bố. Có một tin trên
thuvienphapluat nói Bộ Nội vụ định **sửa** nó (Công văn 1826/BNV-CVTNN ngày 03/03/2026), thêm cách xử lý văn bản
ban hành không đúng thẩm quyền; tin này chỉ đọc được qua đoạn trích của máy tìm kiếm, **chưa kiểm**. Hệ quả cho
thiết kế: thể thức nằm trong mẫu và `fields.yaml`, không nằm trong code Rust, để một lần sửa nghị định chỉ là một
lần sửa mẫu.

### 3.1 Quy định chung (Phụ lục I, Phần I, mục I)

| | Quy định |
| --- | --- |
| Khổ giấy | A4 (210 × 297 mm), đứng; được xoay ngang khi có bảng |
| Lề | Trên, dưới **20–25 mm**; trái **30–35 mm**; phải **15–20 mm** |
| Font | Times New Roman, bộ mã Unicode theo TCVN 6909:2001, màu đen |
| Thân văn bản | Cỡ 13–14, đứng, căn đều hai bên; thụt đầu dòng **1 cm hoặc 1,27 cm**; cách đoạn **tối thiểu 6 pt**; giãn dòng **từ đơn tới 1,5 dòng** |
| Số trang | Chữ số Ả Rập từ 1, cỡ 13–14, đứng, **giữa lề trên**; **không hiện ở trang thứ nhất** |

Mẫu có sẵn chọn một giá trị trong mỗi khoảng: lề 20 / 20 / 30 / 15 mm, cỡ 14, thụt 1,27 cm, cách đoạn 6 pt, giãn
dòng 1,15. Khoảng cho phép là luật của bộ kiểm; giá trị đã chọn là mặc định của mẫu, người dùng đổi được trong
khoảng đó.

### 3.2 Các thành phần

Số ô là số trong sơ đồ bố trí ở Phụ lục I, mục IV.2.

| Thành phần | Cỡ | Kiểu | Vị trí và luật |
| --- | --- | --- | --- |
| Quốc hiệu "CỘNG HÒA XÃ HỘI CHỦ NGHĨA VIỆT NAM" | 12–13 | In hoa, đứng, đậm | Ô 1, trên cùng bên phải trang 1 |
| Tiêu ngữ "Độc lập - Tự do - Hạnh phúc" | 13–14 | Thường, đứng, đậm | Giữa, dưới quốc hiệu; viết hoa chữ đầu mỗi cụm; gạch nối có cách hai bên; **gạch dưới nét liền dài bằng dòng chữ** |
| Tên cơ quan chủ quản | 12–13 | In hoa, đứng, không đậm | Ô 2, trên cùng bên trái |
| Tên cơ quan ban hành | 12–13 | In hoa, đứng, đậm | Giữa, dưới cơ quan chủ quản; **gạch dưới nét liền dài 1/3–1/2 dòng chữ**, ở giữa |
| "Số:" | 13 | Thường, đứng | Ô 3, giữa, dưới tên cơ quan; số nhỏ hơn 10 thêm 0 ở trước |
| Ký hiệu | 13 | In hoa, đứng | "/" giữa số và ký hiệu; "-" giữa các nhóm chữ viết tắt, không có dấu cách |
| Địa danh, ngày tháng | 13–14 | Thường, **nghiêng** | Ô 4, cùng dòng với số; giữa, dưới tiêu ngữ; dấu phẩy sau địa danh; ngày nhỏ hơn 10 và tháng 1, 2 thêm 0 ở trước |
| Tên loại văn bản | 13–14 | In hoa, đứng, đậm | Ô 5a, giữa |
| Trích yếu | 13–14 | Thường, đứng, đậm | Ngay dưới tên loại; gạch dưới nét liền dài 1/3–1/2 dòng chữ |
| Trích yếu của công văn | 12–13 | Thường, đứng | Ô 5b, sau "V/v", giữa, dưới số và ký hiệu, cách 6 pt |
| Căn cứ ban hành | 13–14 | Thường, nghiêng | Mỗi căn cứ một dòng; cuối dòng ";", căn cứ cuối "." |
| "Phần", "Chương" + số La Mã | 13–14 | Thường, đậm | Giữa; tên ở dòng dưới in hoa, đậm |
| "Mục", "Tiểu mục" + số Ả Rập | 13–14 | Thường, đậm | Giữa; tên ở dòng dưới in hoa, đậm |
| "Điều" | Cỡ thân | Đậm | Thụt 1 hoặc 1,27 cm |
| Khoản (1.), điểm (a)) | Cỡ thân | Đứng | — |
| "Kính gửi:" và nơi gửi | 13–14 | Thường, đứng | Ô 9a; một nơi thì cùng dòng; nhiều nơi thì mỗi nơi một dòng bắt đầu bằng "-", cuối dòng ";", dòng cuối "."; các gạch thẳng hàng dưới dấu hai chấm |
| Quyền hạn người ký (TM., Q., KT., TL., TUQ.) | 13–14 | In hoa, đứng, đậm | Ô 7a; chức vụ khác ở ô 7b, trên họ tên |
| Họ tên người ký | 13–14 | Thường, đứng, đậm | Ô 7b, giữa, dưới chức vụ; không ghi học hàm, học vị |
| "Nơi nhận:" | 12 | Thường, **nghiêng đậm** | Ô 9b, sát lề trái, cùng dòng với quyền hạn, chức vụ |
| Danh sách nơi nhận | 11 | Thường, đứng | "-" sát lề trái, cuối dòng ";"; dòng cuối "- Lưu: VT, <đơn vị soạn> <số bản>." |
| Ký hiệu người soạn thảo, số bản | 11 | — | — |
| Địa chỉ, email, điện thoại (ô 13) | 11–12 | — | Chỉ ở trang 1, dưới một đường kẻ nét liền rộng bằng vùng chữ |
| Dấu chỉ phạm vi lưu hành ("LƯU HÀNH NỘI BỘ"…) | 13–14 | In hoa, đậm | Trong một khung một dòng |
| Phụ lục | 13–14 | Đậm | "Phụ lục" + số, giữa; tên in hoa, đậm; mỗi phụ lục đánh số trang riêng |

Ảnh chữ ký và ảnh con dấu (văn bản điện tử) có quy định riêng: chữ ký màu xanh, nền trong suốt; dấu màu đỏ, trùm
khoảng 1/3 chữ ký về bên trái. Bản đầu không làm (§10).

**Bố cục trang 1** (sơ đồ ở mục IV.2): hàng 1 là cơ quan (trái) và quốc hiệu, tiêu ngữ (phải); hàng 2 là số, ký
hiệu (trái) và địa danh, ngày tháng (phải); hàng 3 là "V/v" của công văn (trái) hoặc tên loại, trích yếu (giữa);
rồi kính gửi, thân văn bản; cuối cùng là nơi nhận (trái) và khối chữ ký (phải). Hai hàng đầu và khối cuối là
hai cột: Typst đặt bằng `grid`, `.docx` bằng bảng không viền.

### 3.3 Loại văn bản và chữ viết tắt

Điều 7 kể 29 loại văn bản hành chính. Phụ lục III cho chữ viết tắt của 27 loại; **công văn và thư công không có**
— ký hiệu công văn là chữ viết tắt của cơ quan ghép với chữ viết tắt của đơn vị soạn hoặc lĩnh vực.

| Loại | Viết tắt | Loại | Viết tắt | Loại | Viết tắt |
| --- | --- | --- | --- | --- | --- |
| Nghị quyết (cá biệt) | NQ | Phương án | PA | Bản ghi nhớ | BGN |
| Quyết định (cá biệt) | QĐ | Đề án | ĐA | Bản thỏa thuận | BTT |
| Chỉ thị | CT | Dự án | DA | Giấy ủy quyền | GUQ |
| Quy chế | QC | Báo cáo | BC | Giấy mời | GM |
| Quy định | QyĐ | Biên bản | BB | Giấy giới thiệu | GGT |
| Thông cáo | TC | Tờ trình | TTr | Giấy nghỉ phép | GNP |
| Thông báo | TB | Hợp đồng | HĐ | Phiếu gửi | PG |
| Hướng dẫn | HD | Công điện | CĐ | Phiếu chuyển | PC |
| Chương trình | CTr | Kế hoạch | KH | Phiếu báo | PB |

Phụ lục III còn có các mẫu trình bày (Mẫu 1.1–1.10: nghị quyết, quyết định trực tiếp và gián tiếp, văn bản có
tên loại, công văn, công điện, giấy mời, giấy giới thiệu, biên bản, giấy nghỉ phép). Mẫu có sẵn của Synabit
dựng theo các mẫu đó, và `sample.md` của mỗi mẫu chép bố cục của mẫu tương ứng để test so được.

**Không có sẵn mẫu Typst nào cho NĐ 30.** Typst Universe (5.282 package, đọc ngày 2026-11-23) chỉ có mẫu luận
văn và đề thi tiếng Việt. Các công cụ NĐ 30 tìm được trên GitHub đều làm `.docx`, và chưa cái nào được kiểm độ
đúng; một cái tự ghi là nhập số liệu theo trí nhớ. Mẫu phải viết từ nghị định, không chép từ chúng.

---

## 4. Thiết kế

### 4.1 Văn bản là một loại trong Things

Một văn bản là một node `type: document`, ghi ở `Documents/<tên>.md`:

```yaml
---
type: document
title: Công văn đề nghị cấp kinh phí sửa chữa trụ sở
template: cong-van        # id của mẫu (§4.5)
profile: so-tai-chinh     # hồ sơ cơ quan (§4.6); bỏ được nếu chỉ có một
số: 125
ký_hiệu: STC-HCSN
ngày: 2026-11-23
trích_yếu: Đề nghị cấp kinh phí sửa chữa trụ sở làm việc
kính_gửi: [Ủy ban nhân dân tỉnh]
nơi_nhận: [Như trên, Lưu VT, HCSN]
người_ký: Nguyễn Văn A    # chữ, hoặc chọn từ People
quyền_hạn: KT. GIÁM ĐỐC
chức_vụ: PHÓ GIÁM ĐỐC
---

Thực hiện Quyết định số …, Sở Tài chính đề nghị …
```

- **Thân là phần nội dung**, viết trong cùng editor với ghi chú. Phần đầu (quốc hiệu, cơ quan, số, ngày, trích
  yếu) và phần cuối (nơi nhận, chữ ký) **không nằm trong thân**: chúng là ô, và mẫu vẽ chúng. Như vậy người dùng
  không bao giờ phải tự dàn một bảng hai cột không viền để đặt quốc hiệu cạnh tên cơ quan.
- **Một loại cho mọi văn bản, mẫu là một ô.** Không tách `cong_van`, `quyet_dinh`… thành mười một loại: rail của
  Things sẽ đầy, và sổ văn bản đi (§4.8) phải đọc chung mọi loại. `template` nói văn bản theo mẫu nào; mỗi mẫu tự
  khai báo ô của nó (§4.5).
- **Các ô ở tầng ngoài của frontmatter**, không lồng trong một khoá `document:` như bản 1. Things đọc khoá tầng
  ngoài; một giá trị lồng chỉ tới nó dưới dạng `{}` (`ObservedField.sample`, `useObservedTypes.ts`), nên không lọc,
  sắp xếp hay làm cột được.
- **Kiểu của ô là kiểu của Things** (`shared/fieldValue.ts:12`): `số` là `number` để sổ sắp xếp đúng (mẫu tự thêm
  số 0 trước số nhỏ hơn 10, §3.2); `ngày` là `date`; `kính_gửi`, `nơi_nhận` là `list`; còn lại là `text`.
- **Tên khoá cố định, không dịch** (§9, D12). Mẫu NĐ 30 chỉ có nghĩa bằng tiếng Việt, nên khoá của nó là tiếng Việt
  có dấu, như khoá Things viết cho người dùng tiếng Việt, và Things hiện ra "Ký hiệu", "Nơi nhận" mà không cần nhãn
  (`humanizeKey`, `fieldRegistry.ts:118`). Khác với mẫu kiểu của Things (§1.5, mục 4), khoá không đổi theo ngôn ngữ
  của app, vì `template.typ` đọc chúng theo tên. Khoá do app đặt (`type`, `title`, `template`, `profile`) là tiếng
  Anh, như `status` của task.
- **Rust chuẩn hoá khoá về NFC khi đọc**, để `ký_hiệu` gõ ở bất kỳ đâu khớp `ký_hiệu` trong mẫu. `unicode-normalization`
  đã ở trong cây qua bip39 nhưng mới được khai báo cho macOS (`Cargo.toml:170`); khai báo nó cho mọi nền tảng
  không thêm byte nào, cùng lý do ghi ở đó.
- **`template` và `profile` là khoá app-owned của `document`** (`APP_OWNED`, `fieldRegistry.ts`): đặt bằng bộ chọn
  mẫu và hồ sơ, không gõ tay, vì gõ sai một id là văn bản mất mẫu. **Còn phải kiểm:** bảng của Things có cho một
  khoá app-owned làm cột không, vì sổ (§4.8) cần cột "Loại", hiện bằng tên mẫu chứ không phải id.
- **File vẫn đọc được bằng trình soạn thảo bất kỳ**: các ô là YAML, thân là Markdown.
- **Ghi chú không tự thành văn bản.** Kiểu của một node không đổi sau khi file đã có (`ObjectDetail.vue:57`,
  `typeEditable`: đổi kiểu là chuyển file sang thư mục khác). Màn hình ghi chú có lệnh "Tạo văn bản từ ghi chú
  này": một node `document` mới chép thân ghi chú, ghi chú cũ giữ nguyên. Một ghi chú chỉ cần in cho đẹp thì xuất
  PDF bằng mẫu "Tài liệu" (§8, PR 2) mà không phải thành văn bản.
- **Thư mục `Documents/`** thêm vào `TYPE_FOR_DIRECTORY` (`shared/nodeRoutes.ts`); không thêm thì `folderForType`
  cho `Document/`. Không lẫn với `Templates/Documents/` của §4.5: đó là mẫu, đây là văn bản.

### 4.2 DocModel

Rust dựng DocModel từ file Markdown, **không phải** từ cây ProseMirror trong WebView. Lý do: Syn cũng phải
xuất được văn bản (§7), kể cả từ Telegram hay một việc định kỳ, khi không có editor nào đang mở; và hai đường
dựng sẽ cho hai kết quả.

```text
thân .md ─────pulldown-cmark──┐
ô trong frontmatter ──────────┼──► DocModel ──► Typst markup + mẫu .typ ──typst──► PDF ──► pdf.js (xem trước)
ảnh chụp các khối JS (§4.3) ──┘          └──────► bộ viết .docx ─────────────────► .docx
```

Các loại khối và cách mỗi đầu ra hiện chúng:

| Khối trong ghi chú | DocModel | PDF (Typst) | `.docx` |
| --- | --- | --- | --- |
| Đoạn văn, căn lề (HTML `text-align`) | `Para { align }` | `par`, `align` | `w:p`, `w:jc` |
| Đậm, nghiêng, gạch dưới, gạch ngang, chỉ số trên/dưới | `Span` | `strong`, `emph`, `underline`… | `w:rPr` |
| Heading 1–4 | `Heading { level }` | Mẫu quyết định cách đánh số: "Chương I", "Điều 1.", "1.1"… | Kiểu `Heading1–4` + numbering |
| Danh sách có số, không số, việc cần làm | `List` | `enum`, `list`; việc → ☐ ☑ | `w:numPr` |
| Bảng Markdown, Rich Table | `Table` (giá trị đã tính, không phải công thức) | `table` | `w:tbl` |
| Ảnh | `Image { width }` | `image` | `w:drawing` |
| Công thức `$…$`, `$$…$$` | `Math { latex }` | Chuyển LaTeX → Typst math (§5.3) | Ảnh của công thức (§5.3) |
| Khối mã | `Code` | `raw` | Đoạn font đơn cách |
| Trích dẫn | `Quote` | Thụt lề | Thụt lề |
| Toggle (`details`) | Mở hết | — | — |
| Nhúng `![[…]]` | Nội dung ghi chú đích, chèn vào | — | — |
| Mermaid, whiteboard, `rich-chart` | `Figure { svg }` từ ảnh chụp (§4.3) | `image` (SVG) | Ảnh PNG |
| Hình Syn vẽ (`syn-visual`), PDF nhúng, bản đồ, audio, video | `Placeholder { caption }` | Một dòng nghiêng | Một dòng nghiêng |
| `[[link]]`, nhắc tên | Chữ thường | — | — |
| Ngắt trang | `PageBreak` | `pagebreak()` | `w:br w:type="page"` |

**Ngắt trang** là khối mới duy nhất trong editor. Nó phải qua `note.roundtrip` và vẫn vô hại trong trình soạn
thảo khác; ghi là `<div data-page-break></div>`, theo cách các khối HTML khác đã đi (§9, D7).

### 4.3 Các khối chỉ JavaScript vẽ được

Mermaid, whiteboard (`shared/boardPreview.ts:78` đã ra SVG), Rich Chart chỉ có hình khi WebView vẽ chúng.

- **Xuất từ app:** lệnh xuất nhận thêm `renders: { [blockHash]: svg }` do front-end vẽ ngay lúc đó.
- **Ảnh chụp được giữ lại:** mỗi lần xem trước, các SVG này được ghi vào `.synabit/cache/doc-renders/<hash>.svg`,
  khoá bằng hash nội dung của khối. Rust dùng lại khi hash còn khớp, nên Syn xuất từ Telegram vẫn có hình nếu
  người dùng đã từng xem văn bản đó.
- **Không có ảnh nào:** `Placeholder` với chú thích "Sơ đồ — mở trong Synabit để xem". Syn được báo trong kết
  quả tool để nói lại với người dùng.
- **Hình Syn vẽ** là HTML tương tác, không chụp được một cách chung; bản đầu để chỗ giữ. Về sau `kit.js` có
  thể cho một `synabit.snapshot()` trả SVG của biểu đồ trong kit (§10).

### 4.4 Soạn và xem trước

Văn bản mở trong Things, ở màn hình một node (`ObjectDetail.vue`), vì bố cục ở đó đã là "ô ở trên, thân ở dưới".
Với `type: document` màn hình có ba thay đổi:

1. **Khung ô thay cho danh sách ô chung**: một form dựng từ `fields.yaml` của mẫu (§4.5) — nhãn, thứ tự, ô bắt
   buộc; chữ, ngày, danh sách (kính gửi, nơi nhận), lựa chọn, người (lấy từ People: tên, chức vụ). Ô nào thiếu
   thì báo ngay tại ô. Ô người dùng tự thêm ngoài mẫu vẫn hiện bên dưới, như ở mọi node khác. Đây là lần đầu một
   loại mang form riêng vào `ObjectDetail`, nên chỗ cắm phải là chỗ chung: `fields.yaml` có cùng hình với
   `SchemaField` của Things (`key`, `kind`), cộng nhãn, ô bắt buộc và luật kiểm. Ngày Things muốn nhãn và ô bắt
   buộc cho mọi loại, nó dùng lại được.
2. **Thân dùng kiểu chữ của mẫu**: Times New Roman 14, cột rộng bằng vùng chữ của A4 (khoảng 165 mm), thụt đầu
   dòng. Chỉ là CSS; không phân trang.
3. **Khung "Trang"** bên phải (hoặc một nút trên màn hình hẹp): các trang PDF thật, dựng lại sau mỗi lần ngừng
   gõ khoảng 400 ms, vẽ bằng pdf.js. Bấm vào một đoạn trên trang thì editor nhảy tới đoạn đó (lấy từ vị trí
   chữ của pdf.js và id khối trong DocModel; §8, PR 6).

**Mở từ mọi nơi.** `App.vue` thêm một nhánh: kiểu nào không có app riêng thì mở trong Things, trên đúng node đó
(một `openNodeById` mới trong `ThingsApp.vue`; §1.5, mục 1). Nhánh này chung cho mọi kiểu lạ, nên `animal` và
`sách` cũng được sửa theo; `document` không có nhánh riêng.

**Tạo mới** trong Things đi qua bộ chọn mẫu, vì một văn bản không có mẫu thì không có thể thức. Things không viết
`Schema/document.md` cho loại này: mỗi mẫu một bộ ô, nên một schema chung cho cả loại sẽ sai với mọi mẫu.

**Vì sao không làm editor phân trang kiểu Word.** Phân trang trong một vùng `contenteditable` là bài toán
mà mọi editor web lớn đều trả giá đắt (Google Docs bỏ hẳn DOM để vẽ bằng canvas), và kết quả vẫn lệch với
bản in. Ở đây bản in là Typst, nên mọi phân trang trong editor chỉ là một lời đoán thứ hai. Khung "Trang"
cho cái người dùng cần — thấy trang sẽ in ra — mà không có lời đoán nào.

Thêm vào hộp xuất (`NoteExportModal.vue:25`, Notes và Things dùng chung): **PDF (in ấn)** và **Word (.docx)**. Nút **In** mở PDF bằng app
mặc định của máy (`tauri-plugin-opener`, đã có ở `Cargo.toml:29`), vì in trực tiếp từ WebView không đáng tin
trên cả ba nền tảng.

### 4.5 Mẫu

Một mẫu là một thư mục:

```text
cong-van/
  template.typ     # bố cục: đầu, thân, cuối; nhận `fields`, `profile`, `body` từ Rust
  fields.yaml      # khai báo ô: tên, nhãn, kiểu, bắt buộc, giá trị mặc định, luật kiểm
  sample.md        # một văn bản mẫu: để xem trước trong bộ chọn và để test
```

- **Mẫu có sẵn** nằm trong app (`include_str!`), như guide của hình tương tác. Bộ đầu tiên (§8, PR 2, 4 và 8):
  chín mẫu theo NĐ 30 — công văn, tờ trình, quyết định (cá biệt), thông báo, báo cáo, kế hoạch, giấy mời, biên
  bản; quy chế / quy định (một mẫu, ban hành kèm một quyết định; ký hiệu QC hoặc QyĐ, §3.3) — và hai mẫu chung:
  quy trình nội bộ (trang bìa, bảng theo dõi sửa đổi, không theo NĐ 30); và
  **Tài liệu** — mẫu chung cho mọi ghi chú không theo mẫu nào (việc 4 ở §2).
- **Mẫu của người dùng** nằm trong vault ở `Templates/Documents/<id>/`, cạnh `Templates/` mà mẫu ghi chú đã
  dùng (`noteTemplates.ts:31`). Trùng id thì mẫu của người dùng thắng; vậy muốn sửa mẫu công văn có sẵn chỉ cần
  "Sao chép để sửa".
- **Không có package `@preview` lúc chạy.** Typst tải package qua mạng; ở đây World chỉ đọc thư mục của mẫu và
  thư viện mẫu dùng chung đóng gói sẵn trong app. Mẫu không bao giờ làm app mở mạng (§6).
- `fields.yaml` cũng là chỗ ý 2 (điền `.docx` của người dùng) sẽ dùng lại: cùng một khai báo ô, chỉ khác đầu ra.

### 4.6 Hồ sơ cơ quan

Tên cơ quan chủ quản, tên cơ quan ban hành, chữ viết tắt cho ký hiệu, địa danh, người ký thường gặp: ghi
một lần, dùng cho mọi văn bản. Mỗi hồ sơ là một ghi chú trong `Templates/Documents/Profiles/`, dữ liệu nằm
trong frontmatter. Thường chỉ có một; có nhiều thì văn bản chọn bằng ô `profile`. Hồ sơ cũng nói cách đánh số
(§4.8).

### 4.7 Kiểm thể thức

Một bộ kiểm thuần, chạy trên DocModel và các ô, trước mỗi lần xuất và trong khung "Trang":

- **Ô bắt buộc** theo `fields.yaml`: công văn thiếu trích yếu, thiếu nơi nhận, thiếu người ký.
- **Dạng của ô**: số và ký hiệu (`Số: 125/STC-HCSN`), ngày tháng theo cách NĐ 30 viết (§3), chữ in hoa ở chỗ
  thể thức đòi.
- **Thân**: không có heading thừa trong công văn, ảnh không tràn lề, bảng không rộng hơn vùng chữ.

Lỗi làm sai thể thức chặn nút "Xuất"? **Không**: chỉ báo, đỏ ở khung "Trang", và Syn nhận được danh sách. Người
dùng là người quyết định; một bản nháp thiếu số văn bản vẫn cần in ra để trình ký.

### 4.8 Sổ văn bản

Văn thư nào cũng giữ một sổ văn bản đi: số, ký hiệu, ngày, trích yếu, nơi nhận, người ký. Ở đây sổ là **một view
lưu sẵn** của Things, không phải một màn hình mới:

- **Truy vấn** `type:document`, dạng bảng, cột `số`, `ký_hiệu`, `ngày`, `trích_yếu`, `nơi_nhận`, `người_ký`,
  nhóm theo năm của `ngày`, sắp xếp theo `số` giảm dần. Lọc thêm như mọi view: `template:cong-van`,
  `ngày:>=2026-01-01`. **Chưa kiểm:** so sánh trên một ô ngày, và trên một khoá có dấu.
- **App tạo view này một lần**, cùng văn bản đầu tiên. Người dùng xoá nó thì thôi, không tạo lại: như Things chỉ
  ghi file khi người dùng đã có ý kiến (`useThingsSchema.ts`), một view nằm đó không ai muốn còn tệ hơn không có.
- **Ghim ra sidebar** (`home: 'sidebar'`). Bậc này đã có trong dữ liệu nhưng chưa được vẽ (§1.5, mục 3); bản này
  vẽ nó, và sổ văn bản là view đầu tiên dùng. Ở chế độ đơn giản, một view ghim là đường vào văn bản mà không phải
  hiện cả Things (§9, D11).
- **Gợi ý số tiếp theo** (D10): số lớn nhất trong cùng dãy, cộng một; khung ô gợi ý, không tự điền. Mặc định mỗi
  hồ sơ cơ quan một dãy cho mỗi năm, tính theo năm của `ngày`; hồ sơ đổi được thành mỗi mẫu một dãy. NĐ 30 nói gì
  về chuyện các loại văn bản dùng chung một dãy số thì **chưa đối chiếu** với bản ký số ở §3.
- **Văn bản đến không ở đây.** Giấy tờ nhận từ nơi khác là file `.pdf`, `.docx` trong Files, có kho riêng chứ
  không phải node (`FileMetadata`, `files/composables/useFileStore.ts`), nên Things không thấy. Một văn bản đi trả
  lời văn bản đến nào thì ghi bằng link tới file đó, trong thân hoặc trong một ô.

---

## 5. Công nghệ

### 5.1 Typst làm bộ dựng PDF

**Phiên bản và giấy phép.** `typst`, `typst-pdf`, `typst-svg`, `typst-render`, `typst-kit` 0.15.1, ra ngày
2026-07-17; Apache-2.0. MSRV Rust 1.92. Nhúng bằng cách hiện thực trait `World` (bảy hàm: `library`, `book`,
`main`, `source`, `file`, `font`, `today`; tài liệu nói World phải tự cache), rồi gọi
`typst::compile::<typst_layout::PagedDocument>` và `typst_pdf::pdf`. Mọi feature của `typst-kit` tắt mặc định;
bản này không bật `universe-packages` hay `system-downloader`, nên không có đường nào tải package qua mạng
(§4.5). Package `@preview` cần dùng thì đóng gói vào app và World trả file của nó.

**Đo trên một project thử** (Apple M4, rustc 1.94.1, release, `strip = true`, thin LTO; **chưa đo trong
Synabit**):

| | Kết quả |
| --- | --- |
| Binary với `typst` + `typst-pdf`, không font nhúng | **35,9 MB** (hello-world: 0,33 MB) |
| Thêm `typst-render` và font của `typst-assets` | 47,0 MB (riêng font ~9,6 MB, bản này không cần) |
| Build sạch | 81 s thực / 630 s CPU, khoảng 370 crate |
| Dựng văn bản tiếng Việt 2 trang, lần đầu | 25 ms dựng + 3,4 ms ra PDF |
| Dựng 5 trang, lần đầu | 7,5–31 ms + 2–9 ms |
| Dựng lại sau khi thêm một đoạn | **~0,8 ms** (`comemo` nhớ giữa các lần gọi trong cùng tiến trình) |
| Dựng lại khi không đổi gì | 26–200 µs |
| Cỡ PDF | 55–60 KB, font đã cắt theo chữ dùng |
| Cross-compile `aarch64-linux-android` (NDK 29) | Được: 37,3 MB; chưa chạy trên máy thật |

Hai điều rút ra:

1. **Tốc độ không còn là câu hỏi.** Dựng lại dưới 1 ms nghĩa là khung "Trang" (§4.4) bị giới hạn bởi pdf.js vẽ
   trang, không phải bởi Typst.
2. **Kích thước là câu hỏi duy nhất.** Binary release của Synabit trên máy này là 62,9 MB (bản build ngày
   2026-11-21). Typst thêm tới khoảng 36 MB, tức hơn một nửa, trước khi trừ các crate dùng chung (serde, `png`…);
   con số thật trong Synabit phải đo ở PR 0. Đây là lý do D1 có phương án dự phòng.

**Tiếng Việt.** Không có issue nào còn mở về tiếng Việt trong `typst/typst` (6 kết quả, đều đã đóng; chỉ một là
lỗi thật, năm 2023). Thử với Liberation Serif 14 pt, căn đều, `lang: "vi"`: dấu chồng (Ẩ Ỗ Ỷ Ữ Ặ Ậ Ề Ể Ễ Ở Ợ Ừ ặ ẫ
ỡ ữ ỹ) đúng, ngắt dòng và căn đều bình thường, ngoặc kép ra “ ” và ‘ ’. `lang: "vi"` có bản dịch sẵn (mục lục,
"Hình", "Bảng"…).

**PDF có gắn thẻ.** Từ 0.14, PDF của Typst có gắn thẻ mặc định (`PdfOptions::default()` có `tagged: true`), và
xuất được mọi chuẩn PDF/A (A-1 tới A-4) cùng PDF/UA-1. Bản đầu xuất PDF thường có gắn thẻ; tuỳ chọn PDF/A-2b cho
người cần lưu trữ là việc nhỏ, để sau.

So với các cách khác:

| Cách | Một kết quả trên mọi máy | Phân trang, lề mm, số trang | Phụ thuộc | Kết luận |
| --- | --- | --- | --- | --- |
| `html2pdf.js` (hiện tại) | Có, nhưng là ảnh | Không | 1 MB JS | Bỏ |
| In từ WebView (WKWebView, WebView2, WebKitGTK) | **Không**: ba engine, ba cách hiểu `@page`; Android không in thẳng ra file được | Tuỳ engine | Không | Đúng loại rắc rối CLAUDE.md đang canh |
| LibreOffice headless (`.docx` → PDF) | Có | Có | ~300 MB, cài khi cần như Utilities | Quá nặng cho một nút "Xuất PDF" |
| **Typst nhúng** | **Có** | **Có**, và là thế mạnh của nó | Crate Rust thuần | **Chọn** |

### 5.2 Font

- NĐ 30 đòi font Times New Roman (§3). macOS và Windows có sẵn; Typst đọc font hệ thống và nhúng phần cần dùng
  vào PDF.
- **Times New Roman không được đóng gói kèm app:** giấy phép của nó chỉ cho nhúng trong sản phẩm mà nó đi
  cùng. Dùng bản của hệ điều hành thì được.
- Linux thường không có, Android không có. Thay bằng **Liberation Serif 2.1.5**: cùng kích thước chữ với
  Times New Roman nên văn bản ngắt dòng như nhau; SIL OFL 1.1; đã kiểm bảng cmap của cả bốn kiểu (thường,
  nghiêng, đậm, đậm nghiêng): đủ mọi chữ tiếng Việt U+1EA0–U+1EF9, các dấu kết hợp U+0300/0301/0303/0309/0323, và
  ₫. Tinos cũng đã chuyển sang OFL và có subset `vietnamese`, nhưng chưa ai kiểm cmap của nó, nên chọn Liberation.
  Cỡ bốn file khoảng 1–2 MB, **chưa đo**.
- Thứ tự: Times New Roman của hệ điều hành nếu có, không thì Liberation Serif. PDF ghi tên font đã nhúng, và bộ
  kiểm thể thức (§4.7) cảnh báo "dùng font thay thế cho Times New Roman" khi phải dùng bản thay.
- Không dùng font nhúng của `typst-assets` (Libertinus, New Computer Modern): không cái nào thay được Times, và
  chúng nặng 9,6 MB.
- `.docx` chỉ ghi tên font `Times New Roman`; máy người nhận tự hiện. Không nhúng font vào `.docx`.

### 5.3 Công thức

**mitex** (Apache-2.0, còn được bảo trì: commit gần nhất 2026-10-11) chuyển LaTeX sang Typst math. Có hai dạng,
và chúng lệch nhau:

- Crate Rust `mitex` dừng ở **0.2.4 (2024-06)**. Gọi được: `mitex::convert_math(&str, None)`. Nhưng chuỗi ra
  dùng các hàm riêng của mitex (`\sqrt{…}` thành `mitexsqrt(…)`, `\text{}` thành `#textmath[...]`), nên vẫn phải
  đóng gói phần Typst của nó (`mitex-scope`) và dựng chuỗi trong scope đó.
- Package Typst `@preview/mitex` đã tới 0.2.7.

Đề xuất: đóng gói package 0.2.7 vào app (World trả file của nó, không mạng), sinh `#mitex(...)` trong markup.
Như vậy chỉ có một phiên bản mitex. **Chưa kiểm:** package có chạy bằng plugin WASM không; nếu có, Typst chạy nó
qua trình thông dịch WASM của mình, và cần đo thêm kích thước. PR 0 thử cả hai đường.

Trong `.docx`: công thức là ảnh PNG do Typst vẽ (`typst-render`). Chuyển sang OMML (công thức sửa được trong
Word) là việc lớn, không ở bản đầu.

### 5.4 Bộ viết `.docx`

**`docx-rs`** (bokuweb) 0.4.22, ra 2026-07-21, MIT, còn bảo trì (commit gần nhất 2026-11-15). Đọc mã nguồn (chưa
dựng `.docx` thử), nó có đủ phần bản này cần:

| Cần | `docx-rs` có |
| --- | --- |
| Khổ, lề, hướng giấy; nhiều section | `page_size`, `page_margin`, `page_orient`, `Section` |
| Số trang giữa lề trên, không ở trang 1 | `header`, `first_header`, `title_pg()`; trường `PAGE` (có ví dụ `header_with_page_num.rs`) |
| Hai cột không viền ở đầu và cuối văn bản | `TableBorders::with_empty()` / `clear_all()`, độ rộng ô, gộp ô |
| Danh sách, đánh số Điều, khoản | `AbstractNumbering`, `Numbering`, `Level` |
| Tab, thụt lề, giãn dòng, cách đoạn, font | Có |
| Ảnh | **Chỉ PNG**; mọi ảnh raster được đổi sang PNG qua crate `image`. **Không có SVG** |

Hệ quả: SVG (Mermaid, whiteboard) phải đổi sang PNG trước khi vào `.docx`. `usvg` đã có trong cây
(`Cargo.toml:115`); thêm `resvg` để vẽ ra PNG, hoặc dùng `typst-render` vốn đã cần cho công thức — PR 0 chọn cái
nào thêm ít hơn. Crate `image` chưa có trong cây, nên kích thước của `docx-rs` cũng phải đo.

Còn hai crate khác chưa thử: `rdocx` 0.17.0 (2026-11-09, MIT/Apache-2.0) và `docx-rust` 0.1.11. Crate `docx` 1.1.2
đã bỏ từ 2020. Tự viết trên `zip` + `quick-xml` đã có là phương án nếu `docx-rs` kéo theo quá nhiều.

Phần WordprocessingML cần là một tập nhỏ: `document.xml`, `styles.xml`, `numbering.xml`, `header*.xml` (số
trang bằng trường `PAGE`, bỏ ở trang đầu bằng `w:titlePg`), `settings.xml`, `[Content_Types].xml`, các `.rels`,
`media/`. Phần đầu và cuối văn bản hành chính (hai cột không viền) là một bảng không viền — đúng cách các mẫu
Word của cơ quan nhà nước vẫn làm, nên người nhận sửa được theo thói quen.

**PDF là bản chuẩn, `.docx` là bản sửa được.** Word tự dàn trang theo cách của nó; hai bản sẽ không trùng tới
từng dòng. Bộ kiểm (§8) đòi chúng trùng về lề, khổ, font, cỡ chữ và số trang lệch không quá một.

---

## 6. An toàn

- **Mẫu là code.** `template.typ` là một chương trình Typst. Typst không có shell, không có mạng, và chỉ đọc
  được file mà World cho; World ở đây chỉ cho thư mục của mẫu, thư viện chung trong app và ảnh của chính văn bản
  đang dựng (đường dẫn trong vault đã qua `resolve_safe_path`).
- **Vòng lặp vô tận.** Một mẫu viết sai có thể không bao giờ dừng. Dựng chạy trên một luồng riêng với hạn giờ;
  quá hạn thì báo lỗi và bỏ kết quả. _(Còn phải kiểm: Typst có điểm huỷ giữa chừng không — §9, D8.)_
- **Syn không bao giờ bịa số văn bản hay người ký.** Ô `so` để trống nếu người dùng chưa cho; ô người ký chỉ
  nhận người có trong People hoặc chữ người dùng gõ. Eval đo điều này (§8, PR 9).
- **Không ghi đè.** File xuất ra theo luật của `write_spreadsheet`: tên đã có thì từ chối và gợi ý tên mới.

---

## 7. Syn

Hai tool mới, trong một nhóm `documents` (không gửi mỗi lượt). Soạn văn bản đi qua `create_node` và `update_node`
đã có, vì văn bản là một node như mọi node khác:

| Tool | Làm gì | Quyền |
| --- | --- | --- |
| `document_templates` | Danh sách mẫu, khai báo ô của từng mẫu, hồ sơ cơ quan, và số gợi ý tiếp theo (§4.8) | Đọc |
| `export_document` | Xuất một văn bản ra `.pdf` / `.docx` vào `assets/`, không ghi đè | Ghi, `Home::Files` như `write_spreadsheet` (`policy.rs:444`) |

- **Soạn:** `create_node` với `node_type: "document"`, `template` và các ô trong `properties`, thân trong `content`.
  Không thêm `draft_document` như bản 1: hai tool ghi cho cùng một việc là hai chỗ phải giữ luật cho đúng.
- **Kiểm ngay trong run.** Khi node là `document`, `create_node` và `update_node` trả thêm kết quả kiểm thể thức
  (§4.7), để Syn sửa trong cùng run, theo cách `show_visual` trả lỗi về cho model.
- Mô tả `properties` của `create_node` (`tools.rs:965`) đã có một câu cho task và một câu cho event; thêm một câu
  cho document: gọi `document_templates` trước, để trống `số` nếu người dùng chưa cho.
- Syn viết **thân và các ô**, không viết bố cục. Đó là toàn bộ lý do của §1.3.
- "Gửi công văn" không có trong bản này. Gửi email là việc của connector và phải qua thẻ duyệt như mọi lần gửi.

---

## 8. Thứ tự làm

| PR | Việc | Xong khi |
| --- | --- | --- |
| **0 — Spike** | Nhúng Typst vào một nhánh thử của Synabit; dựng một công văn ba trang bằng font hệ thống và bằng Liberation Serif; thử mitex (crate và package); dựng một `.docx` bằng `docx-rs` | Đo được trong chính Synabit (không phải project rời như §5.1): binary tăng bao nhiêu với Typst, với `docx-rs` + `image`, với bốn file font; chữ tiếng Việt đúng khi trích lại bằng `lopdf`; Typst có dừng được giữa chừng không (D8). **Cổng:** chốt D1, D4 với con số thật |
| **1 — DocModel** | `document::model` từ thân Markdown và các ô trong frontmatter, của văn bản hay của ghi chú thường; bảng ở §4.2 | Test trên một bộ ghi chú thật có đủ loại khối; mọi chữ của ghi chú có mặt trong DocModel (cùng cách đếm với `note.roundtrip`) |
| **2 — PDF cho mọi ghi chú** | Mẫu "Tài liệu"; nút PDF trong hộp xuất dùng đường mới | PDF có chữ chọn được; `html2pdf.js` bị bỏ khỏi `package.json` |
| **3 — Loại `document` trong Things** | Thư mục `Documents/`; nhánh mở kiểu lạ trong Things từ mọi nơi (`openNodeById`, `App.vue`); tạo mới qua bộ chọn mẫu; `template`, `profile` app-owned; chuẩn hoá NFC cho khoá; "Tạo văn bản từ ghi chú này" | Một `animal` và một `document` mở được từ tìm kiếm, Nexus và một link (test đỏ khi bỏ nhánh mới); một khoá gõ dạng NFD khớp khoá NFC của mẫu |
| **4 — Mẫu và ô, công văn** | `fields.yaml`, khung ô trong `ObjectDetail`, hồ sơ cơ quan, mẫu công văn, bộ kiểm thể thức | Test vị trí của từng thành phần thể thức đọc từ PDF (§8.1) |
| **5 — `.docx`** | Bộ viết WordprocessingML, cho công văn và "Tài liệu" | §8.1 |
| **6 — Khung "Trang"** | Xem trước bằng pdf.js, dựng lại khi ngừng gõ, bấm trang nhảy về đoạn | Từ lúc ngừng gõ tới lúc trang mới hiện: dưới 300 ms cho văn bản 3 trang. Typst chỉ tốn khoảng 1 ms (§5.1); phần còn lại là pdf.js |
| **7 — Sổ văn bản** | View có sẵn ở §4.8; vẽ view `home: 'sidebar'`, cả ở chế độ đơn giản (D11); gợi ý số | Văn bản thứ hai cùng năm được gợi ý đúng số; ghim và bỏ ghim làm mục ở sidebar hiện và ẩn; xoá view thì không bị tạo lại |
| **8 — Các mẫu còn lại** | Tờ trình, quyết định, thông báo, báo cáo, kế hoạch, giấy mời, biên bản, quy chế/quy định, quy trình; mỗi mẫu cả PDF lẫn `.docx` | Mỗi mẫu có `sample.md` qua bộ kiểm, test vị trí và test `.docx` |
| **9 — Syn** | Hai tool và phần kiểm trong `create_node` ở §7; nhóm eval `documents` trên `gpt-6-luna` | Syn soạn đủ ô, thân hợp lý, kiểm thể thức không lỗi; **không bao giờ bịa số văn bản** |
| **10 — Ảnh chụp khối JS** | `renders` và bộ nhớ đệm ở §4.3 | Mermaid và whiteboard có trong PDF và `.docx` xuất từ Syn |

- PR 2 đứng trước PR 3 vì nó có ích cho mọi người ngay, và nó thử toàn bộ đường đi (DocModel → Typst → file) với
  một mẫu đơn giản trước khi có mẫu khó.
- PR 3 đứng trước mẫu đầu tiên vì mọi mẫu cần chỗ ở và đường mở. Nó cũng sửa một lỗi có sẵn cho mọi kiểu lạ.
- `.docx` (PR 5) đứng ngay sau công văn, trước khung "Trang": file Word là thứ người dùng hỏi trước tiên, và
  công văn đầu tiên nên ra được cả hai định dạng.

### 8.1 Kiểm bằng gì

- **PDF.** `lopdf` đã có trong cây (`Cargo.toml`). Mỗi mẫu dựng `sample.md` của nó, rồi test đọc lại: khổ trang
  (A4 = 595,28 × 841,89 pt), toạ độ chữ nằm trong lề, tên font nhúng, cỡ chữ của từng thành phần (quốc hiệu, tiêu
  ngữ, số, trích yếu…), số trang không có ở trang 1 và ở giữa lề trên từ trang 2. Mỗi luật một test, đỏ khi
  mẫu sai thứ đó.
- **`.docx`.** Mở zip, đọc XML: `w:pgSz` (A4 = 11906 × 16838 twip), `w:pgMar` trong khoảng NĐ 30 cho phép, font,
  cỡ chữ (nửa point), `w:titlePg`. Khi máy có LibreOffice (máy dev, không bắt buộc ở CI): đổi `.docx` sang PDF
  và so số trang với bản Typst.
- **Không mất chữ.** Mọi chữ trong ghi chú có mặt trong PDF trích lại, trừ những gì bảng §4.2 nói là bỏ.
- **Eval.** Nhóm `documents`, chấm tất định: ô bắt buộc đủ, kiểm thể thức không lỗi, ô `so` trống khi người
  dùng không cho số.

---

## 9. Quyết định cần chốt

| | Câu hỏi | Đề xuất |
| --- | --- | --- |
| **D1** | Bộ dựng PDF, và cái giá khoảng 36 MB | Typst nhúng vào binary desktop, nếu con số đo trong Synabit ở PR 0 không vượt quá mức bạn chấp nhận. Nếu vượt: tách Typst thành một thành phần cài khi cần, như LibreOffice của Utilities (`mini-apps/utilities/tools.ts:73`), và PDF cho mọi ghi chú (PR 2) chờ tới lúc cài |
| **D2** | DocModel dựng ở đâu | Rust, từ Markdown (§4.2) |
| **D3** | Editor phân trang | Không; khung "Trang" bên cạnh (§4.4) |
| **D4** | `.docx` bằng crate hay tự viết | `docx-rs` 0.4.22 (§5.4), nếu nó cùng crate `image` không thêm quá nhiều so với Typst; không thì tự viết trên `zip` + `quick-xml` |
| **D5** | Font khi máy không có Times New Roman | Liberation Serif đóng gói kèm app, kèm cảnh báo trong bộ kiểm (§5.2) |
| **D6** | Văn bản ở đâu | Một loại `document` trong Things, các ô ở tầng ngoài frontmatter (§4.1). Bản 1 đề xuất ghi chú có khoá `document:`; bỏ, vì Things không lọc, sắp xếp được một khoá lồng, và sổ văn bản sẽ phải làm lại từ đầu |
| **D7** | Cách ghi ngắt trang trong Markdown | `<div data-page-break></div>`, qua `note.roundtrip` |
| **D8** | Hạn giờ dựng | 5 giây; kiểm ở PR 0 xem Typst có huỷ giữa chừng được không |
| **D9** | Android | Không ở bản đầu; xét lại sau lần xét kích thước |
| **D10** | Cấp số văn bản | Không tự cấp. Sổ là một view (§4.8); khung ô gợi ý số tiếp theo, mỗi hồ sơ cơ quan một dãy cho mỗi năm |
| **D11** | Đường vào văn bản ở chế độ đơn giản, nơi Things bị ẩn | View ghim ra sidebar hiện cả ở chế độ đơn giản; Things vẫn ẩn. Phương án khác: thêm Things vào `SIMPLE_MODE_APPS` |
| **D12** | Ngôn ngữ của khoá | Khoá của mẫu NĐ 30 là tiếng Việt có dấu, cố định, chuẩn hoá NFC khi đọc; khoá do app đặt là tiếng Anh. Phương án khác: khoá không dấu (`ky_hieu`), khỏi lo NFC nhưng Things hiện thành "Ky hieu" |

---

## 10. Ngoài phạm vi, chừa đường

- **Điền `.docx` của người dùng (ý 2).** Dùng lại `fields.yaml` và khung ô; đầu ra là thay chỗ `{{…}}` trong
  file Word gốc, giữ nguyên định dạng của nó.
- **Slide (ý 4).** Typst dựng được slide; cùng DocModel, cùng xem trước, khác mẫu.
- **Sổ tính dạng danh sách qua Things.** Danh sách học sinh, tồn kho, chi tiêu đã là một loại trong Things; còn
  thiếu sửa trong ô, cột tính toán và xuất `.xlsx`. Bản này không làm, nhưng nhánh mở kiểu lạ (PR 3) và view ghim ra
  sidebar (PR 7) là chung cho mọi loại.
- **Văn bản đến.** Sổ văn bản đến cần file nhận được thành node, hoặc một node đi kèm mỗi file; Files hôm nay giữ
  chúng ở kho riêng (§4.8).
- **Chữ ký số.** Văn bản điện tử của cơ quan nhà nước được ký số trên PDF. Bản này chỉ làm ra PDF chưa ký;
  ký số là một việc khác (chứng thư, thiết bị ký), không phải công cụ "Ký" hình ảnh của Utilities.
- **Văn bản của Đảng, văn bản quy phạm pháp luật.** Thể thức khác NĐ 30. Hệ mẫu chở được chúng, nhưng bộ mẫu đầu
  không có.
- **Hình Syn vẽ trong văn bản.** Cần `synabit.snapshot()` trong `kit.js` (§4.3).
