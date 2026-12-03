# Utilities

Utilities (id `utilities`, tên "Utilities" / "Tiện ích") là mini-app để thả file vào, chọn một việc, lấy file mới ra:
gộp và tách PDF, ký, che thông tin, nén ảnh, đổi định dạng video, chuẩn hoá âm lượng… Mọi thứ chạy trên máy, không
gửi file đi đâu; đó là lý do có nó thay vì dùng một trang web.

Ba nguyên tắc:

1. **Một khung chạy chung, nhiều tool khai báo.** Mỗi tool là một mục trong `TOOLS` (`tools.ts`); khung chung lo
   thả file, sắp thứ tự, chạy, tiến độ, huỷ và lưu.
2. **Tầng máy rẻ nhất làm được việc:** Rust trong app, rồi WebView (canvas, pdf.js), rồi Vision của macOS, rồi phòng
   kín của `syn/machine` cho chương trình lớn (LibreOffice, pdf2docx, ffmpeg). Tool không chạy được trên máy này vẫn
   hiện, kèm lý do.
3. **Không bao giờ ghi đè file gốc.** Kết quả nằm trong vùng tạm cho tới khi người dùng chọn nơi lưu.

Desktop. Không có trên điện thoại (không thuộc `MOBILE_APPS` trong `src/shared/platformScope.ts`). Tài liệu liên quan:
[`../architecture.md`](../architecture.md), [`../syn/overview.md`](../syn/overview.md) (công cụ của Syn, phòng kín).

---

## 1. File

### 1.1. Front end — `src/mini-apps/utilities/`

| File | Làm gì |
| --- | --- |
| `UtilitiesApp.vue` | Màn chính: lưới tool theo nhóm, thanh bên (ghim, gần đây, chưa lưu), ô tìm, nhận file thả vào |
| `tools.ts` | Registry `TOOLS` và mọi quyết định không cần màn hình: loại file, gợi ý, tìm, khoảng trang, tên kết quả, `availability` |
| `useWorkbench.ts` | Trạng thái module-level của tool đang mở: file, tuỳ chọn, lần chạy; nơi mỗi tool được chạy (`run`) |
| `api.ts` | Mỗi lệnh Rust một hàm; `onProgress` nghe sự kiện tiến độ |
| `handoff.ts` | Lối vào từ app khác: `toolsForFiles`, `openInUtilities` (menu chuột phải "Tiện ích ▸" của Files) |
| `render.ts`, `canvas.ts`, `photo.ts`, `marks.ts`, `straighten.ts` | Phần chạy trong WebView: vẽ trang PDF, nén/đổi cỡ ảnh, giảm màu PNG, ghi ngày chụp, vẽ chữ ký/dấu, nắn ảnh giấy tờ |
| `components/ToolView.vue` | Màn một tool (bốn trạng thái, §6.2); các vùng làm việc riêng: `PageGrid`, `PageBoard`, `PageFrame`, `SignBoard`, `FormBoard`, `RedactBoard`, `CropBox`, `CutoutPreview`, `DocPreview`, `IdPhotoBoard`, `BlurBoard`, `CollagePreview`, `ClipBoard` (thanh thời gian video/âm thanh) … |
| `components/ResultPanel.vue`, `SmartDrop.vue`, `FileCards.vue` | Màn kết quả; hộp "Làm gì với những file này?"; danh sách file |
| `constants.ts` | `KEEP_HOURS = 24`, khớp `workspace::KEEP_FOR` |

### 1.2. Rust — `src-tauri/src/utilities/` (bộ máy, không có Tauri)

