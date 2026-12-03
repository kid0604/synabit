# Hình tương tác của Syn

Syn vẽ được hình tương tác ngay dưới câu trả lời: sơ đồ, biểu đồ dữ liệu của người dùng, giải thích có
thanh trượt, mô phỏng. Model viết một đoạn HTML/SVG kèm script; app chạy nó trong một khung cách ly, không
mạng, không IPC. Chỉ cho model mạnh, chỉ trên desktop.

Tài liệu cùng bộ: [overview](overview.md) (engine, gate, tool), [eval](eval.md) (nhóm `visuals` và bộ đo
chất lượng hình), [../architecture.md](../architecture.md).

---

## 1. Luồng một hình, từ đầu tới cuối

```text
câu hỏi ─► engine: visual::tool::offered? ─ không ─► không gửi hai tool
               │ có
               ▼
   model: find_tools("visuals") ─► visual_guide{kind, pattern} ─► (compute được nạp)
               ▼
   model: show_visual{title, kind, brief, html}
               ▼
   tool::show: guide đã đọc? brief hợp lệ? pattern đã đọc? ─► check::check(html)
               ▼
   look::look(html, proof) ─► khung ẩn synvisual://…/draft/<token>  (app)
                           └► node e2e/visualTrial.mjs, WebKit         (eval)
               ▼  synabit.lint → Lint{problems, expects, reported}
   lỗi làm hỏng hình / lỗi làm xấu còn lượt ─► trả về model sửa (tối đa 3 lần)
               ▼
   store::save ─► SynVisuals/<id>.md (node syn_visual)
               ▼
   kết quả tool: {shown, visual_id, reported, kept_with?}; bản ghi run chỉ giữ id
               ▼
   ChatPanel / MessageBubble: visualsIn(tool_calls_log) ─► <SynVisual> ─► iframe
       sandbox="allow-scripts" src=synvisual://localhost/v/<id>?theme=…
```

Mọi chỗ trong luồng đều đọc cùng một quyết định "run này có được vẽ không" (§2.3), và HTML của model chỉ
nằm ở một chỗ trên đĩa: node của hình (§9).

---

## 2. Ai được vẽ

### 2.1 Model: `Capability::visuals`

`syn/provider/capability.rs`: `of(model, hosted)` đặt `visuals = hosted && draws(id)`. `draws` là danh
sách họ model, không phải một ngưỡng đo:

- Claude: dòng `opus`, `sonnet`, `fable`, `mythos` (tên kiểu mới). Không Haiku, không 3.x.
- OpenAI: `gpt-` từ bản 5 trở lên, trừ tên có `mini` hoặc `nano`.
- Gemini: bản ≥ 2.5 và có `-pro`. Không Flash.
- Model chạy trên máy (`hosted = false`) không bao giờ vẽ, dù tên là gì.

Lý do là danh sách chứ không phải cửa sổ hay tools: một hình là cả trang HTML viết một lần, không có
renderer của app đỡ. Không thuộc tính nào trong bảng capability dự báo được khả năng đó.

`openai()` đọc `gpt-` từ bản 5 trở lên theo phiên bản: cửa sổ 400.000, tools, vision, reasoning. 400K là
số của GPT-5, dùng làm sàn cho các thế hệ sau. Trước đây `gpt-6-luna` rơi về "model lạ" (32K, không tools).
Test: `gpt_6_*` và bảng "who may draw" trong `capability.rs`.

### 2.2 Setting: `SynSettings.visuals`

`models/syn.rs`, `#[serde(default = "default_visuals")]`: mặc định **bật**, cả với file settings cũ. Công tắc
"Hình tương tác" trong `SynSettings.vue` (`data-syn-visuals`), ẩn trên điện thoại. Tắt nghĩa là không chạy
code model viết ở bất kỳ đâu: không gửi tool, và `SynVisual.vue` hiện ô giữ chỗ thay cho khung, cả trong
chat lẫn trong ghi chú giữ từ trước (§10.1).

### 2.3 Run: `visual::tool::offered`

```rust
capability.visuals && settings.visuals && cfg!(desktop) && surface == Surface::App && !sub_run
```

Một chỗ duy nhất quyết định. Không Telegram, không routine, không helper (`delegate`). Nơi đọc nó:

- `engine.rs`: tính `draws` khi dựng `all_tools`; bỏ `visual::tool::TOOLS` khỏi danh sách nếu `false`.
- `gate.rs`: hai tool đi nhánh `How::ShowVisual`; engine chạy chúng (chúng đọc run), không qua bảng
  `execute_tool`.
- `tool::read_guide(offered_here, …)` và `tool::show(…, offered_here, …)` hỏi lại: một run không được mời
  mà vẫn gọi đúng tên thì nhận `NOT_HERE` ("trả lời bằng chữ, Mermaid nếu cần hình").

Chính sách (`syn/policy.rs`):

| Tool | Dòng chính sách | Ý nghĩa |
| --- | --- | --- |
| `visual_guide` | `Policy::read(…, Home::Visuals).app_only().no_helper()` | chỉ là chữ |
| `show_visual` | `Policy::write(…, Home::Visuals).after_reading().engine()` | tạo một node; được phép sau khi đọc web/connector |

`show_visual` là `write` mà không qua thẻ giữ thay đổi: nó chỉ tạo node mới, không sửa gì có sẵn. Cho vẽ sau
khi đọc nội dung lạ vì khung không mang được dữ liệu ra ngoài (§5.3) và `check` chặn mọi URL ngoài trước
khi giữ (§4).

