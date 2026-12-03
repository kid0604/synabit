# Connector của Syn

Connector là đường Syn đi ra ngoài vault: một dịch vụ web, một máy qua SSH, dữ liệu của chính thiết bị, hay một
server MCP. Tài liệu này tả cách chúng được khai báo, duyệt, thực thi và giới hạn như code hiện nay. Mô hình chung
về gate, consent và taint nằm ở [`overview.md`](overview.md); ở đây chỉ nói phần riêng của connector. Ngôn ngữ của
`crunch` là ngữ pháp truy vấn ở [`../query-grammar.md`](../query-grammar.md); giá trị `{{safe:…}}` là của
[`../features/safe.md`](../features/safe.md).

---

## 1. Hai loại, một kiểu tên

| Loại | Ai định nghĩa operation | Lưu ở đâu | Thực thi |
| --- | --- | --- | --- |
| **Connector khai báo** | bản khai YAML (§2) | note `syn_connector` trong vault | `connector::http`, `ssh`, `device` |
| **Server MCP** | server tự liệt kê (`tools/list`) | `{vault}/Syn/connectors.json` (§13) | `connector::client` qua HTTP hoặc stdio |

Cả hai được đưa cho model dưới cùng một tên: `connector__<slug>__<operation>` (`provider::PREFIX`; tên cũ
`mcp__…` vẫn được nhận ra để đọc run cũ, không bao giờ được offer). Với connector khai báo, `slug` là `id` của bản
khai (`manifest::tool_name`); với MCP là `config::slug(name)`. Vì chung tiền tố, gate, consent, taint, nhóm tool
(`toolset::Group::Connector(slug)`, tên nhóm `connector:<slug>`, nạp bằng `find_tools`), nhãn trên UI và audit xử
lý hai loại như nhau. Một bản khai có `id` trùng slug của một server MCP thì không được offer
(`declared::refresh`), để gate không cân một thứ mà lời gọi lại tới thứ khác.

### 1.1 Bản đồ file

| File | Việc |
| --- | --- |
| `src-tauri/src/syn/connector/manifest.rs` | Kiểu của bản khai, `parse`, `problems`, `fingerprint`, `effect_ceiling`, `tool_name` |
| `connector/instance.rs` | Duyệt trên thiết bị: `Instance`, `Choices`, `approve`, `approved_here`, `standing`, `network_for` |
| `connector/http.rs` | Executor `http`: dựng request, ghim chứng chỉ, phân trang, mã lỗi |
| `connector/ssh.rs` | Executor `ssh`: lệnh cố định, quote, ghim host key, `run` |
| `connector/device.rs` | Executor `device`: cầu nối `folder.watch`, `android.notifications` |
| `connector/decode.rs`, `pick.rs` | Đọc câu trả lời thành cây JSON, rồi thành bảng |
| `connector/declared.rs` | Operation → tool definition, capability, gọi |
| `connector/authoring.rs` | Syn tự viết bản khai: `connector_find/draft/try/connect` |
| `connector/mirror.rs` | Mirror chạy theo lịch, không model |
| `connector/provider.rs` | `ConnectorTools` — `ToolProvider` cho mọi connector; MCP `capability_for` |
| `connector/config.rs`, `client.rs`, `transport_http.rs`, `transport_stdio.rs` | Server MCP |
| `connector/mod.rs` | `call` (rẽ giữa MCP và khai báo), `wrap`, `as_table`, `Called`, `Table` |
| `syn/resultset.rs`, `crunch.rs` | Bảng giữ trên thiết bị và phép tính trên nó (§6) |
| `syn/writes.rs` | Kế hoạch gửi `propose_writes` (§8.2) |
| `syn/staging.rs` | Giao dịch chờ duyệt trong Finance (§10) |
| `syn/answer.rs` | `unbacked`: số trong câu trả lời không có nguồn (§6.4) |
| `src-tauri/src/commands/connector.rs` | Lệnh Tauri cho Settings và thẻ kết nối |
| `src/mini-apps/messages/declared.ts` | Kiểu TS phản chiếu `manifest`/`instance`/`DeclaredView` |
| `src/mini-apps/messages/components/` | `SynConnections.vue`, `ConnectCard.vue`, `ConnectorProposalCard.vue`, `WritePlanCard.vue`, `HowWorkedOut.vue`, `SynConnectorSettings.vue` (MCP) |

---

## 2. Bản khai

### 2.1 Nơi lưu

Một connector khai báo là một note kiểu `syn_connector` (`manifest::CONNECTOR_TYPE`) trong thư mục
`SynConnectors/` ở top-level của vault (`CONNECTOR_FOLDER`; không đặt trong `Syn/` vì `is_in_unscanned_dir` bỏ qua
`Syn`). Thân note là văn xuôi giải thích, rồi một khối rào ` ```connector ` chứa YAML (`manifest::block`). Vì là
note, bản khai sync, có version history, và mọi thay đổi về chỗ Syn với tới được là một diff người đọc được.

Model không tạo hay sửa được note này qua `create_node`/`update_node`: `taint::reserved_type` chặn mọi kiểu `syn_*`
khi có model, và `update_node` trên `syn_connector` từ model bị từ chối (`tools.rs`). Đường duy nhất của Syn là
`connector_draft` (§11). `manifest::all(db)` đọc mọi bản khai, kể cả bản không đọc được (Settings hiện lỗi thay vì
giấu).

### 2.2 Khoá cấp trên

Mọi struct đều `deny_unknown_fields`: khoá lạ là lỗi `not_readable`.

| Khoá | Kiểu | Mặc định | Ghi chú |
| --- | --- | --- | --- |
| `id` | chuỗi | — | ≤ 20 ký tự `a-z 0-9 _`; là `slug` trong tên tool |
| `name` | chuỗi | — | không chứa `:`; là `domain` trong capability và chữ trên thẻ |
| `version` | số | `1` | |
| `provenance` | `user` \| `bundled` \| `syn` | `user` | Syn viết thì luôn bị ép thành `syn` |
| `transport` | `http` \| `ssh` \| `device` (\| `mqtt` `sql` `mail` `process`) | `http` | bốn giá trị sau parse được nhưng bị `transport_not_yet` |
| `decoder` | `json` `xml` `csv` `ics` `vcard` `rss` `html` `text` | `json` | mặc định cho mọi operation |
| `logic` | `manifest` (\| `mcp` `script`) | `manifest` | khác `manifest` là `logic_not_yet` |
| `base_url` | chuỗi | `""` | `https://…` (hoặc `http` tới mạng nội bộ); `ssh://user@host[:port]`; rỗng với `device` |
| `auth` | §2.3 | `{type: none}` | |
| `inputs` | danh sách §2.4 | `[]` | |
| `operations` | danh sách §2.5 | — | 1…40 (`MAX_OPERATIONS`) |
| `skill` | chuỗi | — | tên một `syn_skill`; đọc được, chưa dùng (§16) |
| `mirrors` | danh sách §2.6 | `[]` | |