| Module | Làm gì |
| --- | --- |
| `pdf.rs` | `assemble`: một hàm cho gộp, tách, sắp xếp, xoay, xoá trang; `save` (bỏ `/Prev`, `/XRefStm` để file không thành incremental) |
| `catalog.rs` | Mang theo mục lục, nhãn trang, ô form (đổi tên khi trùng), đích có tên, trạng thái layer khi gộp/tách |
| `images.rs` | JPEG → PDF không giải mã (DCTDecode), đọc hướng EXIF; 1, 2 hoặc 4 ảnh mỗi trang (`Layout`) |
| `compress.rs` | Lấy ảnh trong PDF ra, đặt ảnh nhỏ hơn (do WebView nén) vào chỗ cũ |
| `stamp.rs` | Watermark (ảnh RGBA thành XObject có SMask), số trang (chữ Helvetica), `place` (đặt ảnh lên trang) |
| `frame.rs` | `CropBox`, hoặc thu phóng mọi trang lên khổ giấy khác |
| `form.rs` | Điền form (`/V`, `/AS`, `NeedAppearances`) hoặc làm phẳng |
| `crypt.rs` | Mở PDF có mật khẩu (RC4, AES-128, AES-256), khoá bằng AES-256 R6 |
| `redact.rs` | Trang có ô che thành ảnh của chính nó, dọn object không còn ai trỏ tới |
| `searchable.rs` | Đặt chữ vô hình (Type0, `Identity-H`, `ToUnicode`) lên trang scan |
| `metadata.rs` | Bỏ EXIF/XMP/IPTC khỏi JPEG và PNG không mã hoá lại; `turn_jpeg` xoay JPEG bằng thẻ hướng |
| `vision.rs` (macOS) | Vision qua `objc2`: chủ thể, chữ, bốn góc giấy tờ, khuôn mặt; `abilities()` |
| `room.rs` (macOS) | LibreOffice và pdf2docx trong phòng kín |
| `video.rs` | Lập tham số ffmpeg (`plan`, `plan_merge`, `parse_probe`); trên macOS chạy chúng trong phòng; `EXTENSIONS` |
| `audio.rs` | Lập tham số ffmpeg cho âm thanh; phần chạy là của `video.rs`; `EXTENSIONS` |
| `workspace.rs` | Vùng tạm, `Job`/`Input`/`Output`, đặt tên (`clean_name`, `unused_path`), `sweep` |

Lối vào từ màn hình là `src-tauri/src/commands/utilities.rs` (mọi lệnh `utility_*`); lối vào của Syn là
`src-tauri/src/syn/utility.rs` (§7).

---

## 2. Mô hình tool

### 2.1. `ToolDef`

```ts
interface ToolDef {
  id: ToolId;                 // ghi xuống localStorage (ghim, gần đây) và vào job.json
  category: 'pdf' | 'convert' | 'image' | 'video' | 'audio';
  icon: Component;            // lucide
  accepts: InputKind;         // 'pdf' | 'image' | 'office' | 'video' | 'audio'
  alsoAccepts?: InputKind[];  // tool âm thanh nhận cả video (lấy track tiếng đầu)
  min: number; max?: number;  // số file
  workspace: 'files' | 'pages' | 'preview' | 'crop' | 'cutout' | 'frame' | 'board' | 'form'
           | 'idphoto' | 'imgmark' | 'collage' | 'imgblur' | 'clip';
  needs?: 'subject' | 'text' | 'libreoffice' | 'pdf2docx' | 'ffmpeg';
}
```

Tên, mô tả và chữ trên nút nằm trong file ngôn ngữ dưới `utilities.tools.<id>`. Chỉ tool đã làm mới có trong `TOOLS`:
lưới không bao giờ có thẻ "Sắp có".

### 2.2. Loại file

`kindOf(name)` theo đuôi: `pdf`; ảnh `jpg jpeg jfif png heic heif webp gif bmp tif tiff`; Office `docx doc odt rtf xlsx
xls ods csv pptx ppt odp`; video `VIDEO_EXTENSIONS` (khớp `utilities::video::EXTENSIONS`; `.ts` cố ý không có vì trong
vault đó là TypeScript, `.mts`/`.m2ts` thì có); âm thanh `AUDIO_EXTENSIONS` (khớp `utilities::audio::EXTENSIONS`).

### 2.3. Chạy được ở đây không

`availability(tool, vision, office)` trả một trong:

| Trạng thái | Khi | Thẻ hiện |
| --- | --- | --- |
| `ready` | Tool không `needs`, hoặc thứ nó cần có mặt | Bình thường |
| `not-mac` | Có `needs` mà không phải macOS (`utility_vision_status` trả `null`) | Mờ, "Chỉ macOS" |
| `old-mac` | Vision thiếu khả năng ấy, hoặc không có phòng (macOS dưới 14) | Mờ, "Cần macOS 14" |
| `needs-install` | Có phòng nhưng thiếu LibreOffice, pdf2docx hoặc ffmpeg | "Cần cài" |