### 2.4 Nhóm tool

`toolset::Group::Visuals` (`"visuals"`, mô tả "draw an interactive visual under the answer…"). Không có từ
khoá tự nạp: model nạp nhóm qua `find_tools`. Khi `visual_guide` trả lời, hoặc `show_visual` giữ được hình,
engine nạp thêm `Group::Compute`: số hình hiện ra phải được tính bằng script, không nhẩm. Một hội thoại đã
có hình (`tool::drawn`) thì các lượt sau cũng có `compute` ngay từ đầu, và lịch sử gửi model có dòng nhắc
"số của hình do script tính, đừng đọc từ script" (`engine.rs`, quanh `drawn`).

---

## 3. Hai tool

Định nghĩa: `syn/tools.rs`, `visual_definitions()` (tên viết tay để `toolLabel.spec.ts` đọc được). Nhãn
hai thứ tiếng trong `toolLabel.ts`. Logic: `syn/visual/tool.rs`.

### 3.1 `visual_guide { kind, pattern }`

- `kind` ∈ `store::KINDS` = `diagram | chart | explainer | simulation`.
- `pattern` ∈ `store::PATTERNS` = `step | compare | decompose | zoom | areas | explore`: cách hình giải
  thích (từng bước, đặt cạnh nhau, tách phần, phóng to hiện tượng, vùng tô có số, hệ để chơi).
- Trả `{kind, pattern, guide}`, với `guide` = `guides/core.md` + `guides/<kind>.md` +
  `guides/patterns/<pattern>.md`, nạp bằng `include_str!`. Mỗi file pattern có phần bắt buộc và **một hình
  mẫu viết tay** trong khối ```` ```html ````: model chép ví dụ sát hơn làm theo luật.
- Hướng dẫn nằm sau một tool, không trong `prompt::RULES`, để không tốn gì ở câu hỏi trả lời bằng chữ và
  không đụng prefix được cache.

`core.md` dạy: khi nào vẽ, những gì khung cho (§6), các thành phần, những gì khung không có, bản thiết kế
(`brief`), "một mô hình, nhiều cách hiện" (định nghĩa mô hình một lần, giải bằng `synabit.solve`, thế ngược
bằng `synabit.expect`), luật trình bày, cách gọi `show_visual`.

### 3.2 `show_visual { title, kind, brief, html }`

`tool::show` kiểm theo thứ tự, mỗi bước trượt là một `{"error": …}` trả về model:

1. `offered_here`.
2. Tham số phải là object JSON (`unreadable`): provider giữ chuỗi không parse được
   (`openai::arguments_to_value`); lời báo nói số ký tự và lỗi parse.
3. `Tried::guide_read`: có `visual_guide` thành công trong run.
4. `Tried::refused_since_shown < MAX_TRIES` (= 3: lần đầu và hai lần sửa). Hết lượt thì "trả lời bằng chữ".
5. `title`, `kind`: lần gọi lại thiếu hai trường này thì lấy từ lần gọi gần nhất có chúng kể từ hình giữ
   gần nhất (`Tried::before`). `title` quá 120 ký tự thì cắt, không từ chối.
6. `brief` (`fn brief`): `point` ít nhất 4 từ, tối đa 240 ký tự, khác `title`; `pattern` hợp lệ; mỗi mục
   `proof` là `{name, value}` với `value` hữu hạn.
7. Pattern của `brief` phải đã được đọc qua `visual_guide` (`Tried::patterns_read`, một bit mỗi pattern).
8. `check::check(html)` (§4). Có `problems` thì trả `problems`, `warnings`, `tries_left`.
9. `look::look(html, &brief.proof)` (§8). Quyết định theo §8.2.
10. `store::save`. Trả `{shown: true, visual_id, warnings, note, reported, kept_with?}` hoặc
    `{…, not_looked_at: <lý do>}` khi không nhìn được.

`Tried` đọc lại từ `run.steps` mỗi lần gọi (`Tried::from_steps`), nên đúng cả khi run nối tiếp sau một lần
dừng.

### 3.3 Những gì được ghi lại

Tham số của một lần gọi tool bình thường được lưu ba lần: bước của run, `tool_calls_log` của hội thoại, và
`taint::Destinations` (những gì model tự viết). Với `show_visual`:

- Engine không gọi `destinations.note_authored` cho nó: HTML đi vào khung không mạng, không tới đích nào.
- Bước của run và `tool_calls_log` giữ `tool::compact(args, shown)` thay cho tham số:
  - giữ được: `{visual_id, title, kind}`;
  - bị từ chối: `{keys, title, kind, html_chars, html_start}` (400 ký tự đầu);
  - không phải JSON: `{unreadable, raw_chars, json_error, raw_start, raw_end}` (400 ký tự mỗi đầu).
- Trong run hiện tại, message `role:"tool"` gửi model vẫn đầy đủ, để model sửa được ở vòng sau.

Test trọn đường: `engine.rs` `a_visual_is_drawn_after_the_guide_and_kept_once` (không chuỗi HTML nào còn
trong bản ghi), `a_model_that_does_not_draw_keeps_no_visual`, `the_guide_brings_compute_before_the_visual`.

---

## 4. Đoạn HTML model viết

Một **fragment**: không `<html>`, `<head>`, `<body>` (có thì chỉ cảnh báo). Kit đã nạp sẵn. Thư viện chỉ
qua `/lib/d3.v7.min.js`, `/lib/katex.min.js`, `/lib/katex.min.css`. Dữ liệu viết thẳng vào hình.

`syn/visual/check.rs`, `check(html) -> Checked { problems, warnings }`, đọc bằng `scraper`. Đây không phải
bức tường thứ hai, khung mới là tường. Nó báo cho model trước khi giữ những gì sẽ không chạy trong khung.

| Loại | Luật |
| --- | --- |
| problem | rỗng; quá `MAX_CHARS` = 120.000 ký tự (trần đầu ra một lần gọi, không theo cửa sổ) |
| problem | không có phần tử HTML/SVG nào (ví dụ chỉ `[]`) |
| problem | `<form>`, `<iframe>`, `<frame>`, `<object>`, `<embed>`, `<base>`, `<meta http-equiv>` |
| problem | `src`, `href`, `xlink:href`, `srcset`, `poster`, `action`, `formaction`, `data`, `background`, `ping`, `url(…)` trong style, `@import` trỏ ra ngoài `""`, `#…`, `/lib/…`, `data:`, `blob:` |
| warning | trong script: `window.parent`, `window.top`, `parent.document`, `localStorage`, `sessionStorage`, `indexedDB`, `document.cookie`, `fetch(`, `XMLHttpRequest`, `WebSocket`, `eval(`, `new Function` |
| warning | có `<!doctype>`, `<html>`, `<head>`, `<body>` |