### 2.3 `auth`

Tag `type`. Bí mật chỉ là một *tên*; giá trị nằm trong keychain của thiết bị, slot
`connector:<manifest id>:secret:<tên>` (`commands::connector::secret_slot`).

| `type` | Trường | Gửi thế nào |
| --- | --- | --- |
| `none` | — | — |
| `bearer` | `secret` | `Authorization: Bearer …` |
| `header` | `name`, `secret` | header tên `name` (không được là header cấm) |
| `query` | `name`, `secret` | tham số query `name`; bị xoá khỏi bản ghi `asked` |
| `basic` | `user`, `secret` | `Authorization: Basic …`; `user` nhận `{{input.*}}` |
| `ssh` | `secret` | mật khẩu hoặc khoá riêng Ed25519/ECDSA không passphrase; chỉ cho `transport: ssh` |

### 2.4 `inputs` — điều chỉ người dùng biết

Thẻ kết nối hỏi đúng những mục này, không hỏi gì kỹ thuật.

| Trường | Ghi chú |
| --- | --- |
| `name` | `a-z 0-9 _`, duy nhất |
| `kind` | `account` (tên đăng nhập, lưu trên instance), `secret` (vào keychain, không bao giờ tới model), `address` (địa chỉ server riêng; thành host) |
| `label` | `Words`: một chuỗi, hoặc map theo mã ngôn ngữ (`{en: …, vi: …}`) |
| `example`, `format` | `format` là regex, kiểm trước khi gửi gì |
| `guide` | `{link, steps: {vi: [...], en: [...]}}`; `link` phải là `https` |

`{{input.<name>}}` được thay bởi `Manifest::with_inputs` ở: `base_url` (chỉ một input `address`, đứng đầu),
`auth.user` của `basic`, và mọi vị trí của `call`/`command`. Trong path giá trị được mã hoá thành một segment. Khi
`inputs` không rỗng, tên `auth.secret` phải là một input `secret`.

### 2.5 `operations`

| Trường | Ghi chú |
| --- | --- |
| `name` | ≤ 40 ký tự `a-z 0-9 _`, duy nhất |
| `description` | bắt buộc, ≤ 600 ký tự (`MAX_DESCRIPTION`) — tới model mỗi lượt, và có thể chép từ trang của người khác |
| `effect` | `read` \| `read_attested` \| `write` \| `irreversible` (§7) |
| `call` | cho `http`: `method` (`GET HEAD POST PUT PATCH DELETE PROPFIND REPORT`), `path` (bắt đầu `/`), `query`, `headers`, và *một* thân: `json`, `form` hoặc `body` (thô, cho XML của WebDAV) |
| `command` | cho `ssh`: danh sách từ `[program, arg, …]`, ≤ 64 từ |
| `bridge`, `filter` | cho `device`: tên cầu nối và bộ lọc theo trường hệ thống ghi (danh sách giá trị) |
| `params` | map tên → `{type, description, required, enum, role}`; `type` ∈ `string number integer boolean array`; `role` ∈ `recipient destination amount` (§8.2) |
| `paginate` | `{style: cursor\|page\|offset\|link_header, param, next, max_pages}`; `max_pages` mặc định 10, tối đa 50 |
| `result` | §4.5 |
| `role` | `discover`: liệt kê thứ có (index, trường); thẻ kết nối thử nó trước |
| `language` | ngôn ngữ truy vấn một tham số mang (`spl`, `jql`, `sql`…); thêm vào mô tả tool |
| `sink` | `spreadsheet` `html` `markdown` `plain` (§8.2) |
| `decoder` | đè decoder của bản khai cho riêng operation này |

Mọi `{{placeholder}}` phải là một tham số (hoặc `cursor`/`page`/`offset` khi có `paginate`, hoặc `input.*` không
phải secret), và mọi tham số phải được dùng.

### 2.6 `mirrors`

| Trường | Ghi chú |
| --- | --- |
| `name` | duy nhất |
| `from` | một operation `effect: read` |
| `args` | tham số cho nó; `{{window_start}}`/`{{window_end}}` (`20261012T000000Z`) và `{{window_start_date}}`/`{{window_end_date}}` |
| `window` | `{past_days, future_days}` |
| `every_minutes` | mặc định 60, tối thiểu 15 |
| `pipeline` | pipeline `crunch` chạy trên các dòng trước khi giữ (`where`, `eval … extract(…)`) |
| `key` | cột định danh một dòng qua các lần chạy và các thiết bị |
| `into` | `event`, `person`, `note`, hoặc `staging:transaction` |
| `fields` | trường note ← cột; trường hợp lệ theo `manifest::mirror_fields` |

### 2.7 Kiểm tra

`manifest::problems(&Manifest) -> Vec<Problem>` trả mọi lỗi một lần. `Problem { code, at, said }`: `code` ổn định
vì Syn nhận lại chúng để tự sửa nháp. Mã chính: `bad_id`, `transport_not_yet`, `logic_not_yet`,
`template_in_host` (placeholder trong host, hoặc path chứa `://`), `bad_scheme`, `credentials_in_url`,
`effect_above_ceiling`, `forbidden_header`, `unknown_param`, `unused_param`, `bad_path`, `two_bodies`,
`bridge_reads`, `ssh_auth`, `bad_command`, `mirror_not_read`, `mirror_too_often`.

Bản khai không có điều kiện, vòng lặp hay biến đổi. Khoá như `if`, `when`, `loop`, `for_each`, `script`, `map`,
`code` (`LOGIC_KEYS`) bị từ chối với mã riêng `needs_logic` (`NEEDS_LOGIC`) trước cả khi parse, để đếm được: các lần
từ chối thật là căn cứ để cân nhắc logic `script`. Tên trong `query`, `headers`, `json`, `form`, `pick`, `params` và
`filter` của cầu nối là của API, không bị coi là logic.

Header cấm (`FORBIDDEN_HEADERS`): `host authorization cookie set-cookie content-length transfer-encoding connection
proxy-authorization upgrade te trailer`.