Hai câu hỏi tới Rust, mỗi cái hỏi một lần: `utility_vision_status` → `VisionAbilities { subject, text, languages }`;
`utility_office_status` → `OfficeStatus { room, libreoffice, pdf2docx, ffmpeg }`. LibreOffice và ffmpeg (Homebrew)
người dùng tự cài; thẻ chỉ đường và có nút "Kiểm tra lại". pdf2docx có nút "Cài" trong app (§5.4). Tool không
`ready` không được gợi ý khi thả file hay trong menu của Files.

### 2.4. Gợi ý, tìm, tên kết quả

- `suggestionsFor(kind, count)`: tool nhận loại này và số file này, theo `SUGGESTION_ORDER`. Một PDF không có Gộp.
  `sortDrop` chọn loại chiếm nhiều nhất khi thả lẫn, và nói file nào bị để ra.
- `matches` tìm trên tên, mô tả, id, đã bỏ dấu (`fold`: "nen" khớp "Nén").
- `outputName(tool, firstInput, part?, ext?)`: `<tên gốc>-<việc>.<đuôi>`, chữ việc ASCII không dấu theo `SUFFIX`
  (`-gop`, `-phan`, `-xoay`, `-nen`, `-tach-nen`, `-chuan-am`…; rỗng thì chỉ đổi đuôi). Sửa được trước khi chạy và
  sau khi xong.
- `parseRanges("1-3, 5, 8-10", n)`: mỗi khoảng một file; lỗi nói phần nào sai.

---

## 3. Danh mục tool

Máy chạy: **R** = Rust (`utilities/`), **W** = WebView (canvas, pdf.js), **V** = Vision (macOS), **P** = phòng kín
(macOS 14+). Cột Syn: tool có trong `run_utility` (§7).

### 3.1. PDF

| id | Làm gì | Máy | Syn |
| --- | --- | --- | --- |
| `merge` | Gộp ≥ 2 PDF; tuỳ chọn mỗi file một mục mục lục mang tên file | R `pdf::assemble` + `catalog` | có |
| `split` | Tách theo khoảng, mỗi N trang, hoặc chọn trang | R `assemble` | có |
| `organize` | Sắp lại, xoá trang (lưới trang, kéo thả) | R `assemble` | có |
| `rotate` | Xoay cả file hoặc từng trang | R `assemble` | có |
| `compress` | Nén lại ảnh trong PDF theo mức (200/150/100 dpi, JPEG 0,85/0,7/0,5); file không nhẹ hơn thì báo "đã gọn" | R `compress` + W nén ảnh | không |
| `watermark` | Chữ (vẽ bằng font hệ thống, nên tiếng Việt đúng) hoặc logo; xoay, trong suốt, trừ trang đầu | W vẽ RGBA + R `stamp` | không |
| `numbers` | Đánh số trang: vị trí, mẫu (`{n}`, `{n} / {total}`, `Trang {n}`…), số bắt đầu, bỏ trang bìa | R `stamp` | có |
| `protect`, `unlock` | Khoá AES-256 R6 / mở khoá | R `crypt` | không (mật khẩu không đi qua hội thoại) |
| `sign` | Ký & điền: chữ ký vẽ tay (perfect-freehand) hoặc ảnh chữ ký, chữ, ngày, dấu tích; chữ ký chỉ giữ trong phiên | W vẽ + R `stamp::place` | không |
| `fillform` | Điền form PDF; giữ form hoặc làm phẳng | W pdf.js đọc ô + R `form` | không |
| `redact` | Kéo để che, hoặc tìm và che chữ, số điện thoại, email, số CCCD/CMND; có thể đọc lại chữ còn lại bằng Vision, xoá thông tin tài liệu | W vẽ trang 200 dpi + V + R `redact` | không |
| `pdfcrop` | Cắt lề trắng theo trang, một khung cho mọi trang, hoặc đưa lên A4/A5/Letter/Legal | W tìm lề + R `frame` | có (chỉ khổ giấy) |
| `ocr` | PDF scan thành PDF tìm được chữ, và/hoặc `.txt` | W vẽ trang + V + R `searchable` | không |