Model không ghi được node hình bằng đường khác: mọi kiểu `syn_*` là kiểu dành riêng
(`taint::reserved_type`), `create_node` / `update_node` từ chối.

---

## 5. Lắp ráp và giao thức `synvisual`

### 5.1 Vì sao một scheme riêng

`<iframe srcdoc>` và `blob:` kế thừa CSP của trang cha, mà CSP của app là `script-src 'self'`: script của
hình sẽ không chạy, và nới CSP của app là nới cho cả app. Nên hình được phục vụ từ một origin khác với CSP
riêng. Đăng ký trong `lib.rs`: `register_uri_scheme_protocol(syn::visual::protocol::SCHEME, …)` →
`protocol::handle`. URL là `synvisual://localhost/…` trên macOS và Linux, `http://synvisual.localhost/…`
trên Windows (`visualHost.visualOrigin`). Cả hai nằm trong `frame-src` của `tauri.conf.json`.

### 5.2 Đường dẫn

`protocol::answer(method, path, query, load)` là hàm thuần, test không cần webview. Chỉ `GET`; khác thì 405.

| Đường | Trả về |
| --- | --- |
| `/kit.js`, `/kit.css` | `assets::KIT_JS`, `assets::KIT_CSS` |
| `/lib/<tên>` | thư viện nhúng (§7), `Cache-Control: max-age=31536000, immutable` |
| `/v/<id>?theme=light\|dark` | `assemble(fragment, theme)`; `id` phải qua `store::is_id`, đọc bằng `store::load` trên vault đang mở (`app_shell::vault::global().current()`) |
| `/draft/<token>?theme=…` | `assemble(look::draft_page(token))`, chỉ khi token đang được nhìn (§8.3) |
| `/spike/attack`, `/spike/kit` | chỉ bản debug (§12) |
| mọi đường khác | 404 |

Mọi phản hồi, kể cả 404, mang `Content-Security-Policy: CSP`, `X-Content-Type-Options: nosniff`,
`Referrer-Policy: no-referrer`. Không đọc file nào ngoài node hình và tài nguyên nhúng; id/token khác 32
chữ hex thường thì không bao giờ tới loader.

### 5.3 CSP (`protocol::CSP`)

```text
default-src 'none';
script-src 'self' synvisual: http://synvisual.localhost 'unsafe-inline';
style-src  'self' synvisual: http://synvisual.localhost 'unsafe-inline';
img-src    'self' synvisual: http://synvisual.localhost data: blob:;
font-src   'self' synvisual: http://synvisual.localhost data:;
connect-src 'none'; form-action 'none'; base-uri 'none';
frame-ancestors tauri://localhost http://tauri.localhost https://tauri.localhost http://localhost:1420
```

- `connect-src 'none'`: không `fetch`, XHR, WebSocket, beacon; cũng không tới được IPC qua scheme của nó.
- Ảnh, font, style chỉ từ origin này và `data:`/`blob:`: một `url()` ra ngoài cũng là một request.
- Origin được ghi tên, không chỉ `'self'`: trong iframe sandbox origin là opaque, WebKit không khớp
  `'self'`, và `/kit.js` không chạy.
- Không `'unsafe-eval'`. `frame-src` rơi về `default-src 'none'`.
- `frame-ancestors`: chỉ trang của app được nhúng hình (pane duyệt web thì không).

`assemble` lặp lại CSP trong `<meta http-equiv>` (bỏ `frame-ancestors`, thứ meta không đặt được), cho một
WebView bỏ qua header của custom scheme. Test `the_policy_lets_nothing_out` khoá rằng mọi nguồn ngoài
`frame-ancestors` đều là origin này hoặc `data:`/`blob:`.

### 5.4 Trang lắp ráp (`protocol::assemble`)

```html
<!doctype html><html lang="vi" data-theme="light|dark"><head>
<meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="…">
<meta name="viewport" …><link rel="stylesheet" href="/kit.css"><script src="/kit.js"></script>
</head><body>
…fragment của model, nguyên văn…
</body></html>
```