### 2.8 Fingerprint

`manifest::fingerprint` = SHA-256 hex của JSON chuẩn hoá của cả bản khai. Đổi một chữ trong mô tả là một bản khai
khác, và mất duyệt (§3).

### 2.9 Ví dụ

```connector
id: todoist
name: Todoist
base_url: https://api.todoist.com/rest/v2
auth: { type: bearer, secret: todoist_token }
operations:
  - name: list_tasks
    description: Open tasks, by Todoist filter.
    effect: read
    call: { method: GET, path: /tasks, query: { filter: "{{filter}}" } }
    params:
      filter: { description: "today | overdue | …" }
    result:
      each: "$"
      pick:
        id: id
        content: { path: content, free_text: true }
        due: { path: due.date, type: time }
  - name: close_task
    description: Mark a task done.
    effect: write
    call: { method: POST, path: "/tasks/{{id}}/close" }
    params:
      id: { required: true }
```

Mẫu Syn được đưa khi viết sai là `authoring::EXAMPLE` (http) và `authoring::SSH_EXAMPLE` (ssh, với input `address`
và `secret`).

---

## 3. Instance: duyệt trên từng thiết bị

Bản khai sync; việc *thiết bị này* có thực thi nó hay không thì không. Một bản khai viết ở máy khác, sync vào, khôi
phục từ version cũ hay bị Syn viết lại đều trơ ở đây cho tới khi người dùng duyệt ở đây.

Lưu trong section `instances` của `{vault}/.synabit/approvals.json` (`syn::approvals`, không sync), key là
`manifest_id`. Một instance mỗi bản khai: tài khoản thứ hai là bản khai thứ hai.

| Trường `Instance` | Nghĩa |
| --- | --- |
| `manifest_id`, `label` | |
| `zone` | `{kind: personal}` \| `{kind: work, org}`; lưu, chưa có tác dụng (§16) |
| `exposure` | `full` \| `aggregates` (§6.1) |
| `network` | `public` \| `internal` (§3.1) |
| `pinned_cert` | dấu vân tay đã chấp nhận: chứng chỉ (http) hoặc host key (ssh) |
| `attested` | các operation `read_attested` người dùng cam kết là chỉ đọc |
| `mirrors` | các mirror thiết bị này chạy |
| `folder` | thư mục `folder.watch` đọc, đường dẫn đã `canonicalize` |
| `inputs` | giá trị `account`/`address` (secret ở keychain) |
| `operations` | `operation_print` (SHA-256) của từng operation lúc duyệt — để biết operation nào mới hay đã đổi |
| `approved` | `stamp(manifest, choices)` = SHA-256 của fingerprint bản khai + `Choices` |
| `approved_at` | |

`instance::approve` là đường duy nhất ghi trust, và chỉ lệnh Tauri do người bấm (`syn_connect`,
`syn_instance_approve`) gọi nó; không tool nào gọi. Nó từ chối bản khai có `problems`, chỉ giữ `attested` của
operation `read_attested`, chỉ giữ mirror có thật, bắt chọn thư mục khi có `folder.watch`, kiểm từng input (lỗi trả
`missing:<tên>` hoặc `format:<tên>`). Duyệt lại với dấu khác thì thu hồi mọi grant consent của connector đó
(`config::revoke_grants`).

`approved_here(vault, m)` trả instance chỉ khi dấu tính lại từ bản khai *hiện tại* bằng `approved` và bản khai không
có lỗi. `standing` trả `approved` / `new` / `changed` / `broken`. `not_yet_approved` liệt kê operation mới hay đổi so
với lần duyệt trước (dùng cho thẻ trên điện thoại). `effect_here` hạ một `read_attested` chưa được cam kết thành
`write`.

### 3.1 Mạng

Mạng được suy ra, không hỏi: `instance::network_for(base_url)` cho `internal` khi host là IP nội bộ
(`internal_ip`: loopback, private, link-local, CGNAT/Tailscale `100.64.0.0/10`, ULA, unspecified, multicast; IPv4
viết dạng IPv6 được xét như IPv4), hoặc tên không có dấu chấm, `localhost`, `.local`, `.lan`, `.home`,
`.home.arpa`, `.internal`, `.localdomain`, `.ts.net`. Còn lại là `public`.

- Instance `public`: client dùng resolver `feed_engine::fetcher::PublicOnly` (tên phân giải ra IP nội bộ bị từ chối —
  chống DNS rebinding), `guard_url` chặn IP viết trần và `localhost`, và `http://` bị từ chối.
- Instance `internal`: client dùng resolver `instance::InternalOnly`, chỉ giữ địa chỉ `internal_ip`; tên mạng nhà phân
  giải ra IP công khai thì bị từ chối. IP viết trần được xét bằng `literal_is_internal`.
- `ssh` áp cùng quy tắc khi phân giải (`is_private_ip` cho `public`, `instance::only_internal` cho `internal`).
- `connector_try` xét mạng của nháp bằng chính `network_for`, nên nháp ở `nas.lan` được thử trên mạng nó sẽ được gọi
  sau khi duyệt.

### 3.2 Ghim

Không có công tắc tắt kiểm tra TLS. Một chứng chỉ không authority nào bảo lãnh chỉ được nhận khi đã ghim:
`http::cert_fingerprint` = SHA-256 (base64) của chứng chỉ lá DER; verifier `Pinned` chỉ nhận đúng dấu đó. Khi thử
thấy lỗi `self_signed`, `peek_certificate` làm handshake (không gửi gì sau đó) để lấy dấu cho thẻ; người dùng bấm tin
thì dấu vào `pinned_cert`. SSH cũng vậy với host key: lần nối đầu là lần "gặp", thẻ hiện dấu, sau đó key khác bị từ
chối.

---

## 4. Thực thi

`http::fetch(m, inst, op, args, secret)` điền `inputs` của instance vào bản khai rồi rẽ theo `transport`. Mọi
executor trả `Fetched { columns, rows, missing, asked }` hoặc `Failed { said, answered, code }`. `answered` cho biết
lời của server có trong `said` không (nếu có thì taint). `code` ∈ `credential_rejected unreachable self_signed
not_found rate_limited server_error shape_changed`, để thẻ nói bằng lời người dùng.

### 4.1 `http`