### 3.2. Chuyển đổi

| id | Làm gì | Máy | Syn |
| --- | --- | --- | --- |
| `office2pdf` | Word, Excel, PowerPoint, OpenDocument, CSV → PDF | P LibreOffice | có (Mac) |
| `pdf2word` | PDF có chữ → `.docx` | P pdf2docx | có (Mac) |
| `img2pdf` | Ảnh → PDF; JPEG nhúng nguyên, ảnh khác qua canvas ra JPEG; 1/2/4 ảnh mỗi trang; tuỳ chọn ảnh chụp giấy tờ (Vision tìm bốn góc, nắn phối cảnh) | R `images` (+ W, V) | có (chỉ JPEG) |
| `pdf2img` | Mỗi trang một PNG hoặc JPEG | W pdf.js | không |
| `pdf2text` | Chữ của PDF ra `.txt` | W pdf.js `pageText` | không |

### 3.3. Ảnh

| id | Làm gì | Máy | Syn |
| --- | --- | --- | --- |
| `removebg` | Tách nền | V mặt nạ chủ thể + W | không |
| `imgtext` | Lấy chữ từ ảnh ra `.txt` | V | không |
| `imgcompress` | Nén; PNG giữ định dạng được giảm màu; nén dưới một dung lượng (chia đôi chất lượng, rồi giảm cỡ); ảnh không nhẹ hơn thì giữ nguyên | W `canvas.ts`, `photo.ts` | không |
| `resize`, `crop`, `imgconvert` | Đổi cỡ, cắt (nhiều ảnh cùng khung), đổi định dạng | W | không |
| `exif` | Bỏ vị trí, máy ảnh, ngày; JPEG/PNG không mã hoá lại, ảnh khác vẽ lại | R `metadata` / W | có (JPEG, PNG) |
| `idphoto` | Ảnh thẻ 3×4, 4×6…: Vision tìm mặt đặt khung, thay nền, xuất 300 dpi và tờ 10×15 | V + W | không |
| `imgmark` | Đóng dấu ảnh, cùng tuỳ chọn với watermark PDF | W | không |
| `collage` | Ghép dọc, ngang, lưới, hoặc trên trang A4 200 dpi | W | không |
| `imgrotate` | Xoay/lật; JPEG không mất chất lượng bằng thẻ hướng | R `metadata::turn_jpeg` / W | có (JPEG) |
| `imgblur` | Làm mờ, ô vuông hoặc ô đen; Vision tìm mặt, kéo thêm vùng | V + W | không |

Các tool ảnh ghi lại ngày chụp vào EXIF của JPEG khi xuất (`photo.ts`), không ghi GPS. WebP chỉ ghi được khi WebView
ghi được; HEIC chỉ đọc được trên macOS.

### 3.4. Video và âm thanh (macOS 14+, ffmpeg)

| id | Làm gì |
| --- | --- |
| `vidcompress` | Theo chất lượng (CRF) hoặc dưới một dung lượng (hai lượt); cạnh ngắn tối đa 480–1440p theo hình đang hiển thị; H.264 hoặc HEVC (`hvc1`) |
| `vidtrim` | Cắt nhanh (lùi về key frame, chép nguyên) hoặc chính xác từng khung (nén lại) |
| `vidconvert` | MP4, MOV, MKV, WebM; chép nguyên khi container nhận được |
| `vidaudio` | Tách tiếng: M4A, MP3, WAV, FLAC, Opus |
| `vidmerge` | Ghép; cùng loại cùng cỡ thì nối nguyên (concat demuxer), khác thì nén lại |
| `vidgif` | Tối đa một phút, palette riêng |
| `vidrotate` | MP4/MOV chỉ sửa ma trận hiển thị, tức thì; định dạng khác nén lại |
| `vidmute`, `vidstrip`, `vidframes`, `vidloud` | Tắt tiếng; xoá vị trí, ngày, thiết bị (giữ hướng); một khung hoặc mỗi N giây (tối đa 500 ảnh); chỉnh tiếng, hình chép nguyên |
| `audconvert` | MP3, M4A, Opus, FLAC, ALAC, WAV, ba mức |
| `audtrim` | Cắt trên sóng âm, to dần/nhỏ dần |
| `audmerge` | Ghép, crossfade 0–5 giây |
| `audloud` | Podcast −16 LUFS, nhạc −14 LUFS (`loudnorm` hai lượt), giọng đều (`speechnorm`), hoặc ± dB có `alimiter` |
| `auddenoise`, `audsilence`, `audspeed`, `audring` | Lọc ồn (`afftdn`), rút ngắn khoảng lặng, 0,5×–2× giữ cao độ, nhạc chuông iPhone `.m4r` tối đa 40 giây |