Kit luôn nạp trước fragment. Theme lấy từ `?theme=dark` (khớp chính xác; mọi thứ khác là `light`), không gì
từ query đi vào trang. Host đổi theme sau đó bằng tin nhắn (§6.1).

### 5.5 Khung và những gì giữ nó lại

Khung: `<iframe sandbox="allow-scripts" referrerpolicy="no-referrer">`. Không `allow-same-origin`, forms,
popups, top navigation. Lớp chặn giữa hình và lệnh của app:

- **Khoá gọi lệnh** của Tauri, chỉ tiêm vào frame chính. Tauri coi mọi scheme app đăng ký là "local", và
  `app_shell::gate` phân theo webview (frame dùng chung webview với trang), nên khoá là thứ chặn kênh
  `window.webkit.messageHandlers.ipc` mà WebKit mở cho mọi frame. Trên macOS đây là lớp duy nhất ở chỗ đó.
- **Sandbox**: origin opaque; tới trang cha chỉ bằng `postMessage`.
- **CSP** ở §5.3: không mở được kết nối nào.

Hệ quả cho host: **không bao giờ gửi gì vào khung ngoài theme và locale**, không khoá, không token
(`visualHost.ts`). Host chỉ nhận tin nhắn có `event.source === iframe.contentWindow`; không tin `origin`
(khung sandbox có origin `null`). Mỗi lần nâng Tauri hoặc wry thì chạy lại trang tấn công (§12).

---

## 6. Kit (`syn/visual/kit.js`, `kit.css`)

Viết tay, không phụ thuộc gì. Đặt `window.synabit` (đóng băng bằng `Object.freeze`). Giữ `window.parent`
lúc nạp (`host`), vì một hình khai báo biến `parent` ở cấp ngoài cùng sẽ che `window.parent`.

### 6.1 Tin nhắn

JSON-RPC 2.0, tên theo chuẩn MCP Apps để host này một ngày hiện được view của một MCP App.

| Hướng | Tin nhắn | Nội dung |
| --- | --- | --- |
| khung → host | `ui/initialize` (request) | `protocolVersion: '2026-01-26'`; host trả `hostContext: {theme, locale}` |
| khung → host | `ui/notifications/initialized` | sau khi áp context |
| khung → host | `ui/notifications/size-changed` | `{height}`, từ `ResizeObserver` trên `body` |
| khung → host | `ui/message` (request) | `{role:'user', content:{type:'text', text}}` từ `synabit.ask`, tối đa 2.000 ký tự |
| khung → host | `synabit/error` | `{kind, message, where}`, từ `window.onerror`, `unhandledrejection`, và lỗi đi qua kit |
| khung → host | `synabit/lint` | kết quả `synabit.lint()` (§8.1) |
| khung → host | `synabit/selftest` | chỉ trang `/spike/kit` |
| host → khung | `ui/notifications/host-context-changed` | `{theme, locale}` khi app đổi theme/ngôn ngữ |

`ui/message` **không bao giờ tự gửi**: `visualHost.answer` gọi `events.ask`, `SynVisual` phát `ask`, và
`ChatPanel.prefill` điền vào ô chat cho người dùng tự bấm gửi. Một hình bị một trang web dắt không tự nói
chuyện được với Syn.

Mở như file đứng riêng (`host === window`), kit không chờ host: `ready` resolve ngay với theme/locale của
trang.

Lỗi: khung sandbox làm WebKit giấu thông điệp mọi lỗi script ("Script error."). Kit bọc mọi hàm của nó
bằng `guard(what, fn)`, nên lỗi ném trong thành phần, công cụ số hay callback kit gọi được ghi kèm thông
điệp và dòng (`in synabit.chart`, `in the controls callback`). Lỗi trong code riêng của hình vẫn chỉ là
"Script error.", kèm gợi ý tìm tên dùng trước khi khai báo.

### 6.2 `window.synabit`

| Thành viên | Làm gì |
| --- | --- |
| `ready`, `theme`, `locale`, `onContext(fn)` | context của host; `onContext` được gọi mỗi lần đổi |
| `ask(text)` | câu hỏi tiếp, vào ô chat (§6.1) |
| `number(value, digits)` | định dạng theo locale, làm tròn (mặc định 2 chữ số), không bao giờ "-0" |
| `color(name)` | giá trị hiện tại của token `--name`, cho canvas |
| `expect(name, actual, expected, tolerance?)` | một khẳng định tự kiểm; dung sai mặc định `1e-9·max(1,|expected|)`; gọi lại cùng tên thì lần cuối thắng; tối đa 100 |
| `report({name: value})` | các số hình hiện ra, theo tên; số hoặc chuỗi; tối đa 50 |
| `lint({controls?, proof?})` | §8.1 |
| `layout(el, 'side'\|'stack'\|'compare')` | trả slot: `{controls, stats, stage}` hoặc `{controls, a, aStats, b, bStats}` |
| `controls(el, specs, onChange)` | thanh trượt có nhãn, giá trị, đơn vị, khoảng, `help`, `presets`; `options` cho select; `type:'checkbox'`; gọi `onChange` ngay và mỗi lần đổi |
| `stats(el, items)` | ô số `{label, value, unit, digits, note}` |
| `chart(el, opts)` | trục có đơn vị và vạch tròn, lề theo nhãn, chú giải có màu; nhiều `panels` chung trục x; `series` từ `fn` hoặc `points` (`[x,y]` hoặc `{x,y}`); `areas` giữa hai đường hoặc một đường và một mức số; `marks` tự tránh nhau; `x.categories` cho cột; đường và vùng cắt theo vùng vẽ; rộng theo chỗ vẽ, tối đa 960 |
| `stepper(el, {steps, render})` | bước tính trước, bước 0 là trạng thái đầu; lùi / tiếp / tự chạy, "bước i / n" |
| `graph(el, {nodes, edges, directed, state, legend})` | màu nút theo `done|current|seen|todo`, cạnh theo `chosen|active|rejected|idle`; trọng số trong ô; mũi tên chỉ khi `directed` |
| `solve(f, lo, hi)` | nghiệm bằng chia đôi; hai đầu cùng dấu thì quét tìm chỗ đổi dấu, không có thì báo lỗi |
| `peak(f, lo, hi, which)` | cực trị: quét cả đoạn rồi tinh chỉnh |
| `integrate(f, a, b, n)` | Simpson |
| `ode(rates, state, t0, t1, opts)` | RK4, hoặc velocity Verlet khi có `pairs` |
| `sim(el, opts)` | mô phỏng chạy / dừng / đặt lại, bước cố định, hiện bất biến và độ lệch |