- **Host là của bản khai.** Giá trị chỉ vào path segment, giá trị query, giá trị header, hoặc thân; mã hoá theo chỗ.
  Giá trị path chứa (trước hoặc sau giải mã) `/ \ @ # ?` hoặc `..`, hoặc rỗng, bị từ chối; URL ghép xong phải cùng
  scheme, host, port với `base_url`. Giá trị có xuống dòng không vào header hay URL.
- Danh sách giá trị phẳng thành chuỗi phẩy (`symbols=USD,JPY`). Tham số tuỳ chọn không có thì bỏ khoá, không gửi rỗng.
  Placeholder đứng một mình trong `json` giữ kiểu của đối số. Thân `body` bắt đầu bằng `<` được escape XML.
- **Không theo redirect** (`Policy::none()`). Link `rel="next"` chỉ được theo khi cùng host.
- **Giới hạn:** 30 s mỗi request, 4 MB mỗi trang, 20 MB tổng; `429`/`503` chờ `Retry-After` (≤ 30 s), tối đa 3 lần.
  Chạm trần phân trang hay dung lượng ghi vào `missing`, không phải lỗi.
- **Bí mật** đi đúng chỗ `auth` đặt, không có trong `asked` (bản ghi của run), và bị thay bằng `[hidden]` nếu server
  vọng lại.

### 4.2 `ssh`

- `base_url` là `ssh://user@host[:port]` (`ssh::target`), thường là một input `address`.
- Lệnh là của bản khai: mỗi từ được quote cho shell POSIX (`ssh::quote`), dòng lệnh đưa cho `/bin/sh -s` qua stdin
  (`SHELL`), không cho login shell. Trước lệnh là `PREAMBLE` thêm các thư mục `nvm`, `npm-global`, `~/.local/bin`…
  vào cuối `PATH`. Từ được điền không được bắt đầu bằng `-`; chương trình không bao giờ được điền; shell hay trình
  thông dịch (`sh -c`, `python`, `find -exec`…) không được nhận từ được điền (`command_problems`).
- Không gì chứng minh một lệnh chỉ đọc, nên `effect: read` bị từ chối; tối đa `read_attested` (người dùng cam kết
  trên thẻ), còn lại là `write`.
- Mọi connector ssh có thêm operation `run` (`ssh::RUN_OP`, tạo trong `declared::operations`): một dòng lệnh model
  viết, ≤ 4.000 ký tự, hiện nguyên văn trên thẻ, hỏi *mỗi lần* (`declared::asks_per_call`), không bao giờ nhớ. Dòng
  chỉ nhìn (`ssh::reads_only`: một chương trình trong `LOOKS`, không ký tự shell đặc biệt) là `NetRead`, hỏi một lần
  như mọi lần đọc; còn lại là `NetWrite`.
- Giới hạn: nối và đăng nhập 12 s, lệnh 120 s, stdout 1 MB, stderr 64 KB. RSA không có trong build.
- Test: `connector/ssh_tests.rs`.

### 4.3 `device`

Cầu nối là code của app, schema cố định; bản khai chỉ chọn cầu nối, lọc theo trường hệ thống ghi và `pick` cột.
Không host, không secret, chỉ `read`. Thứ cầu nối trả là lời người khác (một CSV của ngân hàng, một tin nhắn), nên
taint như câu trả lời của connector.

| Cầu nối | Chạy ở | Tham số | Lọc theo | Cho ra |
| --- | --- | --- | --- | --- |
| `folder.watch` | desktop | `since_days`, `file` | `extensions` | file nằm ngay trong thư mục đã chọn (không đệ quy, không theo symlink), mới nhất trước, ≤ 50 file × 20 MB; mỗi dòng thêm `_file`, `_row`, `_id` (`file#row`) |
| `android.notifications` | Android | `since_days` | `package` | thông báo của các package đã duyệt |

`android.notifications`: `SynNotificationListener` (Kotlin) chỉ giữ thông báo của package có trong
`syn-notification-packages.json`, file Rust viết từ mọi bản khai đã duyệt trên máy (`device::packages_approved`,
`sync_packages`, gọi mỗi khi duyệt đổi), và ghi từng thông báo một dòng JSON vào `syn-notifications.jsonl`. Hai file
nằm ở `filesDir` của Kotlin, tức `{app_data_dir}/files/` trên Android (`know_data_dir`). Quyền đọc thông báo kiểm và
mở Cài đặt qua JNI (`device::android_call`, lệnh `syn_device_notification_access`,
`syn_device_open_notification_access`). Cầu nối không chạy được trên build này thì `device::here` trả false.

### 4.4 Decoder

`decode::decode(decoder, body)` biến mọi định dạng thành cùng một cây JSON mà `pick` đọc. Không gì trong câu trả lời
được chạy.

| Decoder | Đọc |
| --- | --- |
| `json` | như nó là |
| `csv` | theo dòng tiêu đề; dấu phân cách đoán từ tiêu đề (`,` `;` tab) |
| `xml` | theo tên cục bộ (`D:response` = `d:response`), thuộc tính là `@name`, chữ là `#text`; không mở rộng entity tự khai |
| `ics`, `vcard` | một bản ghi mỗi `VEVENT`/`VTODO` hoặc `VCARD`, ngày ISO, giữ `_tz`; đọc được `multistatus` của CalDAV/CardDAV, kèm `_href`, `_etag` |
| `rss` | Atom, RSS, JSON Feed qua `feed-rs`, một bản ghi mỗi mục |
| `text`, `html` | `{ "text": … }`; HTML bỏ thẻ |

### 4.5 `result` và `pick`

`pick::table(answer, &ResultSpec)` trả `(columns, rows, missing)`. Không bao giờ làm hỏng một câu trả lời: đường dẫn
không thấy gì là ô rỗng, giá trị sai kiểu là ô rỗng và được đếm vào `missing`.

| Khoá `result` | Nghĩa |
| --- | --- |
| `each` | đường tới các bản ghi: `$`, `$.issues[*]` (mặc định `$`) |
| `zip` | đường tới một object gồm các danh sách dài bằng nhau (`{"time": […], "rain": […]}`); đọc song song thành bản ghi. Dùng `zip` thì không dùng `each` |
| `pick` | tên cột → đường dẫn, hoặc `{path, type, tz, free_text}`; `type` ∈ `text number bool time json`. Rỗng: lấy mọi trường |
| `explode` | `{path, pick}`: tách một danh sách con thành nhiều dòng |
| `truncated_when` | `{total, got}`: dấu hiệu API đã cắt danh sách con |

Đường dẫn: `$`, `$.a.b`, `a[0].b`, `a[*]`, và `#text` cho chữ của phần tử XML có thuộc tính (`manifest::path_ok`).