Mọi tool video và âm thanh đều có trong `run_utility` trên Mac. Mọi tham số ffmpeg do Rust viết từ một `video::Task`
hoặc `audio::Task` cố định; màn hình chỉ chọn trong các lựa chọn. Input có tiền tố `file:` để tên file không bị đọc
như giao thức.

---

## 4. Một lần chạy

### 4.1. Vùng tạm trên đĩa

`<app_cache_dir>/utilities/` (`workspace.rs`):

```
utilities/
  in/<id>/<tên>          bản sao của mỗi file người dùng đưa vào; mỗi file một thư mục riêng
  jobs/<id>/             những gì một lần chạy làm ra
  jobs/<id>/job.json     Job { id, tool, createdMs, outputs: [Output { name, size, path }],
                               saved, savedTo?, originDir? }
```

Id là 32 chữ hex thường (`new_id`, kiểm bằng `is_id` trước khi ghép vào đường dẫn). Không nằm trong vault nên sync
không mang đi; thư mục cache đã nằm trong scope của asset protocol, nên WebView đọc được trang và ảnh ở đây. Trên APFS
`std::fs::copy` là clone, nên chép một PDF 300 MB không tốn gì. `sweep(KEEP_FOR)` (24 giờ) chạy mỗi lần màn hình hỏi
danh sách chưa lưu (`utility_results`).

### 4.2. File vào

Màn hình **không bao giờ đưa Rust một đường dẫn để đọc**. File vào workspace theo một trong các cách, rồi được gọi
bằng `Input.id`:

- `utility_pick_inputs(kinds, multiple)`: hộp thoại do Rust mở.
- `utility_stage`: byte do WebView gửi (kéo thả từ Finder), tên trong header `x-utility-name`; file lớn gửi từng khúc
  32 MB với `x-utility-append`, không giữ cả file trong WebView.
- `utility_add_from_vault(vault_path, paths)`: file mà Files hiện (trong vault hoặc thư mục nguồn), kiểm từng cái;
  file trong vault nhớ thư mục của nó vào `origin_dir`.
- `utility_input_from_output(job, output)`: kết quả của tool này thành đầu vào của tool sau ("Dùng tiếp với kết quả
  này"), không cần lưu ra trước.

### 4.3. Job, tiến độ, huỷ

1. `utility_new_job(tool)` tạo `Job` và đăng ký cờ dừng ngay, nên bấm Huỷ trước khi lần chạy tới Rust vẫn có tác dụng.
2. Màn hình gọi lệnh của tool với `job` (`utility_assemble`, `utility_watermark`, `utility_video`…). Lệnh tạo
   `Running`: kiểm id, và trên mọi đường ra (lỗi, panic, xong) quên cờ dừng; chưa xong thì xoá thư mục job dở.
3. Tiến độ là sự kiện `utility-progress { job, done, total }`, theo đơn vị thật (trang, ảnh, giây video); không nhảy lùi.
4. `utility_cancel(job)` bật cờ; vòng lặp kiểm cờ giữa từng trang/file. Job trong phòng thì cả nhóm tiến trình bị giết.
5. Phần WebView làm (ảnh, trang vẽ) được gửi về bằng `utility_put_output`, `utility_page_put`,
   `utility_compress_put` (byte thô qua IPC, tên và job trong header).

Rời một tool khi nó đang chạy (sang tool khác, về lưới, mở từ Files) là huỷ lần chạy; kết quả về sau khi đã huỷ bị bỏ.

### 4.4. Lưu

| Lệnh | Đích |
| --- | --- |
| `utility_save(job, output, destination)` | Đường dẫn từ hộp thoại lưu |
| `utility_save_all(job, folder)` | Mọi output vào một thư mục chọn qua hộp thoại |
| `utility_save_zip(job, destination)` | Một `.zip` (ZIP64 khi một file vượt 4 GiB) |
| `utility_save_beside(vault_path, job, output, name)` | Cạnh file gốc trong vault (`origin_dir`), rồi index |
| `utility_save_to_vault(vault_path, job, output, name)` | Vào `assets/` của vault, rồi index |

Ba lệnh lưu ra ngoài nằm trong `app_shell::gate::CHOSEN_ARGS`: đường dẫn phải là thứ người dùng vừa chọn trong hộp
thoại do Rust mở, gắn với đúng lệnh đã xin nó (`take_for`). Mọi lần lưu ghi ra file tạm rồi đổi tên; tên trùng thì
thêm ` (2)`, ` (3)` (`unused_path`). Không có lựa chọn ghi đè ở đâu cả. Đầu vào từ vault thì nút chính là "Lưu cạnh
file gốc"; từ ngoài thì "Lưu…". `utility_open` chỉ mở các đuôi mà tool tạo ra (output có thể do trang ghi, và mở một
`.command` là chạy nó). `utility_discard` bỏ một job; `utility_reveal_saved` hiện file đã lưu trong Finder.