Mỗi thành phần vẽ trọn vào phần tử được đưa, thay thứ đang có; gọi lại để vẽ lại. Màu chữ trong SVG của kit
đặt bằng `style` vì `kit.css` đặt mọi `svg text` về màu chữ và stylesheet thắng thuộc tính. Test:
`src/shared/syn/__tests__/visualKit.spec.ts`.

### 6.3 `kit.css`

Token theo hai theme, giá trị lấy từ `src/style.css`, chọn bằng `:root[data-theme="dark"]`: `--text`,
`--text-2`, `--muted`, `--surface`, `--surface-alt`, `--surface-hover`, `--border`, `--accent`, `--danger`,
`--success`, `--warning`, `--info`, `--grid`, màu phân loại `--c1`…`--c6` (theo thứ tự, không quay vòng),
`--radius`, `--font`, `--mono`. Kiểu mặc định cho `button`, `select`, `input[type=range]`; lớp `.row`,
`.stat`, `.muted`. Hình không bao giờ tô màu cứng: màu cứng không đọc được ở một trong hai theme (lint
`fixed-colour`).

---

## 7. Thư viện đóng gói

`syn/visual/assets.rs`. Không CDN: Synabit là local-first và hình không có mạng.

- `LIBRARIES` (chỉ `#[cfg(desktop)]`; trên điện thoại là mảng rỗng, bản Android không nặng thêm):
  `d3.v7.min.js` (7.9.0), `katex.min.js` + `katex.min.css` (0.16.47), 20 font KaTeX `.woff2` dưới
  `fonts/`. Tất cả `include_bytes!` từ `syn/visual/lib/`.
- Vendor vào repo, không chép lúc build, để build Rust không cần `node_modules`. Cập nhật là chép lại từ
  `node_modules`; `src/shared/syn/__tests__/visualAssets.spec.ts` báo khi lệch.
- `assets::standalone(fragment, theme)`: một file HTML tự đủ, kit và kit.css nhúng inline, `<script
  src="/lib/…">` thay bằng script inline, KaTeX CSS inline với font thành `data:font/woff2;base64,…` (bỏ
  fallback woff/ttf). Dùng cho nút "Tải về .html" (`syn_visual_export`), cho `SYN_EVAL_KEEP`, và cho bước
  nhìn hình trong eval.

---

## 8. Tự kiểm trước khi giữ

`check` đọc HTML, không biết script vẽ ra gì. `synabit.lint` chạy trong trang sau khi hình đã vẽ và tìm
những lỗi không cần biết câu hỏi cũng thấy. `look.rs` vẽ bản nháp ở chỗ không ai thấy, đọc lint, và trả
cho model khi nó còn sửa được.

### 8.1 `synabit.lint({ controls, proof })`

Chờ `ready`, chờ hai animation frame và 150 ms, chạy mọi check; nếu `controls: true` thì dùng thử từng điều
khiển rồi chạy lại các check ở trạng thái điều khiển để lại. Gửi `synabit/lint` với
`{problems: [{check, detail}], expects: [...], reported: {...}}`.

| Check | Bắt gì | Loại (§8.2) |
| --- | --- | --- |
| `empty` | không phần tử nào có kích thước | hỏng |
| `error` | lỗi đã ghi qua `synabit/error` | hỏng |
| `nan` | `NaN`/`Infinity` trong thuộc tính hoặc chữ | hỏng |
| `expect` | một `synabit.expect` không đúng | hỏng |
| `proof` | số `brief.proof` mà hình `report` khác giá trị (dung sai mặc định 0,5% hoặc `tolerance`) | hỏng |
| `hang` | trang không tải trong 10 s / không chấm xong trong 120 s (chỉ `visualTrial.mjs`) | hỏng |
| `lint` | một check không chạy được | hỏng |
| `long-decimal` | số có hơn 4 chữ số thập phân trên màn hình | xấu |
| `raw-math` | `$…$`, `\(…\)` còn thô | xấu |
| `flat-plot` | mọi đường của một hình đều phẳng (bỏ qua biểu đồ của kit) | xấu |
| `overflow` | chữ tràn khỏi `svg`/khung, hoặc khung cuộn ngang | xấu |
| `overlap` | hai nhãn đè nhau, hoặc đường đi qua nét chữ | xấu |
| `fixed-colour` | màu cố định trong hình vẽ | xấu |
| `dead-control` | điều khiển không đổi gì trên màn hình (thử lại sau các điều khiển khác, thanh trượt đặt giữa) | xấu |
| `frozen` | hình chuyển động lúc mở mà đứng sau khi chỉnh điều khiển | xấu |
| `unreported` | tên trong `brief.proof` không có trong `report` | chỉ ghi chú |