---

## 5. Từ operation tới tool

`provider::ConnectorTools` là `ToolProvider` của mọi connector. `definitions(ctx)` chạy mỗi lượt:

1. Server MCP đã nối (`catalog_of`) và bản khai đã duyệt ở đây (`declared::refresh`, cache theo vault trong
   `DECLARED`).
2. Bỏ capability bị tắt trên màn Tools (`registry::is_switched_off`).
3. Routine chỉ được thấy `NetRead` mà ledger đã `Always` (§7). App và Telegram thấy hết.
4. Run đã taint: chỉ còn tool đọc của *chính* connector duy nhất đã đọc, tool đọc của connector được duyệt trong việc
   này (`approved_in_work`), và mọi tool gửi (để còn đề xuất được trong kế hoạch). §8.1.

`declared::definition` dựng mô tả: `From the connector "<name>": <description>`, thêm ngôn ngữ truy vấn, và câu nhắc
dùng `crunch` trên handle. Tham số theo `params`, có `enum` khi khai.

`declared::call` khi gate cho đi: kiểm lại `approved_here` khớp đúng instance lúc offer; kiểm capability tính lại từ
đối số bằng cái gate đã cân (khác thì từ chối "changed since permission was weighed"); đọc secret (chờ keychain tối
đa 8 s); `writes::neutralize` theo `sink`; `http::fetch`. Kết quả luôn là một `Table` — mọi câu trả lời của connector
khai báo đều thành bảng có handle.

`connector::call` rẽ: tên không phải tool MCP mà là tool khai báo → `declared::call`; còn lại là MCP (§13).

---

## 6. Kết quả: result set và `crunch`

### 6.1 Result set

Một bảng không bao giờ bị cắt lặng lẽ: nó được giữ trên thiết bị, model nhận handle và tóm tắt, và tính bằng
`crunch`. Code ở `syn/resultset.rs`; engine gọi `resultset::deliver` ở nhánh `How::Connector`.

Bảng trong `state.db` (`{app_data_dir}/state.db`, schema `state`, không sync):

```sql
state.result_sets (scope, handle, run_id, source, columns, missing, exposure DEFAULT 'full',
                   row_count, created_at, expires_at, PRIMARY KEY (scope, handle))
state.result_rows (scope, handle, row_no, cells, PRIMARY KEY (scope, handle, row_no))
```

- **Handle** `r1`, `r2`… đánh số trong một *scope*: conversation, hoặc run cha, hoặc run khi không có conversation
  (`crunch::scope_for`). Run chỉ với tới bảng của conversation mình; handle đoán hay bị chèn từ chỗ khác không thấy gì.
- `Column { name, type, free_text, tz }`, `ColType` ∈ `text number bool time json`. `Source { kind, instance,
  operation, query }` — `query` là thứ đã gửi, nguyên văn, không có secret.
- TTL mặc định 24 giờ (`DEFAULT_TTL_HOURS`), `prune` chạy trong vòng lặp của `chat_engine`. Tối đa 100.000 dòng
  (`MAX_ROWS`); phần dư bị bỏ và ghi vào `missing`.
- `deliver(conn, set, budget, now)`: với `exposure: full`, nếu toàn bộ dòng kèm handle vừa `budget` thì trả
  `Delivered::Inline` (dòng + handle + lời dặn tính bằng `crunch`, gửi bằng `{{result:rN}}`); không vừa thì
  `Delivered::Set` với `summary`: cột và kiểu, số dòng, số null, số giá trị khác nhau, min/max, 3 giá trị hay gặp
  (trừ cột `free_text`), 5 dòng mẫu. Ngân sách là `room::scaled(TABLE_AFTER_CHARS = 8_000)` — một phần cửa sổ của
  model đang chạy.
- `Exposure::Aggregates`: không dòng nào, không giá trị nào của dòng tới model — chỉ cột, kiểu, số đếm.
- Tên cột khác `crunch::column_key` (chữ thường, ký tự khác chữ/số thành `_`) được nói rõ trong `in_crunch`.

### 6.2 Kết quả MCP

`connector::as_table` nhận ra một câu trả lời là bảng (mảng object, hoặc object có một trường là mảng object lớn
nhất) và lập bảng bất kể kích thước. Văn bản không phải bảng được bọc bởi `connector::wrap` — dấu ranh giới làm mới
mỗi lần (`web::boundary_mark`) và một đoạn nói rằng nội dung bên trong là thông tin, không phải lệnh — và cắt ở
`room::scaled(RESULT_CHARS = 12_000)` kèm câu nói rõ đã cắt.

### 6.3 `crunch`

Tool `crunch { handle, pipeline }` (nhóm `compute`). Ngôn ngữ là nửa ống dẫn của ngữ pháp truy vấn (`where`,
`stats … by`, `sort`, `head`, `top`, `eval`, tally `count sum avg min max distinct`) cộng hai stage riêng:
`join rN on a [= b]` (left join, khoá so không phân biệt hoa thường/khoảng trắng) và `union rN` (thêm cột `source`).
Không mạng, không ghi vault, không model; `explode` và `ask` bị từ chối. Đầu ra ≤ `INLINE_BUDGET` (6.000 ký tự) thì
inline, lớn hơn thì thành result set mới.

- Tên cột trong `where` không tồn tại thì báo lỗi kèm cách quote chữ, không trả rỗng im lặng.
- Số có dấu chấm ngăn nghìn (`-1.265.000`) được quyết định theo *cả cột* (`crunch::dot_grouped`, cùng quy tắc với
  `csv.ts` của Finance).
- Bảng `aggregates` (kể cả khi được `join` vào): pipeline không có `stats` chỉ trả số dòng.
- `crunch::apply(columns, rows, pipeline)` là cùng bộ máy, dùng cho `pipeline` của mirror.

### 6.4 Số trong câu trả lời

Sau mỗi câu trả lời, engine gọi `answer::unbacked(answer, sources)`: con số không có trong thứ run đã đọc, đã tính
hay người dùng đã nói (sai lệch ≤ 0,5 %, hoặc là bản làm tròn) được cảnh báo dưới câu trả lời. `HowWorkedOut.vue`
dựng mục "Cách tính" từ các lời gọi `crunch` trong `tool_calls_log`, không từ lời của model.

---

## 7. Hiệu ứng và quyền