---

## 5. Các tầng máy

### 5.1. Rust

PDF đọc bằng `lopdf`: Rust, không có mã C, lỗi trả về chứ không panic. Đây là tầng mặc định vì `lopdf` đã có trong
bản build, file đi từ đĩa vào đĩa không qua bộ nhớ WebView, và `run_utility` chỉ gọi được Rust. Có giới hạn số điểm ảnh
khi đóng dấu và khi giải nén ảnh. Không thêm image crate: ảnh xử lý trên canvas như `commands/thumbnails.rs`.

### 5.2. WebView

pdf.js (bản legacy qua `src/shared/pdfjs.ts`, xem `CLAUDE.md`) vẽ trang và đọc chữ bằng `pageText()`; bộ giải mã
JBIG2/JPEG 2000 ở `public/pdfjs/wasm/`, dùng chung qua `DOCUMENT_OPTIONS`. Mỗi trang được `cleanup()` sau khi vẽ. Ảnh
nạp từ `asset:` với `crossOrigin` để canvas đọc được điểm ảnh. Chữ tiếng Việt (watermark, chữ ký, số trên ảnh) được
vẽ ra ảnh bằng font hệ thống rồi Rust nhúng, vì font chuẩn của PDF chỉ có Latin-1 và `lopdf` không nhúng font. Làm mờ
không dùng `ctx.filter`.

### 5.3. Vision (macOS)

`vision.rs` gọi Vision qua `msg_send!` của `objc2` và vài hàm C của CoreGraphics/CoreVideo, không thêm crate. Lệnh:
`utility_subject_mask` (mặt nạ chủ thể, cần `VNGenerateForegroundInstanceMaskRequest`, macOS 14+),
`utility_recognize` (dòng chữ theo thứ tự đọc; ngôn ngữ `vi-VT`, `en-US` khi có), `utility_find_document` (bốn góc),
`utility_find_faces`. Điểm ảnh RGBA đi vào bằng byte thô, cỡ trong header `x-utility-size`.

### 5.4. Phòng kín (macOS 14+)

LibreOffice, pdf2docx và ffmpeg là chương trình lớn đọc file từ bất cứ đâu; chạy với quyền của app, một file độc hại
làm hỏng chúng sẽ có cả tài khoản người dùng. Nên chúng chạy trong phòng của `syn/machine`: không mạng, không thấy gì
của người dùng, chỉ thư mục của file. Không có model nào; lệnh cố định, chỉ file thay đổi.

- Phòng được dựng khi app mở (`commands::machine::setup`), không phụ thuộc công tắc Syn.
- **LibreOffice** (`room.rs`): tìm ở chỗ bộ cài đặt nó; phòng được đọc và chạy đúng gói đó, ghi file ống
  `OSL_PIPE_*`, và tra dịch vụ `launchservicesd` (`Cell::for_libreoffice`, đã đo bằng cách bỏ từng quyền). Tên phòng
  riêng cho mỗi file (`u-<16 hex>-<n>`).