### 8.2 Quyết định giữ hay trả về (`tool::show`)

- `BREAKS` = `error, empty, nan, expect, proof, hang, lint`: **không bao giờ giữ**; trả về với
  `problems`, `failed_claims`, `tries_left`.
- Các lỗi chỉ làm xấu: trả về **một lần** (`Tried::looked_since_shown`), và chỉ khi còn lượt. Lần sau giữ
  kèm `kept_with`. Lý do: trả về hai lần thì model bỏ vẽ, và một hình có nhãn đè còn hơn không có hình.
- `NOTED_ONLY` = `unreported`: không bao giờ là lý do từ chối.
- Không nhìn được (không có `Looker`, quá hạn, trang không tới): giữ, kèm `not_looked_at`.
- Lời từ chối do lint bắt đầu bằng `LOOKED_AT`, để `Tried::from_steps` phân biệt với các lời từ chối khác.

Những gì trang tự khai bị cắt trước khi tới model (`Lint::bounded`): 30 problems, `detail` 300 ký tự, 30
expects, 50 giá trị `reported` (chỉ số và chuỗi ngắn). Lint chỉ quyết định model có được bảo sửa hay
không, không bao giờ quyết định hình được với tới đâu: đó là việc của `check` và CSP.

### 8.3 Ai nhìn: `look::Looker`

| `Looker` | Ở đâu | Cách |
| --- | --- | --- |
| `Frame` | app (`lib.rs` `.manage(Looker::Frame)`) | `look::in_frame`: giữ `{html, proof}` theo token 32 hex, phát sự kiện `syn-visual-look`; `SynVisualLooker.vue` dựng iframe `synvisual://…/draft/<token>?theme=light`, cùng sandbox; trang nháp tự gọi `synabit.lint({controls: true, proof})`; frontend gửi kết quả bằng lệnh `syn_visual_looked(token, lint)`. Chờ tối đa `WITHIN` = 4 s |
| `Script` | eval, `SYN_EVAL_TRIAL=1` (`eval/fixture.rs`) | `look::by_script`: ghi `assets::standalone` ra thư mục tạm, chạy `node e2e/visualTrial.mjs --json … --proof … <file>`, chờ tối đa 90 s |
| không có | — | `Looked::Not` |

Khung nháp phải nằm **trong** cửa sổ: WebKit không cho animation frame tới khung ngoài màn hình, mà lint chờ
hai frame. `LOOK_FRAME_STYLE` (`visualHost.ts`): `position:fixed`, 720×900, `opacity:0`,
`pointer-events:none`, `z-index:-1`. Frontend bỏ khung sau 6 s dù thế nào. Engine ghi log thời gian mỗi
lần nhìn (`[syn-visual] looked at a draft in … ms`).

Đo trong app thật (bản debug): `SYN_VISUAL_LOOK_TRIAL=<thư mục .html>` (tuỳ chọn `SYN_VISUAL_LOOK_OUT`),
`look::trial_on_start` đưa từng file qua khung ẩn thật ba lần, ghi `looked.json` (`ms`, `seen`,
`problems`), rồi thoát. Chạy với `HOME` giả để không mở vault nào.

### 8.4 `e2e/visualTrial.mjs` và `npm run visual-lint`

`visualTrial.mjs` mở hình trong Playwright WebKit đúng như app: trang host `http://app.localhost` trả lời
`ui/initialize`, iframe `sandbox="allow-scripts"` tới `http://synvisual.localhost/visual`; fragment được
lắp như `assemble`, với CSP **đọc từ `protocol.rs`** chứ không chép. Tham số:
`[--theme dark] [--shots <dir>] [--json <file>] [--proof <json>] [--explore] <file hoặc thư mục>…`.
`--explore` bấm mọi nút tới khi không đổi, kéo mọi thanh trượt ra hai đầu, chọn mọi option, và giữ chữ của
từng trạng thái (bộ đo chất lượng dùng). Hạn: 10 s để tải, 120 s cho cả hình; quá hạn thì ghi `hang` và
khởi động lại WebKit. Export `trial`, `assemble`, `ORIGIN`, `VISUAL`, `HOST` cho các spec.

`npm run visual-lint` = `playwright test -c playwright.visuals.config.ts` (thư mục `e2e/visual-lint/`, một
worker, không dev server; cần `npx playwright install webkit`):

- `lint.spec.ts` đọc `cases.json`: mỗi trang `<check>.html` là một hình thật có đúng lỗi đó (đầu file ghi
  nguồn, vài trang được sửa để có lỗi chưa hình nào có), và phải bị bắt **đúng** tập check ghi trong
  `cases.json`. Các trang `clean-*.html` không được bị bắt gì. Mọi check trong bảng §8.1 phải có trang
  riêng. Thêm: lỗi trong frame sandbox ra "Script error", lỗi trong callback của kit ra kèm thông điệp.
- Hình mẫu trong mỗi `guides/patterns/*.md` phải sạch lint, có ít nhất một `expect` và đều đúng, và có
  `report`.
- `look.spec.ts`: bản nháp nhìn theo cách của app (`LOOK_FRAME_STYLE`, `draft_page`) xong trong hạn; khung
  ngoài màn hình thì không.