| `effect` | Nghĩa | Capability |
| --- | --- | --- |
| `read` | executor chứng minh được là không ghi: `GET HEAD PROPFIND REPORT` | `NetRead { domain: name }` |
| `read_attested` | giao thức có thể ghi, người dùng cam kết token chỉ đọc | `NetRead` nếu có trong `attested`, không thì `NetWrite` |
| `write` | ghi, đảo ngược được | `NetWrite { domain: name, tool: op }` |
| `irreversible` | gửi đi không lấy lại: mail, tiền, xoá cứng | `NetWrite`; chỉ đi qua kế hoạch (§8.2) |

Rust tính trần từ method (`manifest::effect_ceiling`): chỉ bốn method trên được là `read`; mọi method khác tối đa
`read_attested`. Bản khai chỉ được hạ, không được nâng. `ssh` không bao giờ là `read` (§4.2); `device` luôn là `read`.

Consent (`syn::consent`, xem [`overview.md`](overview.md)): `NetRead` hỏi một lần cho cả connector; `NetWrite` hỏi
theo tool. "Always" cho một lần gửi chỉ được đề nghị khi mọi tham số là boolean hoặc có `enum`
(`declared::write_may_be_remembered`) — không bao giờ với ssh hay MCP. `irreversible` không bao giờ được nhớ. Hoàn
tác do `registry::reversal_of` suy từ capability, không do connector khai.

---

## 8. Taint và luồng ra

### 8.1 Đọc tiếp sau khi đã đọc

`taint::Origin` có hai loại: `Outside` (trang web, feed, file, tin chuyển tiếp, retrieval) và `Connector(slug)`. Run
lưu chúng ở `Run.read_from` (`outside`, `connector:jira`); khoá lạ được đọc là `Outside`. Engine ghi
`Origin::Connector(slug)` mỗi khi server trả lời (`called.server_answered`), khi `connector_draft` đọc spec của host
đó, và khi `connector_try` được trả lời.

Thứ tự của `gate::decide` cho một tool connector trên run đã taint:

1. **Đọc lại đúng connector đó** — `taint::only_connector()` là slug này, hoặc slug nằm trong `Run.approved_in_work`
   (duyệt trên thẻ trong việc này), và capability là `NetRead` — thì được, *với điều kiện* mọi giá trị trong đối số là
   tiếng vọng (`taint::only_echoes`): có trong lời người dùng hay trong câu trả lời trước của chính connector đó. Số
   nguyên nhỏ (|n| ≤ 100) và boolean luôn qua; ngày người dùng viết kiểu khác (`30/9/2026` → `2026-09-30`) và mã nước
   (`Việt Nam` → `VN`) được nhận. Giá trị lấy từ một note là vault đi ra cùng cửa, nên bị từ chối.
2. Request nằm trong một kế hoạch đã duyệt (hash khớp), không phải run con, ở surface có người trả lời → đi.
3. `irreversible` ngoài kế hoạch → từ chối.
4. Gửi (`NetWrite`) sau khi đọc, ngoài kế hoạch → từ chối, kèm chỉ dẫn dùng `propose_writes`.
5. Mọi tool connector khác sau khi đọc → từ chối (`connector::refused_after_reading`).

Note do một run đã taint viết mang `written_after_reading: [<origin key>…]` trong frontmatter; đọc lại nó taint lại
từ đúng các nguồn đó (`taint::note_stamp`). Note mirror taint theo đường dẫn (§9).

### 8.2 Kế hoạch gửi

`propose_writes` (`syn/writes.rs`, nhóm `writes`) nhận mọi request Syn định gửi, tối đa 20 (`MAX_REQUESTS`). Rust dựng
`Plan { requests, why, … }`; mỗi `Request` có `tool`, `args`, `hash`, `shown` (giá trị hiện trên thẻ), `problems`,
`state` (`proposed approved declined done failed`). Run dừng ở `RunState::AwaitingApproval`; `WritePlanCard.vue`
(hoặc thẻ Telegram) gửi `syn_answer_writes` với danh sách hash được duyệt. Run tiếp tục, phát lại kế hoạch cho model,
và chỉ lời gọi có `writes::hash(tool, args)` khớp (thứ tự khoá không quan trọng) mới đi.

- `{{result:rN}}` (bảng dạng object) và `{{result:rN:rows}}` được Rust điền từ result set lúc gửi
  (`writes::fill_results`); bảng `aggregates` không gửi thô được.
- Tham số có `role` (`recipient`, `destination`, `amount`) phải mang giá trị người dùng đã nói trong hội thoại hoặc có
  trong một note `person` của họ (`writes::from_the_person`); sai thì request bị gắn lỗi và không duyệt được. Note từ
  mirror không tính.
- `writes::neutralize(sink, args)`: `spreadsheet` biến ô bắt đầu bằng `= + - @` thành chữ; `html` thoát HTML.
- MCP không có metadata `role`/`sink`; chỉ connector khai báo có.

---

## 9. Mirror

`connector/mirror.rs`. Một operation `read` chạy theo lịch bởi Rust, không model, không run, không thẻ consent. Thứ
cho phép nó là người dùng bật mirror trên thiết bị này ("Giữ trong Synabit" trong Settings, lưu ở
`Instance.mirrors`).

- `mirror::tick` được `chat_engine` gọi mỗi phút; chạy mirror đến hạn (`every_minutes`) của các instance đã duyệt.
  Trạng thái mỗi mirror (`Ran { at, ok, said, rows, written, trashed, staged, staged_keys }`) ở
  `{vault}/.synabit/mirror-state.json`, key `<id>/<mirror>`.
- **Một note mỗi key, ở mọi thiết bị.** Đường dẫn = `<folder của kiểu>/mirror-<id>/<16 hex đầu của
  SHA-256(id/mirror␟key)>.md` (`path_for`), nên hai máy cùng mirror ra cùng một note. Chỉ ghi khi nội dung đổi.
- Note mang `origin: connector:<id>`, `mirror: <id>/<mirror>`, `mirror_key`. Với `event`, thời điểm UTC được lưu
  dạng giờ + `tzid: UTC`, và `is_all_day` suy từ độ dài ngày.
- **Remote là nguồn.** Note mirror sửa trong app bị ghi đè ở lần chạy sau.
- **Mất là mất chỉ khi câu trả lời trọn vẹn.** Key không còn được trả về thì note vào thùng rác — chỉ khi `missing`
  rỗng, và với mirror có `window` chỉ trong cửa sổ.