- **pdf2docx**: một môi trường của `machine::env`, cài một lần khi người dùng bấm (`utility_install_pdf2docx`), qua
  phòng chỉ nối được kho gói Python; Rust chặn cài hai lần cùng lúc.
- **ffmpeg** (`video.rs`): bản của Homebrew, mà phòng kín đã đọc và chạy được. File vào qua một **cửa chỉ đọc**
  (`Cell::with_doors`) là thư mục `in/<id>/` của file, không chép video vào phòng. Chạy như job (`Rooms::start_job`):
  tối đa 8 giờ, tiến độ đọc từ `time=` của ffmpeg, tối đa `jobs::MOST_AT_ONCE` (3) job một lúc, quá thì báo "phòng
  đang bận". Kết quả chép ra bằng descriptor (`inside::copy_out`), không theo đường dẫn mà phòng có thể đã đổi. Job
  scope `utilities` không báo vào hội thoại (`tell_about_job`).
- Không huỷ được giữa chừng một lần LibreOffice hay pdf2docx.

---

## 6. Màn hình

### 6.1. Màn chính

Lưới tool theo năm nhóm (`CATEGORIES`), màu theo nhóm chỉ ở ô icon. Thanh bên: **Ghim** (mặc định `merge`, `split`,
`img2pdf`; khoá `synabit.utilities.pinned` trong `localStorage`), **Gần đây** (ba tool không trùng ghim; khoá
`synabit.utilities.recent`), **Chưa lưu** (job còn trong vùng tạm, kèm giờ còn lại). Mở một tool là query của route
(`?tool=merge`), nên nút back đi từ tool về lưới.

Thả file vào màn chính, hoặc "Chọn file…", mở `SmartDrop`: "Làm gì với những file này?", danh sách theo
`suggestionsFor`, phím ↑↓ ↵ và số để mở nhanh. Thả lên một tool đang mở thì file vào tool đó. Phím: `/` tìm, `Esc`
đóng hộp hoặc về lưới, `⌘↵` chạy; chỉ bắt khi app đang hiện (app được keep-alive).

### 6.2. Một tool: một màn, bốn trạng thái

`useWorkbench` giữ trạng thái `empty` → `loaded` → `running` → `done`. Từ `done` quay về `loaded` ("Sửa và chạy lại")
giữ file và tuỳ chọn. Nút chính trên header mang động từ và số lượng ("Gộp 3 file"), mờ khi chưa đủ `min`; "Thêm file"
ẩn khi đủ `max`. Khi chạy, file và tuỳ chọn `inert`, lớp tiến độ nằm ngoài vùng cuộn. Màn kết quả (`ResultPanel.vue`):
ảnh nhỏ, tên sửa được, dung lượng trước/sau, "Chưa lưu. Tự xoá sau 24 giờ", hàng nút lưu (§4.4), "Dùng tiếp với kết quả
này". Tool một-vào-một-ra nhận nhiều file và chạy lần lượt; một file hỏng có dòng lỗi riêng.

### 6.3. Từ Files

Menu chuột phải của Files có mục "Tiện ích ▸" với các tool `ready` cho loại file đã chọn (`toolsForFiles`, tối đa
bốn). Chọn một tool thì `openInUtilities` chép file qua `utility_add_from_vault`, mở tool với file đã điền, và kết quả
có nút "Lưu cạnh file gốc". `handoff.ts` chỉ nạp `useWorkbench` khi được dùng, nên mở Files không kéo theo pdf.js.

---

## 7. Syn: `run_utility`

`src-tauri/src/syn/utility.rs`. Gọi **đúng các lệnh của màn hình** (`commands::utilities`, generic theo runtime):
cùng workspace, cùng job có cờ dừng, cùng phòng kín. Nút dừng của Syn là cờ dừng của job.

| Tham số | Nghĩa |
| --- | --- |
| `tool` | Một id ở §3 |
| `files` | `node_id` hoặc đường dẫn trong vault, theo thứ tự tool dùng |
| `options` | Một object nhỏ cho mỗi tool, với mặc định của màn hình; Rust đọc thành đúng task có kiểu. Giá trị sai thì trả về các lựa chọn đúng |
| `name` | Tên kết quả, cho tool ra một file |