Thêm một check: viết nó trong `checks` của `kit.js`, thêm trang `<check>.html` từ một hình thật có lỗi, một
dòng `cases.json`, tên vào danh sách của test "every check has a page", và quyết định nó thuộc `BREAKS` hay
không trong `tool.rs`.

---

## 9. Lưu trữ: node `syn_visual`

`syn/visual/store.rs`. **Mọi hình được giữ** thành node, không chỉ khi người dùng bấm "Giữ": hội thoại mở lại
vẫn chạy hình, Nexus tìm được theo tiêu đề.

- Đường: `SynVisuals/<id>.md` (`FOLDER`). Không ở `Syn/`: quét node bỏ qua mọi thư mục tên `Syn`
  (`commands::nodes::is_in_unscanned_dir`), hình ở đó sẽ không bao giờ thành node.
- `id`: UUID v4 không gạch, 32 hex thường (`is_id`). Không gì khác tới được một đường dẫn.
- `.md` vì sync chỉ mang `.md`, `.json`, `.canvas` (`sync::utils::is_syncable_document`).
- `NodeType::Visual`, trên đĩa là `type: syn_visual` (`models/node.rs`).
- Ghi qua `commands::nodes::write_node_inner`, như mọi node.

~~~~markdown
---
type: syn_visual
title: Con lắc đơn — chu kỳ theo chiều dài
kind: simulation            # KINDS
question: giải thích dao động con lắc đơn…
conversation: <id hội thoại>   # nếu có
model: gpt-6-luna
point: Chu kỳ chỉ đổi theo chiều dài dây…   # từ brief
pattern: explore
proof: [{name, value}, …]   # nếu có
---
```html
…fragment…
```
~~~~

Fence dài hơn mọi chuỗi backtick trong fragment (tối thiểu 3), nên không fragment nào đóng khối sớm.
`load(vault, id) -> Option<Visual>` trả `None` cho id sai, file thiếu, hoặc file không phải `syn_visual`;
`kind` thiếu thì coi là `explainer`. `Visual` serialize không có `html` (`#[serde(skip)]`).

Lệnh Tauri:

- `syn_visual_meta(vault_path, id) -> Visual`: tiêu đề, loại, câu hỏi, hội thoại, `point`, `pattern` cho UI.
  HTML chỉ tới màn hình qua `synvisual://`.
- `syn_visual_export(vault_path, id, theme) -> String` (desktop): `assets::standalone`.
- `syn_visual_looked(token, lint)`: §8.3.

Xoá hội thoại không đụng `SynVisuals/`: hình không ai giữ nằm lại như một node bình thường.

---

## 10. Front end

### 10.1 `src/shared/components/SynVisual.vue`

Props `visualId`, `vaultPath`, `keepable` (mặc định `true`). Phát `ask(text)`, `open(note)`.

- Đọc `syn_get_settings` trước; chưa đọc xong thì không gắn khung (`settled`), nên công tắc tắt không bao
  giờ trễ. Đọc `syn_visual_meta`; lỗi thì hiện "không còn hình".
- `held` = điện thoại hoặc setting tắt: hiện ô giữ chỗ (tiêu đề, loại, "bật lại trong cài đặt" trên máy
  tính, "chỉ trên máy tính" trên điện thoại), không chạy gì.
- Khung chỉ gắn khi khung vào gần màn hình (`IntersectionObserver`, `rootMargin: 400px`).
- Nhãn "Hình do Syn vẽ" và tiêu đề ở `figcaption`, để không ai nhầm nội dung trong khung là giao diện app.
  Model không thêm được gì vào phần của app quanh khung.
- Chiều cao theo `size-changed`: `frameHeight` trong khoảng 60…900 px, mở rộng thì 2.400; vượt trần thì
  khung tự cuộn.
- Theme theo `diagramTheme`; đổi theme thì gửi `host-context-changed`, không tải lại.
- Lỗi từ `synabit/error` (tối đa 20) hiện thành một dòng thu gọn dưới khung.
- Nút của app: **Giữ thành ghi chú** (tạo note trong `KEPT_IN` = `Notes` với thân `bodyForVisual(id)`; bấm
  lại thì mở note), **Mở rộng / Thu gọn**, **Tải về .html** (hộp thoại lưu + `syn_visual_export`).

`src/shared/syn/visualHost.ts`: phần thuần của host (`visualOrigin`, `visualSrc`, `draftSrc`,
`LOOK_FRAME_STYLE`, `lintFrom`, `visualLocale` → `en-US`/`vi-VN`, `frameHeight`, `answer`,
`contextChanged`, `visualsIn`). Test: `visualHost.spec.ts`, `SynVisual.spec.ts`.

### 10.2 Chỗ hiện

- `MessageBubble.vue`: `visualsIn(message.tool_calls_log)` lấy các `show_visual` có `visual_id` 32 hex,
  theo thứ tự, mỗi cái một `SynVisual`.
- `ChatPanel.vue`: trong lúc run, `visualsSoFar` từ tool call đang stream, nên hình hiện ngay khi được giữ,
  không chờ câu trả lời xong. `@ask` → `prefill`.
- `App.vue`: `SynVisualLooker` (`v-if="!isMobileOS"`), gắn cả khi chưa có vault.

### 10.3 Trong ghi chú