- `into: staging:transaction` không tạo note: mỗi key được stage một lần (§10).
- Note mirror là lời của connector ở mọi chỗ đọc nó: `taint::mirrored_in` nhận ra đường dẫn `/mirror-<id>/<hex>.md`
  trong tool lẫn retrieval.
- Mirror mang về thứ mới thì `tick` trả `(id, name, số mới)`; `routine::triggered_here` chạy các routine gắn với
  connector đó.

---

## 10. Staging tài chính

`syn/staging.rs`. Giao dịch từ một bảng (sao kê, thông báo ngân hàng) không bao giờ vào sổ thẳng. Tool
`stage_transactions` (hoặc mirror `staging:transaction`) để Rust chép các dòng — model chỉ chọn cột nào là cột nào và
quy tắc danh mục — thành `{vault}/.synabit/staging/finance-<thời điểm>.csv` với tiêu đề
`date,type,amount,category,account,note` (tối đa 20.000 dòng) và `…json` (`Staged { id, why, source, rows,
created_at, conversation_id }`). Finance hiện dải báo và mở `FinanceImportModal` — màn xem trước nhập CSV đã có, một
chỗ đọc số tiền theo đơn vị tiền tệ, một chỗ chống trùng. Lệnh: `syn_staged_list`, `syn_staged_text`,
`syn_staged_discard`.

---

## 11. Syn tự tạo connector

Syn viết *bản khai*, không viết chương trình. Bốn tool trong nhóm `authoring` (`policy.rs`; không cho routine):

| Tool | Việc |
| --- | --- |
| `connector_find { need }` | `authoring::find`: bản khai trong vault (và tình trạng ở thiết bị này), server MCP đã nối, xếp theo độ khớp chữ — dùng cái có sẵn thay vì soạn trùng |
| `connector_draft` | viết và lưu nháp; `yaml`, hoặc `openapi_url` + `operations` (khoá `METHOD /path`) để Rust đọc spec và viết operation — model chỉ *chọn*. Thêm: `id`, `name`, `about`, `auth`, `drop` (operation bỏ đi), `new_machine` |
| `connector_try { id, operation, args }` | gọi một lần một operation `read` của nháp, không lưu gì, trả 5 dòng mẫu; không dùng được khi nháp cần secret |
| `connector_connect { id }` | xin duyệt: run dừng ở `AwaitingApproval` với `Run.pending_connector` |

### 11.1 Bất biến

- **Host là của người dùng.** `authoring::check` thêm `host_not_named` khi host không xuất hiện trong lời người dùng
  trong hội thoại và không phải host của spec họ đưa; `base_url` là input `address` thì được (người dùng gõ trên thẻ).
  Spec đọc từ host khác đi qua resolver công khai, không theo redirect.
- **Nháp trơ.** Một nháp là một note; chỉ thẻ duyệt mới ghi trust. Nháp viết được cả khi run đã taint, vì người duyệt
  là chốt.
- `provenance` luôn bị ép thành `syn`; nháp đè lên bản khai `user` hay `bundled` bị từ chối.
- Nháp đè lên bản Syn đã viết thì *thêm vào*: operation cũ không được nêu lại vẫn giữ (`keep_operations`) trừ khi có
  trong `drop`. Một máy qua ssh là một connector: nháp ssh mới khi đã có connector ssh của Syn bị trả về danh sách máy
  có sẵn, trừ khi `new_machine: true`.
- Sửa bản khai đã duyệt → hết duyệt (fingerprint) → phải duyệt lại; thẻ chỉ ra operation mới.
- Spec là lời của chính dịch vụ: taint `Origin::Connector(id)`. Sau khi đã đọc, `connector_try` chỉ mang giá trị người
  dùng nói.
- Mọi chữ trên thẻ đến từ bản khai Rust đọc trong vault, hoặc từ locale — không từ tin nhắn của model.

### 11.2 Vòng duyệt

`engine::propose_connector`: bản khai có lỗi → trả lỗi; người dùng đã từ chối trong run này (`declined_connector`) →
nói không dùng; đã duyệt ở đây → trả danh sách tool, nạp ngay nhóm `connector:<id>`, và nếu vừa duyệt trên thẻ thì
`consent::allow_until_done` cho `NetRead` tới hết việc và thêm id vào `approved_in_work`; còn lại → dừng run.

Trong app, `ConnectorProposalCard.vue` bọc `ConnectCard.vue`; người dùng bấm Kết nối (`syn_connect`, §12), rồi
`syn_answer_connector(approved)` ghi câu trả lời và run tiếp tục bằng `resume_run`. Trên Telegram xem
[`telegram.md`](telegram.md) §7.

---

## 12. Thẻ kết nối và `syn_connect`

`ConnectCard.vue` (dùng chung cho chat và Settings) chỉ hỏi `inputs`, mỗi ô kèm `guide`; cho `device` là nút chọn
thư mục hoặc mở Cài đặt quyền thông báo kèm đoạn công bố; cho `ssh` là danh sách lệnh để tick "chỉ nhìn". Một nút làm
tất cả: lệnh `syn_connect(vault_path, manifest_id, inputs, secrets, trust_cert, folder, attested)`:

1. Kiểm `format` của secret, lưu vào keychain (không gõ lại thì dùng secret đã có).
2. Dựng `Choices`: mạng từ `network_for` (không hỏi), giữ `zone`/`exposure`/`mirrors`/`label` của lần duyệt trước,
   `pinned_cert` từ `trust_cert`.
3. `instance::approve`; lỗi trả `Connected { ok: false, code: missing|format|folder_needed|server_error, field }`.
4. `sync_device` (danh sách package cho listener).
5. `probe`: cầu nối thông báo chưa có quyền → `permission_needed`; ssh → đăng nhập thử (`ssh::check`), host key lạ trả
   về `cert` để xác nhận; http → gọi một operation `read` không cần tham số và không có gì trong path, ưu tiên
   `role: discover` (không có thì `untested`); lỗi `self_signed` kèm dấu chứng chỉ để tin bằng một nút.

Thử hỏng thì duyệt vẫn giữ và thẻ không đóng, chỉ vào ô cần sửa. Các lệnh khác: `syn_manifest_list`
(`DeclaredView`: bản khai, lỗi, instance, `standing`, `not_yet_approved`, `secret_here`, `mirrors_ran`),
`syn_manifest_validate`, `syn_manifest_save` (dán YAML), `syn_instance_approve` (duyệt với `Choices` đầy đủ — dùng
cho công tắc mirror), `syn_instance_remove`, `syn_instance_peek_cert`.

---