- **Vào:** chỉ file mà Files hiện (`enforce_within_roots`), kiểm loại (`Takes`). Chép vào vùng tạm như khi kéo từ Files.
- **Ra:** file mới cạnh file gốc đầu tiên, đặt tên như màn hình (`outputName`), hoặc vào `assets/` nếu file gốc ở thư
  mục nguồn ngoài vault. Không ghi đè; khung hình video vào một thư mục riêng; tối đa `MOST_KEPT` (500) file mỗi lần.
  Vùng tạm được dọn ngay sau đó. Model chỉ đọc lại tên và cỡ file.
- **Có:** `merge`, `split`, `organize`, `rotate`, `numbers`, `pdfcrop` (đưa lên khổ giấy), `img2pdf` (JPEG), `exif`
  (JPEG, PNG), `imgrotate` (JPEG); trên Mac thêm `office2pdf`, `pdf2word`, 11 tool video, 8 tool âm thanh. Mô tả công
  cụ liệt kê tuỳ chọn của từng tool và đổi theo nền tảng.
- **Không có** (`ON_SCREEN`): tool cần người nhìn màn hình hoặc vẽ trong WebView — `compress`, `watermark`, `sign`,
  `fillform`, `redact`, `ocr`, `pdf2img`, `pdf2text`, các tool ảnh canvas — và `protect`/`unlock`, vì mật khẩu gõ cho
  Syn sẽ nằm trong hội thoại và ở nhà cung cấp model. Hỏi tới, công cụ trả tên tool cần mở trong Utilities.
- **Chính sách** (`syn/policy.rs`): công cụ ghi, nhóm `utilities` (`syn/toolset.rs`, nạp qua `find_tools`; kéo theo
  nhóm `files` để tìm được file). Chỉ làm ra file mới, nên chạy được sau khi đọc lời người ngoài, từ Telegram và trong
  routine; bị khoá cùng app Files (`locked_with("file")`); engine chạy nó, nên một video được chờ tới xong. Không cho
  helper.

---

## 8. Test và file mẫu

- Rust: test đơn vị trong từng module của `src-tauri/src/utilities/`, `commands/utilities.rs`, `syn/utility.rs` (có
  test chạy thật trên vault tạm).
- Test `#[ignore]` chạy trên file thật, đọc đường dẫn từ biến môi trường `UTILITIES_*`: `pdf.rs` (`UTILITIES_SAMPLES`,
  `UTILITIES_OUT`), `crypt.rs`, `compress.rs`, `stamp.rs`, `form.rs`, `vision.rs`, `room.rs` (`real_office` với
  LibreOffice thật), `video.rs` (`real_ffmpeg`), `audio.rs` (`real_audio`).
- `scratch/utilities/` là thư mục mẫu **cục bộ, không vào git** (`.gitignore` bỏ `/scratch/`): PDF hợp đồng tiếng
  Việt, PDF khoá, file Office, ảnh và dữ liệu RGBA cho Vision, dùng làm đầu vào cho các test `#[ignore]` ở trên. Thiếu
  nó thì các test ấy không chạy được, và không gì khác phụ thuộc vào nó.
- Front end: `src/mini-apps/utilities/__tests__/` — `tools.spec.ts`, `workbench.spec.ts` (vòng đời lần chạy),
  `photo.spec.ts`, `straighten.spec.ts`.

---

## 9. Chưa làm

- Chép lời (whisper.cpp trong phòng kín); `SFSpeechRecognizer` tiếng Việt chỉ chạy qua máy chủ Apple.
- Lọc ồn bằng model (`arnndn`).
- Huỷ giữa chừng một lần LibreOffice/pdf2docx; dọn file ống `OSL_PIPE_*` bỏ lại khi LibreOffice bị giết.
- Nhúng font cho lớp chữ vô hình của `searchable.rs` (Acrobat có thể cảnh báo).
- Trần rõ ràng cho file rất lớn (`lopdf` nạp cả file vào RAM) và cho file độc hại cố ý (lồng sâu, zip bomb).
- Kéo file thả lên icon Utilities trên thanh app.