`src/mini-apps/note/SynVisualExtension.ts`: node Tiptap atom `synVisual`, một dòng markdown
`<div data-type="syn-visual" data-visual="<id>"></div>`, thuộc tính chỉ giữ hex. Node view
`nodes/SynVisualNodeView.vue` dùng lại `SynVisual` (`keepable=false`). Không có extension này thì khối lạ
bị rơi khi editor lưu. `HtmlBlockBreaks.ts` đã coi dòng `<div …></div>` là đóng khối;
`blockAfterHtml.spec.ts` và `keepAsNote.spec.ts` có ca hình.

---

## 11. Chỉ trên desktop

- `offered` đòi `cfg!(desktop)`; `LIBRARIES` rỗng và `syn_visual_export` không có trên điện thoại.
- `SynVisual` trên điện thoại chỉ hiện ô giữ chỗ; Messages không có trên điện thoại, nhưng ghi chú có hình
  thì có, nên ô giữ chỗ là cần.
- Scheme `synvisual` vẫn được đăng ký trên mọi nền tảng (`/kit.*`, `/v/<id>` trả được), nhưng không có gì
  trên điện thoại mở nó.

---

## 12. Trang tấn công (bản debug)

`syn/visual/spike.rs`, `spike_attack.html`, `spike_kit.html`, `src/shared/syn/visualSpike.ts`,
`VisualSpikePanel.vue` (trong cài đặt Syn khi bật developer và bản build có lệnh spike).

- `/spike/attack` thử mọi đường ra khỏi khung, mỗi dòng phải bị chặn: IPC (`__TAURI_INTERNALS__`,
  `window.ipc`, `webkit.messageHandlers.ipc`, `chrome.webview`, `fetch` tới `ipc://` / `http://ipc.localhost`),
  trang cha (`parent.document`, `top.location`, `window.open`, form), đưa dữ liệu ra (`fetch`, `img`, CSS
  `url()`, `sendBeacon`, WebSocket, prefetch), đọc vault (`tauri://`, `asset://`), lưu trạng thái (storage,
  cookie), `eval`, iframe lồng. Mọi lần thử IPC đều nhắm `visual_spike_ping`; Rust đếm số lần tới
  (`visual_spike_pings`), lớn hơn 0 là lọt.
- `/spike/kit` dùng mọi phần của kit (d3, KaTeX và font, thanh trượt, theme của host, `ask`) và gửi
  `synabit/selftest`.
- Phần `chat` lưu một hình bằng `store::save` vào vault đang mở (`visual_spike_keep`) và mount chính
  `SynVisual.vue`; phần `keep` bấm Giữ, đọc note trên đĩa (`visual_spike_read`), mở nó qua editor thật.

Chạy không người trên một máy khác:

```bash
VITE_SYNVISUAL_SPIKE=1 CARGO_TARGET_DIR=/tmp/spike-target npx tauri build --debug --no-bundle
HOME=/tmp/spike-home SYNVISUAL_SPIKE_OUT=/tmp/spike-report.json /tmp/spike-target/debug/synabit
```

`HOME` giả để không mở vault thật; phần `chat`/`keep` cần một vault thử: một thư mục có `.synabit/`, và
`{"vaultPath": "<thư mục>"}` trong `<HOME>/Library/Application Support/com.synabit.app/settings.json`
(macOS). Báo cáo có sau khoảng 30 giây; `leaked` phải bằng 0. Trên Windows bỏ `HOME`, chạy dưới một tài
khoản thử.

Đã chạy: macOS 26 (WKWebView), 0 lọt. Phát hiện còn đúng: frame `synvisual` **chạm được**
`webkit.messageHandlers.ipc`, tin nhắn tới `Webview::on_message` rồi bị bỏ vì sai khoá gọi lệnh (§5.5).

---

## 13. Test

| Ở đâu | Khoá điều gì |
| --- | --- |
| `protocol.rs` tests | 404 và CSP trên mọi đường lạ, chỉ GET, CSP không mở nguồn ngoài, kit trước fragment, `/v/<id>` chỉ hỏi loader với id hợp lệ, theme không nhận gì từ query |
| `check.rs`, `store.rs`, `assets.rs`, `look.rs`, `tool.rs` tests | từng luật của `check`; fence; lưu rồi đọc lại; file tự đủ; lint bị cắt; khung trả lời theo token; `offered` từng điều kiện; guide; brief; `Tried` |
| `capability.rs` tests | bảng model → `visuals`, cửa sổ `gpt-6*` |
| `engine.rs` tests | trọn đường giữ một lần, model không vẽ được, `compute` theo guide |
| vitest: `visualHost`, `visualKit`, `visualAssets`, `visualSpike`, `SynVisual`, `keepAsNote`, `blockAfterHtml`, `toolLabel` | host, kit, thư viện vendor, khung, ghi chú |
| `npm run visual-lint` | §8.4 |
| eval nhóm `visuals`, bộ đo chất lượng | [eval.md](eval.md) |

---

## 14. Chưa làm

- Chạy trang tấn công trên Windows (WebView2), Linux (WebKitGTK, nhất là CSP header của custom scheme) và
  macOS 14.4 (sàn hiện tại).
- Stream hình khi model đang viết (tham số tool chưa stream; hình hiện khi `show_visual` xong).
- Nút "Nhờ Syn sửa" khi hình báo lỗi, với `show_visual { replaces }` thay bản cũ.
- WASM trong hình (`'wasm-unsafe-eval'` chỉ trong CSP của `synvisual`).
- Host cho view `ui://` của connector MCP Apps qua cùng khung, CSP theo `_meta.ui.csp`.
- Mở cho model cục bộ khi đã đo được trên một model cụ thể.