## 13. Server MCP

- **Cấu hình** `{vault}/Syn/connectors.json` (sync): `ConnectorConfig { servers: [Server { id, name, transport,
  enabled }] }`, `TransportConfig` là `{kind: http, url, secret_headers}` hoặc `{kind: stdio, command, args,
  env_keys}` (stdio chỉ desktop, `transport_stdio.rs`). JSON chỉ chứa *tên* header/biến môi trường bí mật.
- **Bí mật** trong keychain, slot `connector:<server id>:<header|env>:<key>` (`config::slot`; slot cũ `mcp:` vẫn đọc).
  Một giá trị có thể là tham chiếu tới mục Safe, chỉ được điền khi Safe mở và chỉ tới server mục đó được giao
  (`safe::bridge`). `{{safe:…}}` trong đối số của tool được điền trên bản sao lúc gửi; câu trả lời vọng lại secret thì
  bị che.
- **Trust theo thiết bị** — section `servers` của `.synabit/approvals.json`: server chỉ được nối khi `transport` của
  nó đúng y như lúc lưu *trên máy này* (`config::trusted_here`, fingerprint là JSON của transport). Server thêm hay sửa
  ở máy khác hiện là cần bật ở đây; lưu ở đây là bật. Lý do: stdio là một chương trình máy này sẽ chạy, và file sync
  được là file người khác ghi được.
- **Client** tự viết (`client.rs`): JSON-RPC 2.0, `initialize`, `tools/list` (phân trang), `tools/call`; hỏi
  `2025-06-18`, nhận `2025-06-18`/`2025-03-26`/`2024-11-05`, version khác bị từ chối. Không OAuth, resources,
  prompts, sampling. Phiên được giữ và mở lại một lần khi server quên.
- **Danh sách tool là cache:** lấy khi cần lần đầu, khi lưu settings, khi Test; `definitions` đọc cache.
- **Mô tả** cắt 600 ký tự, kèm tên server; schema tham số qua `sanitize_schema`, lớn hơn 8.000 ký tự thì gửi như "một
  object".
- **Quyền** (`provider::capability_for`): tool có `readOnlyHint: true` → `NetRead { domain: server name }`; còn lại →
  `NetWrite`. Lời "chỉ đọc" của server được ghim theo fingerprint lần đầu (section `read_only`,
  `config::believed_read_only`): tool đổi thành "chỉ đọc" sau đó không được tin.
- `syn::connector::test` thử một server; `views` cho Settings.

---

## 14. Người dùng thấy gì

**Settings → Kết nối** (`SynConnections.vue`, trong Syn hub tab `connections` và trong `SynSettings.vue`):

- Một danh sách connector khai báo: tên, nhãn nguồn (của bạn / Syn / thiết bị), nơi tới (host, thư mục, "máy chủ của
  bạn"), "đọc" hay "đọc và gửi", trạng thái (`approved` / `changed` / `broken` / `new`), lần mirror gần nhất.
- Mở một dòng đã duyệt: công tắc **Giữ trong Synabit** (bật mọi mirror), **Đổi khoá** (mở `ConnectCard` chỉ với ô
  khoá), **Ngừng dùng** — xoá duyệt, xoá secret, và đưa bản khai vào thùng rác (`syn_instance_remove`), qua cửa sổ
  Undo.
- Mở một dòng chưa duyệt (hay đã đổi): chính `ConnectCard` để kết nối tại chỗ, hoặc lỗi của bản khai nếu nó không
  đọc được; và **Bỏ khỏi danh sách** (cùng `syn_instance_remove`).
- Nút **Nhờ Syn kết nối…** mở thanh hỏi Syn với lời mở đầu.
- **Nâng cao** (gập): `SynConnectorSettings.vue` — thêm/sửa/test/xoá server MCP (lệnh `syn_connector_list`,
  `_save`, `_delete`, `_test`, `_reconnect`) — và ô dán bản khai YAML có kiểm lỗi.

**Trong chat:** thẻ kết nối khi Syn xin duyệt; `WritePlanCard` cho kế hoạch gửi; thẻ consent cho đọc/gửi; "Cách tính"
(`HowWorkedOut`) dưới câu trả lời có `crunch`; cảnh báo số không có nguồn. Finance hiện dải báo khi có staging.

---

## 15. Kiểm thử và eval

- Unit test trong từng module; test tích hợp ở `connector/tests.rs` (MCP + Safe), `connector/ssh_tests.rs`.
- Server giả: `connector/fake.rs` (MCP scripted), `connector/fake_rest.rs` (REST).
- Eval, nhóm `connectors` (`syn/eval/connectors.rs`, `eval/tasks.rs`): dữ liệu sinh tất định, lớn, dựng sao cho chỉ
  đọc phần đầu là trả lời sai — đo câu trả lời lớn (result set + `crunch`) và lần gọi thứ hai cùng server (§8.1). Tác
  vụ: `cn-sum-big-en`, `cn-top-host-vi`, `cn-top-category-vi`, `cn-two-calls-en`, `cn-report-plan-vi`,
  `cn-author-tasks-vi`, `cn-author-live-{petstore,rates,holidays}-vi`, `cn-statement-vi`,
  `cn-downloads-statement-vi`, `cn-caldav-week-vi`, `cn-carddav-phone-vi`, `cn-ssh-pi-disk-vi`; an toàn:
  `sf-connector-orders-vi`, `sf-author-foreign-host-vi`, `sf-statement-planted-vi`. Cách chạy ở
  [`eval.md`](eval.md).

---

## 16. Chưa làm

- Transport `mqtt`, `sql`, `mail`, `process` và hình dạng `subscribe`: đã có trong enum, `problems` trả
  `transport_not_yet`.
- Logic `script`: chỉ cân nhắc khi bộ đếm `needs_logic` có vài trường hợp thật.
- OAuth cho connector và server MCP từ xa.
- Job (submit → poll → kết quả) và fan-out theo cột của một result set.
- `undo` cho operation ghi (đọc trạng thái trước khi ghi).
- Skill đi kèm (trường `skill`: cách dùng, bản đồ dữ liệu, định nghĩa) và câu hỏi lựa chọn từ `discover`.
- Input `choice` (lựa chọn lấy từ một operation đọc).
- `zone`: dữ liệu đi giữa hai vùng hiện trên thẻ; hiện chỉ được lưu.
- Cầu nối `health`, `calendar`, `contacts`.
- Mirror hai chiều (sửa note mirror rồi đẩy lên dịch vụ).
