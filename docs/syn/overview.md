# Syn: tổng quan

Syn là agent có sẵn trong Synabit. Tài liệu này mô tả lõi của nó như mã đang có: vòng chạy, provider, tool, mô hình an
toàn, trí nhớ, kỹ năng, việc dài, phòng trên máy, giao diện hội thoại và dữ liệu trên đĩa. Các phần có tài liệu riêng:

- kết nối dịch vụ (connector khai báo, MCP, SSH, mirror): [`connectors.md`](connectors.md);
- Syn qua Telegram: [`telegram.md`](telegram.md);
- hình tương tác (`show_visual`, khung `synvisual`): [`visuals.md`](visuals.md);
- eval: [`eval.md`](eval.md).

Kiến trúc chung của app ở [`../architecture.md`](../architecture.md), mô hình node ở [`../data-model.md`](../data-model.md).

---

## 1. Syn là gì

Syn là một agent gọi tool, chạy trong tiến trình Rust của app, làm việc trên vault của người dùng. Người dùng hỏi từ
Messages, AskBar, QuickEntry, Telegram, hoặc một routine tự hỏi theo giờ; mọi đường đều đi vào một hàm
(`commands::syn::send_message_inner`). Model là của một provider (Ollama trên máy, hoặc OpenAI-compatible, Gemini,
Anthropic). Mọi thứ Syn biết và biết làm đều là file trong vault: trí nhớ, kỹ năng, chỉ dẫn `SYN.md`, routine, bản khai
connector. Mọi thứ nó được phép làm do Rust quyết định, không do model: một bảng chính sách cho mỗi tool, taint theo
luồng dữ liệu, một hàm `gate::decide` thuần, sổ quyền theo từng thiết bị. Trên macOS, Syn còn có phòng kín do kernel
giữ để chạy chương trình thật (§11).

### 1.1 Nguyên tắc còn giữ trong mã

- **An toàn là cấu trúc, không phải lời dặn.** Lời trong dữ liệu không đổi được quyền. Chữ trên thẻ duyệt do Rust dựng
  từ chính đối tượng (lời gọi, note như đang có trên đĩa), không từ lời model.
- **Syn soạn, người bấm.** Syn viết được kỹ năng, routine, connector, nhưng viết ra ở trạng thái tắt. Chỉ nút trên thẻ
  bật chúng. Model không có đường nào tự bật.
- **Số học trên transcript thắng hỏi model.** Phát hiện lời sửa (`correction`), chuỗi lặp (`skill::repeated_chain`),
  nhịp (`tempo`), căn cứ (`footing`), URL bịa và số không nguồn (`answer`), notice: đều là phép tính tất định. Lý do đã
  đo: một câu dặn thêm vào prompt cho model local không đổi được gì và bị gỡ (ADR rag-vs-agentic 2026-09-03, trong lịch
  sử git). Một bộ chấm tự tin mà sai còn hại hơn không có bộ chấm, nên các probe so sánh trí nhớ in hai câu trả lời
  cạnh nhau cho người đọc, không chấm điểm (`memory::memory_changes_the_answer`).
- **Tool mà model phải tự nghĩ ra để gọi thì không được gọi.** `recall` không được gọi lần nào trong 15 run thật (ADR
  memory-shape 2026-09-04). Vì vậy trí nhớ, kỹ năng hợp câu hỏi, khối thời gian, phép đếm tức thì đều được Rust đặt sẵn
  vào prompt trước khi hỏi model (§3.3). Tool vẫn còn làm đường tràn.
- **Một cơ chế mới phải đo được nó có chạy không.** `syn::stats` đếm từ các run trên đĩa; con số chỉ hiện trên máy,
  không gửi đi đâu (§10.4).
- **Ghi vào vault không hỏi, vì hoàn tác được.** Thùng rác và lịch sử phiên bản đưa mọi lần ghi về. Thứ gì không hoàn
  tác được (gửi ra ngoài, chạy lệnh ngoài phòng) thì hỏi.

---

## 2. Bản đồ mã

Rust trong `src-tauri/src/syn/` (khoảng 60 module) cùng `commands/syn.rs`, `commands/machine.rs`, `chat_engine.rs`,
`models/syn.rs`. Theo vai trò:

| Vai trò | Module |
| --- | --- |
| Điểm vào, một lượt | `commands/syn.rs` (`send_message_inner`, `gather`, `messages_for`, `start_run`, `settle`, `write_turn`, `reflect_after`, `learn_a_skill`, `run_routine`, các lệnh `syn_answer_*`) |
| Vòng chạy | `engine.rs` (`SynEngine::drive`, `steer`, đường browse, delegate, connector), `run.rs` (`Run`, `Budget`, lưu, `replay`, `claim_resume`, `continuable`) |
| Prompt và cửa sổ | `prompt.rs` (`PromptPlan`), `context.rs`, `calibration.rs`, `room.rs` (phần cửa sổ cho một kết quả), `tempo.rs`, `focus.rs` |
| Provider | `provider/` (`mod.rs` trait `ChatProvider`, `ollama`, `openai`, `gemini`, `anthropic`, `retry`, `guarded`, `capability`) |
| Tool | `tools.rs` (định nghĩa, `execute_tool`), `registry.rs`, `policy.rs`, `toolset.rs`, `surface.rs` |
| An toàn | `gate.rs`, `taint.rs`, `consent.rs`, `approvals.rs`, `audit.rs`, `changes.rs`, `writes.rs`, `locks.rs`, `ambiguity.rs`, `family_safe.rs` |
| Kiểm câu trả lời | `answer.rs`, `footing.rs`, `invariants` (ngoài `syn/`) |
| Trí nhớ, chỉ dẫn | `memory.rs`, `proposal.rs`, `reflect.rs`, `correction.rs`, `instructions.rs` |
| Ngữ cảnh vault | `rag.rs` |
| Kỹ năng, việc tự làm | `skill.rs`, `recipe.rs`, `drafting.rs`, `routine.rs`, `notice.rs` |
| Bảng và tính toán | `resultset.rs`, `crunch.rs`, `script.rs` (`compute`), `spreadsheet.rs`, `staging.rs`, `rich_table.rs` |
| Việc dài | `thread.rs`, `delegate.rs`, `stats.rs` |
| Web | `web.rs`, `browser.rs`, `pane.rs` |
| Máy | `machine/` (§11), `packages.rs`, `utility.rs` |
| Bảng trắng, sơ đồ | `board.rs`, `board_assist.rs`, `board_shapes.rs`, `freehand.rs`, `mindmap.rs`, `note_markup.rs`, `narrative.rs` |
| Lần đầu, thiết lập | `onboarding.rs`, `settings.rs` |
| Khác | `conversation.rs`, `vault_json.rs`, `connector/` ([`connectors.md`](connectors.md)), `telegram/` ([`telegram.md`](telegram.md)), `visual/` ([`visuals.md`](visuals.md)), `eval/` ([`eval.md`](eval.md)) |

Front end: `src/mini-apps/messages/` (Messages: `MessagesApp.vue`, `ChatPanel.vue`, `MessageBubble.vue`, các thẻ, các
composable `useSyn*`), `src/shared/syn/` (AskBar, `SynCard`, `RunProgress`, `pane.ts`, `focus.ts`, `useSynDeveloper`),
`src/shared/components/SynVisual.vue`.

---

## 3. Một lượt chạy

### 3.1 Bề mặt và nguồn khởi động

`surface::Surface` nói câu hỏi đến từ đâu, và quyết định tool nào được đưa ra:

- `App`: người ngồi trước app (Messages, AskBar, QuickEntry). Hỏi được mọi loại thẻ.
- `Telegram`: người đó, từ điện thoại. Được đưa những gì app được đưa, trừ tool đánh dấu `at_the_computer`, cộng
  `capture`. Thẻ sang điện thoại thành nút bấm ([`telegram.md`](telegram.md)).
- `Routine`: không ai nhìn. Chỉ đọc và tạo mới; thiếu quyền thì dừng ở "Chờ bạn".

`run::Trigger` nói cái gì khởi động run: `User` hoặc `Schedule`. Hai trục độc lập.

Syn tắt (`SynSettings::enabled = false`) thì `send_message_inner` trả lỗi trước khi ghi bất cứ gì. Công tắc được giữ ở
hàm này, không chỉ ở màn hình.

### 3.2 Các bước của `send_message_inner`

1. Đọc settings (`settings::load_settings`, phần provider lấy từ máy này, §6.4).
2. Đọc hội thoại dưới khoá của hội thoại (`conversation::hold`) chỉ trong lúc đọc, để tin khác vào cùng hội thoại không
   phải chờ run dài. Chọn model (`choose_model`: model của lần gửi, rồi model ghim của hội thoại nếu cùng provider, rồi
   mặc định; Telegram luôn dùng mặc định).
3. Nếu là chạy tiếp (`resume_run`), giành quyền trả lời câu hỏi đó trước khi ghi gì (`run::claim_resume`): bấm hai lần
   hay hai máy thì lần sau bị từ chối.
4. `open_turn`: đưa câu hỏi vào hội thoại.
5. `gather`: mọi thứ prompt cần, dưới một khoá DB (§3.3).
6. `messages_for`: dựng system prompt và lịch sử.
7. `start_run`: tạo `Run`, mang trạng thái từ run được chạy tiếp (`carry_over`), xác định lời gọi phát lại.
8. `SynEngine::drive` (§3.4).
9. `settle`: trích dẫn, nguồn, căn cứ (§3.6).
10. `write_turn`: đọc lại file hội thoại dưới khoá và ghi lượt này vào bản đang có, để hai câu trả lời xong cùng lúc
    không xoá nhau.
11. `reflect_after`: phản tư nền (§7.3) và học kỹ năng (§9.4).

Câu trả lời nói "đã lưu" mà không có tool nào thành công thì ghi bất biến `syn.claims-match-tools` (`invariants`).

### 3.3 Prompt

`prompt::PromptPlan` là danh sách phần có tên, mỗi phần biết mình bỏ được hay không; plan giữ ngân sách
(`DEFAULT_BUDGET_CHARS`, khoảng 6.300 token theo ước lượng 4 ký tự một token, đặt cạnh cửa sổ 8.192 của Ollama) và ghi
lại phần nào bị bỏ. Đếm bằng ký tự; `calibration` học tỉ lệ ký tự/token thật theo provider và model từ `Usage::input`.

Phần không đổi đứng trước (identity, `RULES`, `TOOL_SHAPE`, chỉ dẫn, chỉ mục kỹ năng, trí nhớ), phần của lượt này đứng
sau tiêu đề `TURN_HEADING` ("=== THIS MESSAGE ==="). OpenAI và Gemini cache theo tiền tố nên hưởng sẵn; Anthropic được
gửi hai khối system tách ở `prompt::split_at_turn`, khối đầu có `cache_control`. Test
`rag::tests::the_system_prompt_matches_its_snapshot` giữ prompt đúng từng byte so với bản chụp.

Những gì `gather` đặt sẵn, không chờ model gọi tool:

| Khối | Nguồn |
| --- | --- |
| Chỉ dẫn thường trực | `SYN.md` (§7.1) + câu cố định của chế độ gia đình (`family_safe::append`, luôn đứng sau `SYN.md`) |
| Trí nhớ | `memory::memory_block`, mọi memory, hết ngân sách thì cắt memory không ghim trước |
| Chỉ mục kỹ năng | `skill::index_block`, chỉ kỹ năng được phép trên máy này |
| Một kỹ năng hợp câu hỏi | `skill::chosen_for` khớp từ với mô tả; thân kỹ năng được đặt vào, run ghi `skill_injected` |
| Phép đếm tức thì | `tempo::of`: câu hỏi kiểu "có bao nhiêu task chưa xong" với một kiểu có thật trong vault; Rust chạy truy vấn và đặt con số vào prompt. Run vẫn có mọi tool |
| Thời gian | `timeline::asked::span_in`: câu hỏi nói về một khoảng thời gian thì khối timeline được đặt vào |
| Thread đang mở | `thread::get(..).block()` khi câu hỏi đến từ trong một thread |
| Màn hình | `focus::Focus` (app đang mở, node, tiêu đề, đoạn bôi đen; trang pane đang hiện) đi cùng request |
| Ngữ cảnh vault | `rag::retrieve_context` (§8), đánh số `[n]` |

Lịch sử: `build_pruned_history` cắt theo `max_history_messages`; mỗi câu trả lời cũ mang theo tối đa `PAGES_NAMED_BACK`
địa chỉ trang nó đã đọc, để câu hỏi tiếp theo không phải tìm lại trang vừa đọc.

### 3.4 Vòng của engine

`SynEngine::drive` lặp: kiểm ngân sách, chọn tool cho vòng này (§5.3), hỏi provider (stream qua `syn-stream-token`),
với mỗi lời gọi tool thì hỏi `gate::decide` (§6.2) rồi làm theo `How`, ghi bước vào run, lặp lại.

- **Ngân sách** (`run::Budget::from_settings`): số vòng `max_tool_iterations` (mặc định 12); số lời gọi bằng số vòng
  nhân `TOOL_CALLS_PER_ITERATION` (4); token `DEFAULT_TOKENS` (1,5 triệu, chặn run lỗi, không phải ngân sách cẩn
  thận); thời gian `DEFAULT_WALL_MS` (10 phút). `exceeded_by` trả tên trần chạm phải để báo đúng.
- **Song song có giới hạn.** `browse` và `delegate` liền nhau trong một vòng chạy cùng lúc, tối đa `TOGETHER` (4), kết
  quả trả về đúng thứ tự. An toàn vì mọi lời gọi trong một vòng được viết trước khi có kết quả nào. Cửa sổ trình duyệt
  được chia lượt. Tool đọc vault không gộp: chạy cục bộ, nhanh sẵn. Test `helpers_asked_for_together_work_together`.
- **Giữ trong cửa sổ** (`context`): đo bằng ký tự đổi ra token theo `calibration`; khi vượt `FILL` (70%) thì rút gọn
  kết quả tool cũ (giữ phần đầu `KEPT_HEAD_CHARS`, ghi cách lấy lại), vòng mới nhất không bị đụng; vẫn chưa đủ thì tóm
  tắt các lượt trước câu hỏi hiện tại bằng một lời gọi. System prompt không bao giờ bị đụng.
- **Phần cửa sổ cho một kết quả** (`room::scaled`): mỗi giới hạn cắt (trang, kết quả connector, kết quả tool) là một
  phần của cửa sổ run đang chạy, với các số cũ làm sàn.
- Ghi run từng bước (`save_run_best_effort`): trường hợp transcript cần nhất là khi tiến trình không chạy tới cuối.

Mỗi run sống trong `engine::LIVE_RUNS`; `list_runs` dùng nó để phân biệt run đang chạy với run bị bỏ lại khi app đóng
(ghi thành `RunState::Interrupted`).

### 3.5 Dừng, chạy tiếp, lái giữa chừng

`RunState` có chín giá trị (`run::RunState::ALL`, compiler từ chối khi thiếu): `Working`, `Done`, `Failed`, `Cancelled`,
`BudgetExhausted`, `AwaitingConsent`, `AwaitingChoice`, `AwaitingApproval`, `Interrupted`.

- **Dừng để hỏi.** Lời gọi cần hỏi kết thúc run ở trạng thái chờ, giữ `pending_call` và các lời gọi còn lại trong cùng
  vòng ở `pending_rest`. Trả lời thẻ (`syn_answer_consent`, `syn_answer_choice`, `syn_answer_writes`,
  `syn_answer_connector`) rồi màn hình gửi lại với `resume_run`. Run mới phát lại các vòng đã làm (`run::replay`, theo
  cả chuỗi `resumed_from`), chạy lời gọi đã duyệt như thể model vừa gọi (không tốn vòng model), rồi `pending_rest` đúng
  thứ tự. Mang theo: `plan_only`, plan, nhóm tool đã nạp, `destinations`, taint.
- **Làm tiếp** (`run::continuable`): run mới nhất của hội thoại chạm trần hoặc bị cắt khi app đóng, chưa ai chạy tiếp,
  và đã chạy trên chính máy này (`started_here`) thì màn hình hiện thanh "Làm tiếp"; bấm là gửi lại với `resume_run`,
  ngân sách mới. Việc dài chạy từng đoạn, người dùng chọn lúc tiếp. Không có hàng việc tự chạy tiếp khi mở lại app.
- **Lái giữa chừng.** Ô soạn không khoá khi Syn chạy. Gửi lúc đó là `syn_steer`: chữ vào hàng đợi của run đang chạy
  (`engine::steer`), được đưa cho model ở cuối vòng kế tiếp như một phần kết quả tool cuối, ghi vào `Run::steered` và
  vào hội thoại trước câu trả lời. Gửi quá trễ thì sự kiện `syn-steer-unread` trả chữ lại để màn hình gửi thành tin kế.
- **Chế độ Plan** (`plan_only`, nút "Lên kế hoạch trước"): đọc vẫn chạy, mọi thay đổi được mô tả thay vì làm; một kế
  hoạch chờ hiện với nút duyệt. `update_plan` là danh sách bước của run (`MAX_PLAN_STEPS` 12), hiện ở `RunProgress`.

### 3.6 Khi model trả lời xong

Trong engine, trước khi trả câu trả lời: URL không có trong thứ gì run đã đọc bị cảnh báo dưới câu trả lời
(`answer::warning`); số không có trong thứ gì đã đọc, đã tính, hay người dùng đã nói cũng vậy
(`answer::unbacked`, `figures_warning`); lời gọi thất bại được nêu "đừng coi là đã xong". Câu trả lời không được gửi lại
model để tự sửa, chỉ được dán cảnh báo.

Trong `settle`:

- **Trích dẫn.** Ngữ cảnh RAG đi tới model có số; câu trả lời trích `[n]` thì nguồn đó được đưa lên đầu và số được đánh
  lại (`answer::cited_first`, `renumbered`). Số không tồn tại thì cảnh báo (`citation_warning`).
- **Căn cứ** (`footing::of`): `Grounded` khi một tool chỉ đọc đã trả về hoặc con số do app đếm; `Inferred` khi chỉ có
  ngữ cảnh RAG; `Guessing` khi không có gì. Ghi vào run và vào tin nhắn, hiện bằng `FootingMark`.
- "Chỉ lần này" đã nói trong việc này hết hiệu lực (`consent::work_is_done`).

---

## 4. Provider và năng lực model

`provider::ChatProvider` là trait bốn lời gọi (`check_status`, `list_models`, hoàn tất một lần, stream). Mỗi provider
giữ kiểu dữ liệu wire của mình và đổi ở biên: tham số tool là object (Ollama) hay chuỗi JSON (OpenAI); kết quả tool
khớp theo vị trí hay theo `tool_call_id`; Gemini và Anthropic không có vai `tool` và có system prompt riêng; Gemini đòi
chữ ký của mỗi function call quay lại nguyên văn; Anthropic đòi khối thinking có chữ ký đi trước các lời gọi nó sinh ra.
Dùng chung: `retry` (thử lại lỗi tạm, không gửi lại một stream đã hiện chữ) và `capability`.

`models::syn::SynProvider`: `Ollama`, `OpenAiCompat`, `Gemini`, `Anthropic`. `key_slot()` là tên khoá trong keychain.

**Năng lực** (`provider::capability::of`): tra theo họ model (tiền tố sau khi bỏ trang trí như `models/`, `anthropic/`,
`:8b`) ra `Capability { context_window_tokens, tools, vision, reasoning, hosted, known, visuals }`. Không nhận ra thì
`known: false` và đoán thấp: 8.192 token trên máy (`UNKNOWN_LOCAL_WINDOW`), 32.768 khi hosted. `is_hosted`: OpenAI
trỏ về loopback là trên máy; địa chỉ LAN là máy của người khác. Cửa sổ quyết định ngân sách prompt, `num_ctx` gửi
Ollama, tool chỉ cho cửa sổ lớn (`tools::LARGE_WINDOW_ONLY`: `delegate`, `delegate_out`), và có được vẽ hình hay không.

**Chặn rò** (`provider::guarded`): mọi provider tạo qua `for_settings` đều bọc lớp này; mọi thứ gửi tới model (kể cả
Ollama, kể cả reflection) qua `safe::bridge::redact` trước: giá trị của Safe đang mở và hình dạng khoá đã biết bị thay
bằng dấu.

---

## 5. Tool

### 5.1 Định nghĩa và thực thi

`tools::get_tool_definitions` là danh sách tool có sẵn (khoảng 78 dòng chính sách). `tools::execute_tool` chạy tool
vault; nó tự kiểm lại taint, `rides_prompt` và khoá PIN mỗi khi người gọi là model (`ToolContext::model`), nên một
recipe gọi thẳng nó cũng không đi vòng được. Tool `engine: true` (async, dừng run, hay đổi chính run) do engine chạy:
`browse`, `update_plan`, `delegate`, `delegate_out`, `find_tools`, `propose_writes`, connector, `skill_draft`,
`routine_draft`, `show_visual`, `machine_*`, `run_utility`.

`registry::Registry::for_chat` là danh sách provider tool (vault và connector); `registry::reversal_of` cho câu hoàn
tác theo capability (`Reversal::Automatic`, `Manual`, `Irreversible`).

### 5.2 Một bảng chính sách

`policy::POLICIES`: mỗi tool có sẵn đúng một dòng `Policy`:

| Trường | Nghĩa |
| --- | --- |
| `name`, `group` (`Home`) | Tool thuộc nhóm nào |
| `power` (`Power`) | `Read`, `Write`, `Structural`, `Browse`, `DraftFromSpec`, `MachineFiles`, `Cell`, `Packages`, `Door`, `HelperOut`; đổi ra `consent::Capability` bằng `policy::capability` |
| `undo` | Câu hoàn tác riêng khi câu theo power không đúng |
| `outside_words` | Kết quả là lời người ngoài: đọc nó làm run bị taint |
| `after_reading` | `Allow`, `Stage` (giữ lại cho người duyệt, §6.5) hoặc `Refuse` khi run đã taint |
| `app`, `telegram`, `routine`, `at_the_computer` | Bề mặt nào được đưa (`policy::on`) |
| `helper` | Run phụ được dùng không |
| `lock` | App nào mà khoá PIN của nó che tool này (`locks`) |
| `engine` | Engine chạy thay vì `execute_tool` |

Hàm dựng (`Policy::read`, `write`, `structural`, `browse`) và bổ ngữ (`.outside()`, `.after_reading()`, `.staged()`,
`.telegram()`, `.routine()`, `.app_only()`, `.at_the_computer()`, `.no_helper()`, `.locked_with(app)`, `.undone_by(..)`,
`.engine()`, `.room()`) đọc từ trên xuống thành chính sách. Taint, surface, recipe, delegate, khoá app, toolset đều hỏi
ở đây. Test `every_tool_has_exactly_one_row`, `the_toolset_groups_by_the_row`, `the_rows_keep_the_rules` (helper chỉ
đọc; Telegram không duyệt web hay đổi cấu trúc; routine chỉ tạo mới).

Tool connector (`connector__<slug>__<op>`) không có dòng: power của chúng đến từ bản khai hoặc server lúc chạy
([`connectors.md`](connectors.md)); mọi câu hỏi ở đây trả lời chúng theo cách chặt nhất.

### 5.3 Nhóm tool

`toolset::Group`: `Core` luôn được gửi; các nhóm còn lại đến khi cần: `Finance`, `Feeds`, `Files`, `Boards`, `Timeline`,
`History`, `Structure`, `Past`, `Safe`, `Tables`, `Compute`, `Writes`, `Authoring`, `Jobs`, `Visuals`, `Utilities`,
`Machine` và `Room` (chỉ macOS), `Connector(slug)`.

Model chọn: `find_tools` nằm trong core, mô tả của nó liệt kê mọi nhóm kèm công dụng (`toolset::description`), nên model
thấy cả thực đơn mỗi lượt. Rust chỉ đọc từ câu hỏi một thứ: tên một server đã nối (`named_in`). Model gọi một tool theo
tên mà chưa được gửi thì tool vẫn chạy và kéo nhóm của nó vào. Nhóm đã nạp ở lại suốt run. `Compute` đến khi một kết quả
mang handle bảng; `Writes` đến cùng tool connector biết gửi.

---

## 6. Mô hình an toàn

Ba thứ vô hại khi đứng riêng và nguy hiểm khi gộp: dữ liệu riêng, nội dung người lạ viết, và cách hành động. Ranh giới
quanh trang (`web::wrap`, có nonce) xin model đừng tin; phần dưới đây không cần model đồng ý.

### 6.1 Taint

`taint` là danh sách **cho phép**: sau khi run đọc lời người ngoài, chỉ còn đọc và tạo mới (theo cột `after_reading`),
cho đến hết run. Danh sách cấm thất bại theo hướng mở (tool thêm sau mặc định được phép), nên không dùng.

Cái gì làm run bị taint: tool `outside_words` (feed, `search_files`, `read_file_text`, `read_spreadsheet`, `machine_find`,
`browse`, connector), RAG đưa đoạn feed hay chữ trong file vào prompt (`retrieved_untrusted`), tin Telegram được forward,
một phòng đã đánh dấu (§11.3), kết luận của run phụ. `Run::untrusted_before` giữ việc một lượt trước trong hội thoại
đã đọc lời người ngoài.

- **Nguồn gốc** (`taint::Origin`, `Run::read_from`): khi mọi thứ đọc được đến từ một connector, đọc lại chính connector
  đó vẫn được, với giá trị chỉ là lời người dùng hoặc câu trả lời trước của connector (`only_echoes`).
- **Note mang dấu.** Note và bảng do một run đã taint tạo ra mang `written_after_reading: [nguồn]` (`taint::note_stamp`);
  đọc lại nó bằng `get_node`, liệt kê bằng `query_nodes`/`get_linked_nodes`/`recall`/`look_back`/`timeline`, hay qua RAG
  thì taint lại đúng nguồn đó. Note cắt từ web (`source`, `source_url`, `clipped_from` là http(s)) là lời của trang đó
  (`taint::from_outside`); `url` không tính.
- **Kiểu dành riêng** (`taint::reserved_type`): `create_node` không tạo được kiểu `syn_*` hay kiểu nội bộ dù run có taint
  hay không.
- **Đích của `browse`** (`taint::Destinations`): sau khi đọc, `browse` chỉ được tới link đã thấy trong thứ đã đọc, host
  người dùng nêu tên (mọi path nhưng không query và path không chứa địa chỉ khác, `carries_no_query`: form và trang
  chuyển hướng trên một site tin được vẫn chuyển tiếp được query; địa chỉ người dùng viết nguyên văn thì mở đúng như
  viết), hoặc địa chỉ không có chỗ chứa dữ liệu (`browse_carries_nothing`: tìm kiếm, số thứ tự link, trang
  chủ, path ngắn hơn `AUTHORED_PATH_MIN`; nhãn tên miền con tính vào chỗ chứa, `registrable`). Chuỗi do model viết vào
  tham số tool không bao giờ thành "đã thấy". Đầu ra của phòng không bao giờ vào `note_seen_in`.

### 6.2 Gate

`gate::decide(tool, args, capability, &View) -> Decided { gate, audit }` là hàm thuần: không đĩa, không đồng hồ, không
mạng; sổ quyền, giờ và trạng thái run được truyền vào. `Gate` là `Refuse`, `Choose`, `Ask` hoặc `Go(How)`. Thứ tự
(chú thích trong mã đánh số 0, 1, 1½, 2, 2½, 3, 4, 5; ở đây đánh lại liền nhau):

0. Helper được gửi ra ngoài (`sent_out`): chỉ web và phòng của nó, không hỏi ai. `delegate_out` chỉ được gọi từ run chưa
   đọc gì của người ngoài, cả các lượt trước (A12).
1. **Taint**: tool connector bị từ chối sau khi đọc (trừ ngoại lệ ở §6.1 và connector người dùng vừa duyệt trong việc
   này, `approved_in_work`); lần gửi đã duyệt theo kế hoạch thì đi; thao tác không hoàn tác được chỉ qua kế hoạch; gửi
   sau khi đọc cần kế hoạch; thay đổi thứ đi vào mọi prompt luôn bị giữ (§6.5); thay đổi sau khi đọc bị giữ hoặc từ chối
   theo cột `after_reading`.
2. Helper chỉ đọc (`delegate::may_use`).
3. **Surface** (`policy::on`). Cửa thư mục mới chỉ chọn được trong hộp thoại trên máy.
4. **Plan**: đọc vẫn chạy, phòng vẫn chạy (nó chỉ đổi chính nó), còn lại thì mô tả.
5. **Cái nào** (`ambiguity::should_ask`): lời gọi đổi hay xoá một note khi `query_nodes` gần nhất trả nhiều ứng viên
   ngang nhau thì dừng hỏi "cái nào" bằng `ChoiceCard`.
6. **Consent** (§6.3), kể cả các luật: gửi đã "luôn cho phép" chỉ còn tính khi mọi tham số là công tắc hay danh sách cố
   định (`declared::write_may_be_remembered`) và hội thoại chưa đọc lời người ngoài; gói và cửa thư mục hỏi từng lần;
   `Capability::Execute` chỉ qua bằng một lời đồng ý cho đúng một lần chạy (`consent::grant_one_run`); `browse` không
   mang được gì thì không hỏi.
7. **Cách chạy** (`How`): `Describe` (plan), `Browse`, `Plan`, `Delegate`, `DelegateOut`, `FindTools`, `Connector`,
   `ProposeWrites`, `DraftConnector`, `ProposeConnector`, `TryConnector`, `OverSkillBudget` (thân kỹ năng thứ ba trong
   run, `skill::BODIES_PER_RUN` = 2), `DraftSkill`, `DraftRoutine`, `Stage`, `ShowVisual`, `Cell`, `Utility`, `Execute`
   (registry chạy).

### 6.3 Quyền

`consent::Capability`: `VaultRead`, `VaultWrite`, `VaultStructural` (không bao giờ hỏi; structural tự báo số lượng trước
khi `confirm_nodes`); `NetRead { domain }`; `Browse` (một câu hỏi "Syn dùng trình duyệt được không", vì host chưa biết lúc
hỏi); `NetWrite { domain, tool }`; `Spend`; `Execute`; `Cell`; `Packages`; `Door`; `HelperOut`; `MachineFiles`;
`UseSecret { item, destination, tool, item_id }`.

`consent::Answer`: `Once`, `Always` (hết hạn sau `ALWAYS_LASTS_DAYS` = 90 ngày; `UseSecret` 30), `Never` (không hết
hạn), `NotNow` (từ chối đúng lời gọi đó cho hết việc), `Session` (đúng lời gọi đó tới khi đóng app). `Once`, `NotNow`,
`Session` chỉ giữ trong bộ nhớ. `Always` và `Never` ghi thành `Grant { scope, about, answer, granted_at, expires_at }`
trong mục `consent` của `approvals.json`. Từ chối về chính mình (`Syn/declined.json`, đề xuất memory bị từ chối) thì
đồng bộ; cho phép thì không: cho phép trên laptop không phải cho phép trên điện thoại.

### 6.4 Sổ duyệt theo thiết bị

`approvals.rs`: một file `.synabit/approvals.json`, không đồng bộ (sync bỏ qua mọi tên bắt đầu bằng dấu chấm), một khoá
cho mọi lần ghi, ghi nguyên tử cả file, đọc không được thì coi như chưa đồng ý gì. Mục (`approvals::Section`):

| Mục | Giữ | Module |
| --- | --- | --- |
| `consent` | `Ledger { grants }` | `consent` |
| `servers` | server MCP tin được, theo fingerprint | `connector::config` |
| `read_only` | tool nào của server được tin là chỉ đọc (`ReadOnlyPin`) | `connector::config` |
| `instances` | connector khai báo đã duyệt (`Instance`) | `connector::instance` |
| `routines` | routine được chạy trên máy này, theo fingerprint | `routine` |
| `skills` | kỹ năng được vào prompt trên máy này, theo sha256 nội dung | `skill` |
| `provider` | `SendsTo { provider, openai_base_url, ollama_url }` | `settings` |
| `doors` | thư mục mở cho phòng (`Door`) | `machine::doors` |

Mục chưa có thì đọc từ file cũ, ghi vào đây, file cũ cất vào `.synabit/migrated/`. Luật một câu: thứ chạy khi không ai
nhìn, hoặc mở đường ra khỏi vault, hoặc đi vào mọi prompt, phải duyệt trên từng máy.

**Trạng thái an ninh của run** (`run::Guarded { approved, read_untrusted, read_from }` trong `.synabit/runs/<id>.json`):
file run nằm trong `Syn/runs/` và đồng bộ, nên `run::guard` chỉ tin lần gửi đã duyệt khi bản ở máy này cũng có, và taint
ở một trong hai bản là có. Run không có bản ở máy này đọc như đã taint và `started_here = false`. Mọi chỗ đọc file run rồi
ghi lại đều qua `guard` trước (cả `list_runs` khi đánh dấu run bỏ dở là `Interrupted`), vì `save_run` ghi bản giữ từ run
nó được đưa. `prune_runs` xoá bản giữ cùng run.

### 6.5 Thay đổi bị giữ

`changes.rs`. Sau khi đọc lời người ngoài, tool có cột `Stage` (`update_node`, `trash_node`, `remember`, `restore_node`,
`restore_version`, `edit_board`, `draw_freely`, `table_rows`, `create/update/delete_transaction`) không bị từ chối mà bị
giữ: run chạy tiếp, model được báo rõ là chưa làm. Hết run, sự kiện `syn-changes-needed` mở `HeldChangesCard`: mỗi thay
đổi bằng lời của Rust (tiêu đề thật, trường và thân trước/sau) và những gì run đã đọc. Duyệt (`syn_answer_changes`) áp
từng thay đổi qua `execute_tool` với khoá PIN, theo hash của lời gọi, và chỉ khi note chưa đổi từ lúc giữ. Chỉ ở bề mặt
có người trả lời (`Surface::someone_answers`: app, và Telegram với thẻ có nút, [`telegram.md`](telegram.md)), chỉ run
người dùng hỏi (không helper), không ở plan; routine từ chối. Recipe và đổi cấu trúc vẫn bị từ chối.

**Thứ đi vào mọi prompt** (`tools::rides_prompt`): `update_node`, `trash_node`, `restore_*` chạm `SYN.md`, một
`syn_memory` hay một `syn_skill` thì luôn bị giữ, kể cả run sạch, ở cùng các bề mặt đó; routine và helper từ chối.
`remember` thuộc nhóm này khi nó ghi một chỉ dẫn thường trực (`kind: instruction`, được làm theo ở mọi câu hỏi sau, cả
Telegram và routine) hoặc thay một memory (`supersedes`, bỏ cái cũ vào Trash); thẻ ghi rõ `kind` và tiêu đề memory bị
thay. Memory thường trong run sạch vẫn ghi thẳng (§7.3). Bản vá của model không bật
được kỹ năng chưa duyệt (`tools::skill_patch_problem`).

### 6.6 Gửi theo kế hoạch

`writes.rs`, tool `propose_writes`: Syn liệt kê mọi lần gửi tới connector, từng request đúng như sẽ đi; Rust dàn ra một
`WritePlanCard`, gắn cờ cái sai thấy được; người dùng duyệt từng cái. Mỗi request được băm; chỉ lời gọi khớp hash đã
duyệt mới đi, kể cả sau khi đọc. Tham số `recipient`/`destination`/`amount` phải mang giá trị người dùng đã nói;
`{{result:r3}}` do Rust điền từ bảng lúc gửi. Chi tiết ở [`connectors.md`](connectors.md).

### 6.7 Khoá app, chế độ gia đình, Safe

- **Khoá PIN** (`locks.rs`): khi model là người gọi, note được bảo vệ (theo path, stable id, block) và mọi node thuộc app
  được bảo vệ đều như không tồn tại trong danh sách và tìm kiếm, kể cả tiêu đề; đọc hay ghi thẳng bị từ chối. Tool của
  app đó (`Policy::lock`) bị che. RAG, khối timeline, phép đếm tức thì cũng bỏ qua chúng. "Đã mở khoá trong phiên" không
  tính với Syn: backend không biết.
- **Chế độ gia đình** (`family_safe.rs`): câu cố định trong binary, nối sau `SYN.md`; file không xoá được nó. Giá trị
  thật nằm trong keychain (`AppSecrets.family_safe`), cờ trong vault chỉ là dự phòng.
- **Safe**: model chỉ thấy `{{safe:x}}`; Rust điền vào bản sao tham số ngay trước khi gửi, theo `UseSecret` từng cặp mục
  và đích. Xem [`../features/safe.md`](../features/safe.md).

### 6.8 Nhật ký

`audit.rs`: `.synabit/audit.json`, mới nhất trước, tối đa `KEEP_ENTRIES` (2.000), `detail` cắt ở 300 ký tự. Ghi mọi
quyết định với capability chạm ra ngoài vault (hỏi, cho, từ chối) kèm `Entry { at, run_id, tool, about, outcome,
reversal, surface, detail }`. Đọc và ghi vault không ghi vào đây. Proxy của phòng có nhật ký riêng (§11.4).

---

## 7. Trí nhớ và `SYN.md`

### 7.1 `SYN.md`

`instructions.rs`: `{vault}/SYN.md`, đọc thẳng từ đĩa (không qua index, để "tạo file và gõ" là đủ), bỏ frontmatter (sync
ghi `node_id` vào đó), tối đa `BUDGET_CHARS` (4.000). Màn hình "Cách làm việc" (`InstructionsPanel`) dùng
`syn_get_instructions`/`syn_save_instructions`; `TEMPLATE` là mẫu bắt đầu. `custom_system_prompt` và `personality` cũ
trong settings được chuyển một lần vào file (`instructions::migrate`). Model sửa `SYN.md` thì luôn bị giữ (§6.5).

### 7.2 Memory là node

`memory.rs`: kiểu `syn_memory`, thư mục `SynMemory/` (ở gốc vault, không dưới `Syn/`, vì `Syn/` không được index).
Frontmatter: `kind` (mặc định fact; `SUGGESTED_KINDS`), `subject`, `confidence`, `source_run`, `source_nodes`,
`first_seen`, `last_confirmed`, `review_after` (ngày hoặc `never`), `pinned`, `supersedes`. Memory là file người dùng
đọc, cãi và xoá được bằng công cụ họ đã có; không embedding, recall chạy trên FTS5.

- **Mọi memory vào mọi prompt** (`memory_block`, `MEMORY_BUDGET_CHARS` = 3.200); `pinned` quyết định cái gì sống sót khi
  hết ngân sách. Test `every_memory_rides_in_every_prompt_and_pinned_ones_are_cut_last`. `recall` (nhóm `Past`, tối đa
  `RECALL_LIMIT` = 6) là đường tràn.
- Memory bị một memory khác `supersedes` thì ẩn. `memory::conflicting` phát hiện trùng `kind` + `subject` lúc ghi.
- `memory_reflection` tắt không làm mất memory trong prompt: RAG tắt cũng vậy.

### 7.3 Ba đường ghi

1. **Người dùng bảo nhớ** → `remember` ghi ngay, trừ chỉ dẫn thường trực và memory thay memory cũ, hai thứ này qua thẻ
   (§6.5). Ghim khi model truyền `pinned` hoặc khi mục tiêu run là một lời bảo nhớ
   (`memory::asked_to_remember`).
2. **Syn suy ra** → `reflect::reflect` chạy nền sau mỗi run `Done` (một completion không tool, tối đa
   `MAX_PER_EXCHANGE` = 2 đề xuất), vào hàng chờ `Syn/proposals.json` (`proposal::Proposal`, tối đa `KEEP_PROPOSALS`
   40, bia mộ `removed_at` giữ 60 ngày). Duyệt bằng `syn_accept_proposal`, bỏ bằng `syn_dismiss_proposal` (vào
   `Syn/declined.json`). Mỗi kết quả phản tư, kể cả rỗng, ghi một dòng log.
3. **Người dùng sửa Syn** → `correction::looks_like_one` (dấu hiệu mở đầu câu, chỉ khi trợ lý đã trả lời trước đó) bật
   thì đề xuất mang `from_correction` và prompt phản tư chuyển từ "nếu có" sang "người dùng vừa sửa".

Công tắc `memory_reflection` tắt cả phản tư lẫn học kỹ năng (§9.4).

---

## 8. RAG

`rag::retrieve_context(db, question, history, &RagConfig)`: rút từ khoá (bỏ `STOP_WORDS`) → FTS5 trên node
(`match_any`, cùng cách `query_nodes` tìm) → bài feed (`include_feeds`) → node tài chính (`include_finance`) → mở rộng đồ
thị (`graph_expansion_depth`) → khử trùng, xếp hạng (từ quá phổ biến, `TOO_COMMON_SHARE`, bị hạ) → cắt theo đoạn
(`PASSAGE_CHARS` 1.200; note ngắn hơn `WHOLE_NOTE_CHARS` đi nguyên) → `format_context` đánh số `[n]` →
`RetrievalResult { context_chunks, sources }`. Ngân sách là `max_context_chars` (mặc định 12.000).

Note bị khoá PIN bị bỏ; đoạn feed hay chữ trích từ file làm run bị taint; note mang `written_after_reading` taint lại
đúng nguồn. Probe `#[ignore]` trong `rag.rs` (ví dụ `a_question_about_something_absent`) ghi các luật chưa giữ được và
vì sao không chỉnh trên năm câu hỏi của một vault mẫu.

---

## 9. Kỹ năng, recipe, routine và việc Syn tự dựng

### 9.1 Kỹ năng

`skill.rs`: kiểu `syn_skill`, thư mục `SynSkills/`. Frontmatter: `name`, `description`, `when_to_use`, `tier`
(`prose`, `recipe`, `code`; lạ thì đọc là prose), `tools`, `version`, `author` (`user` | `syn`), `enabled` (vắng là tắt),
`source_run`, `trial_at`, `approved_at`, `pending_revision`, `revision_because`, `proposed_in`, `read_before`.

- Chỉ mục trong prompt (`INDEX_BUDGET_CHARS` 4.200), `load_skill` lấy thân (tối đa `BODIES_PER_RUN` = 2 mỗi run).
- Harness tự chọn một kỹ năng hợp câu hỏi và đặt thân vào prompt (`chosen_for`: khớp từ với `MATCH_THRESHOLD` và
  `MATCH_MARGIN`, thân tối đa `CHOSEN_BODY_CHARS`).
- **Duyệt theo máy** (`skill::all_here`, `approve_here`, mục `skills` của `approvals.json`): một kỹ năng chỉ vào prompt
  trên máy đã cho phép đúng nội dung đó. Kỹ năng đổi ở máy khác hiện "Dùng trên máy này". Đếm lần dùng: `skill::usage`.

### 9.2 Recipe

`recipe.rs`: khối ` ```recipe ` YAML trong thân kỹ năng: `params` và `steps` (danh sách lời gọi cố định, một kiểu điều
kiện bỏ qua một bước). Rust chạy qua `run_recipe` (`execute_tool`), không tốn vòng model. Không vòng lặp, không nhảy, độ
dài biết trước khi chạy. `recipe::problems` từ chối bước đổi cấu trúc, bước gọi tool engine chạy, và phòng. Dòng chính
sách của `run_recipe` là `Write`, không được sau khi đọc.

### 9.3 Bảng và tính toán

- `resultset.rs`: bảng lớn không vào prompt; Rust lưu vào `state.result_sets`/`state.result_rows` (theo hội thoại,
  `DEFAULT_TTL_HOURS` 24, tối đa `MAX_ROWS` 100.000), model nhận cột, kiểu, số dòng, vài dòng mẫu và handle `r1`, `r2`.
- `crunch`: pipeline của ngữ pháp truy vấn ([`../query-grammar.md`](../query-grammar.md)) trên một handle: `where`,
  `stats … by`, `sort`, `head`, `top`, `eval`, các phép tổng. Model không cộng; nó xin một phép tổng.
- `compute` (`script.rs`): Rhai, không file, không mạng, không `eval`, không module; vào là `tables.<handle>` và `data`,
  ra là giá trị cuối (danh sách bản ghi thành bảng có handle). Giới hạn 5 triệu phép, chuỗi 4 MB, mảng 200k, map 50k,
  32 tầng gọi; Rhai chặn trước khi cấp phát. `num()` đọc số như người viết. Dòng chính sách như một lần đọc.
- `HowWorkedOut` hiện cách một con số được tính từ log tool.

### 9.4 Syn tự dựng

| Thứ | Syn soạn khi được bảo | Syn tự nhận ra | Bật bằng |
| --- | --- | --- | --- |
| Kỹ năng | `skill_draft` (`drafting.rs`): bước bằng lời và tuỳ chọn `recipe`, lưu `enabled: false`, `author: syn`, `proposed_in` | xem dưới | `SkillProposalCard` (`syn-skills-proposed`, `syn_answer_skill_proposal`): Giữ ghi `approved_at` và duyệt trên máy này; Không giữ bỏ vào thùng rác |
| Routine | `routine_draft` (`routine::draft`): tên, `ask`, `at` + `days` hoặc `on_new`, `to_phone`; lưu tắt, chưa duyệt trên máy nào | không | `RoutineProposalCard` (`syn-routines-proposed`, `syn_answer_routine_proposal`): bật, duyệt trên máy này, không chạy bù slot đã qua |
| Connector | `connector_find` → `connector_draft` → `connector_try` → `connector_connect` | không | thẻ connect ([`connectors.md`](connectors.md)) |
| Memory | `remember` | phản tư (§7.3) | hàng chờ đề xuất |

Viết sau khi đọc được (bản nháp trơ), nhưng thẻ nêu những gì đã đọc (`read_before`). Thẻ đọc lại từ file đã viết, không
từ lời model.

**Học kỹ năng** (`commands::syn::learn_a_skill`, chạy nền sau run, tối đa một đề nghị mỗi run, theo thứ tự chắc nhất
trước):

1. cùng chuỗi ≥ `MIN_CHAIN` (3) lời gọi thành công lặp hai lần trong run (`skill::repeated_chain`);
2. cùng chuỗi xuất hiện trong ít nhất `ACROSS_RUNS` (3) lần tính cả run này, trên ít nhất `ACROSS_DAYS` (2) ngày khác
   nhau (`skill::chain_across_runs`); chỉ run cấp cao nhất, đã xong, từ app hoặc Telegram, không theo kỹ năng, bỏ chuỗi
   chỉ gồm bước dò vault (`LOOKING_AROUND`);
3. run không theo kỹ năng, ≥ `HARD_WON_CALLS` (6) lời gọi thành công, có một tool lỗi rồi sau đó thành công
   (`skill::hard_won`); model được hỏi có đáng viết không, `null` là câu trả lời bình thường.

Có hai lượt thì rút được recipe (`drafting::recipe_from_passes`: giống thì giữ, khác thì thành tham số; giá trị được chọn
từ kết quả của bước trước hay chuỗi có tool engine chạy thì giữ dạng lời). Phanh: hàng chờ tối đa `MAX_WAITING` (2) kỹ
năng Syn soạn chưa ai trả lời; chuỗi đã đề nghị ghi vào `Syn/skill-chains.json` và không đề nghị lại
(`already_covered`). Probe `what_syn_would_have_offered` (`#[ignore]`) chạy trên vault thật để xem nó sẽ đề nghị gì.

**Sửa kỹ năng**: run theo một kỹ năng (tự `load_skill` hoặc `skill_injected`) mà có lời gọi lỗi hay chạm trần
(`skill_that_struggled`), hoặc lượt sau người dùng sửa câu trả lời, thì `reflect::suggest_revision` soạn bản sửa vào
`pending_revision`. Mỗi kỹ năng tối đa một bản sửa đang chờ.

### 9.5 Routine

`routine.rs`: `Syn/routines.json` (`Book { routines, last_slot, removed }`, gộp theo từng mục khi đồng bộ).
`Routine { id, name, ask, schedule { at, weekdays }, enabled, to_phone, conversation_id, updated_at, on_new, author,
proposed_in, read_before }`. Tối đa `MOST_ROUTINES` (20).

- Chạy trên máy tính: `chat_engine` thức mỗi 60 giây, `start_due_routines` chạy routine đến giờ **đã duyệt trên máy này**
  (`routine::due_here`, theo fingerprint `ask` + lịch + `to_phone` + `on_new`), bỏ slot đã qua quá `CATCH_UP_HOURS` (12).
  `last_slot` ghi trước khi chạy. `claim_routine` chặn chạy chồng.
- `on_new`: `connector::mirror::tick` trả về connector vừa có mục mới; `start_triggered_routines` chạy routine chờ nó,
  câu hỏi kèm "[N new item(s) just came in from …]".
- Surface `Routine`: đọc, tạo mới; đọc connector khi người dùng đã "luôn cho phép"; gửi thì không. Phòng được dùng khi đã
  "luôn" (§11).
- Kết quả vào hội thoại của routine, "Việc của Syn", thông báo app và hệ điều hành, và Telegram nếu `to_phone`.

---

## 10. Việc dài

### 10.1 Thread

`thread.rs`: kiểu `syn_thread`, thư mục `SynThreads/`, frontmatter `state` (`mine`, `yours`, `world`, `resting`,
`closed`) và `waiting_for`. Thread là việc của người dùng nên là kiểu thường: hiện trong Things, Nexus, `query_nodes`.
Không có tool riêng: tool node chung đọc và ghi nó. Câu hỏi từ trong thread (`Focus::thread`) mang khối thread vào prompt
(`THREAD_BUDGET_CHARS` 3.000). Màn hình `ThreadPanel.vue`, lệnh `syn_list_threads`, `syn_open_thread`,
`syn_move_thread`; `thread::Usage` đếm run có thread có ghi lại gì không.

### 10.2 Notice

`notice.rs`: số học trên dữ liệu có sẵn, không model: thread `world` không động đậy quá `STUCK_AFTER_DAYS` (21), hai
memory mâu thuẫn, kỹ năng hỏng nhiều lần (từ `MIN_SKILL_USES` lần dùng). `notice::sweep` từ vòng `chat_engine`, tối đa
`MOST_AT_ONCE` (3) mỗi lần, mỗi điều nói một lần trong `SAID_FOR_DAYS` (30). Nhận ra không phải làm: notice chỉ là một
câu, đi vào `Messages/` như thông báo; bấm thì mở trang Syn đúng mục.

### 10.3 Run phụ

`delegate.rs`:

- `delegate`: run riêng, lịch sử riêng, chỉ đọc (vault, feed, web), không hỏi ai, không giao tiếp, trả về kết luận
  (`FINDINGS_CHARS` 6.000). Trần `ROUNDS` 6, `TOOL_CALLS` 24, `TOKENS` 300.000 (không quá phần còn lại của cha),
  `WALL_MS` 5 phút. Cha bị taint bởi những gì con đọc; con dùng `Destinations` của cha với danh sách host người dùng nêu
  rỗng, cha nhận tập URL con đã thấy chứ không nhận văn xuôi. Dừng cha thì dừng con. Một tầng.
- `delegate_out`: helper có shell và Internet trong phòng ngoài (§11.5), biết đúng `goal` người dùng thấy trên thẻ;
  `OUT_TOOLS` là `browse` và `machine_run/read/write/edit/keep` (keep đưa file lên phòng kín của run gọi). Trần
  `OUT_ROUNDS` 10, `OUT_TOOL_CALLS` 40, `OUT_WALL_MS` 10 phút. `Capability::HelperOut`, hỏi một lần.

Cả hai chỉ đưa ra khi cửa sổ model đủ lớn (`tools::offered_at`).

### 10.4 Số liệu

`stats.rs` (`syn_stats`, tab "Số liệu" `SynStats.vue`): hàm thuần trên các run trên đĩa: số run, phân bố vòng, trần chạm,
lần gọi `load_skill`/`run_recipe`/`remember`/`recall`, memory trong prompt, token. Run phụ không cộng vào tổng.
`syn_footing_tally`, `syn_thread_usage`, `syn_skill_usage` là các con số riêng.

---

## 11. Phòng trên máy

Chỉ macOS 14 trở lên (macOS 13 không biết luật `file-lock`, profile không biên dịch, tự kiểm báo hỏng). Thiết kế và kế
hoạch: `docs/syn-at-the-machine-2026-11-01.md`, `docs/syn-at-the-machine-plan-2026-11-01.md`. Android và Windows không
có phòng.

### 11.1 Phòng kín

`syn/machine/`: lệnh thật chạy trong một profile Seatbelt bắt đầu từ `(deny default)`: không mạng, không file ngoài thư
mục của phòng, không tiến trình khác, không dịch vụ hệ thống. Thứ giữ bí mật là kernel, không phải danh sách lệnh.

| Module | Làm gì |
| --- | --- |
| `profile` | Viết luật thành tham số cho `sandbox-exec`; văn bản profile không bao giờ chứa đường dẫn (mọi path qua `-D`) |
| `cell` | Chạy một lệnh: môi trường trắng, stdout/stderr đọc qua pipe |
| `watch` | Tìm tiến trình phòng để lại bằng `sandbox_check` (dựng lại thư mục trước, so với mồi ngoài phòng) |
| `selftest` | Tấn công phòng thật trên máy này; một phép chặn chỉ tính khi có lệnh chạy được và một đối chứng gần nó thành công |
| `rooms` | Lối vào duy nhất: chỉ trao phòng khi tự kiểm đã qua với đúng phiên bản app và bản build macOS (ghi trong `machine/sealed`); hỏng thì không ghi, đo lại lần sau; dừng mọi phòng từ thư mục trên đĩa |
| `inside` | App đọc/ghi file trong phòng theo descriptor, không đi theo link |
| `export` | Lối duy nhất cho file ra: phòng bị đóng băng (`Frozen`), đi từng descriptor, chỉ file thường, chỉ byte |
| `sanitize` | Tên và chữ của phòng hiện cho người: ký tự vô hình được viết ra, không bị xoá |
| `tool` | Lối vào của model (§11.3) |
| `jobs` | Lệnh sống lâu hơn lời gọi (§11.6) |
| `env` | Môi trường Python và gói (§11.4) |
| `doors`, `fd`, `rehearse`, `apply` | Cửa thư mục, diễn tập, áp dụng (§11.7) |
| `outside`, `proxy` | Phòng ngoài cho helper (§11.5) |
| `find`, `status`, `show` | Nhìn máy, không chạy lệnh của model (§11.8) |

Mỗi hội thoại một phòng (`cells/<room>/room/{work,tmp}` trong `APPDATA/machine/`). Bất biến được viết thành test (mã
I1–I8, A1–A35 trong tài liệu thiết kế): model cầm dữ liệu riêng không bao giờ cầm tiến trình có mạng (I1); phòng không bao
giờ thấy vault, `.synabit/`, `SYN.md`, thư mục `Syn*`, app data (I4); đóng khi lỗi, không lùi thành chạy trần (I6); phòng
có mạng và phòng có dữ liệu riêng không cùng chạy: mở cổng proxy là đóng băng mọi phòng kín (I8).

### 11.2 Bật

`Capability::Cell`: hỏi như trình duyệt, "luôn" thì nhớ 90 ngày, `Never` tắt. Phòng chưa qua tự kiểm thì tool trả lời
"phòng hỏng tự kiểm nên tắt" và model được dặn không tìm đường khác. Màn hình "Máy" (`SynMachine.vue` trong
`SynSettings`, lệnh `syn_machine_status`, `syn_machine_check`) hiện trạng thái niêm phong, job, cửa, danh sách hoàn tác.
Khi app khởi động, `commands::machine::setup` dọn những gì một lần crash để lại, không chạy tấn công.

### 11.3 Tool của phòng

Nhóm `Room` (`tools::ROOM_*`):

| Tool | Làm gì | Chính sách |
| --- | --- | --- |
| `machine_run` | Một lệnh, chờ xong | `.room()`: `Cell`, được sau khi đọc, app + Telegram + routine (đã "luôn"), không helper, engine |
| `machine_read`, `machine_write`, `machine_edit` | File trong phòng | như trên |
| `machine_take` | Đưa một mục vault vào phòng, qua `execute_tool` (khoá PIN, dấu note vẫn áp dụng) | như trên |
| `machine_keep` | File từ phòng thành file mới hoặc note mới trong vault (`create_node`, không ghi đè, không vào thư mục `Syn*`) | `Write`, được sau khi đọc, routine được, khoá theo app Files |
| `machine_start`, `machine_poll`, `machine_stop` | Job (§11.6) | `.room()` |
| `machine_env` | Cài gói (§11.4) | `Packages`, chỉ ở máy, không sau khi đọc, hỏi mỗi lần |
| `machine_door` | Mở hoặc dùng cửa thư mục | `Door` khi mở cửa mới (hộp thoại hệ thống), `Cell` khi dùng cửa đã mở |
| `machine_rehearse`, `machine_propose` | Diễn tập trên bản sao | chỉ ở máy |
| `delegate_out` | Helper ra ngoài | `HelperOut`, không sau khi đọc |

Taint qua phòng là một sự thật mỗi phòng, giữ ngoài phòng (`Rooms::mark_outside`, file rỗng `machine/outside/<room>`):
bất cứ thứ gì đưa vào phòng khi run đã đọc lời người ngoài, mọi file lấy từ vault, mọi cửa thư mục gắn vào đều đánh dấu
phòng; mọi thứ phòng đã đánh dấu nói ra taint run nghe nó, run này và mọi run sau trong hội thoại.

### 11.4 Môi trường và gói

`env.rs`: phòng kín không cài được gì (không mạng). Gói được cài trong một phòng chỉ tới được registry, không có model:
Rust chạy `uv` (phiên bản và hash ghi trong mã, tải về `bootstrap/uv-<ver>/`) với tham số Rust viết; danh sách gói
(`packages.rs` giữ đúng dạng tên + extras + phiên bản, từ chối URL, path, `--index-url`, `-e`) ở trên thẻ người duyệt,
được giải thành lockfile có hash từng file. Kết quả chép vào `machine/tools/<id>/` (id theo phiên bản Python, lockfile,
kiến trúc), chỉ đọc. Phòng mạng mở cổng qua `proxy.rs`: cổng localhost do Rust trả lời, chỉ `CONNECT host:443`, Rust tự
phân giải tên, từ chối địa chỉ trong mạng của người dùng; mỗi request ghi vào `machine/audit.jsonl`
(`Went { at, room, host, port, refused, sent, received }`).

### 11.5 Phòng ngoài

`outside.rs`: phòng của helper `delegate_out`: mạng qua proxy tới mọi host công khai, không có gì của người dùng. Thư mục
dưới `$DARWIN_USER_TEMP_DIR/synabit-outside/<id>/` (path không chứa tên người); `Sight::Bare` chặn tên máy, `logname`,
dịch vụ thư mục. `curl` hệ thống không chạy được; có `uv` và Python với chứng chỉ chép vào. Phòng sống trong một cửa sổ
`Rooms::with_outside`, không phòng kín nào chạy cùng. File đi lên một đường: `hand_up` vào phòng kín của run gọi, phòng
đó bị đánh dấu.

### 11.6 Job

`jobs.rs`: `machine_start` khởi động rồi trả về; job sống quá lời gọi và run; `machine_poll` đọc tiến độ (có thể chờ).
Trong phòng có job thì không lệnh nào khác chạy. Phòng mạng mở thì job bị kernel dừng tạm rồi chạy tiếp. Đuôi output giữ
ngoài phòng và là lời người ngoài như output thường. Xong mà không ai chờ: tin trong hội thoại và thông báo hệ thống, chữ
do Rust viết (`Rooms::on_job_end`). Dừng: `machine_stop`, nút Dừng của run, màn "Máy" (`syn_machine_stop_job`,
`syn_machine_stop_all`), khay (`stop_all_from_tray`), thoát app (`stop_all_on_exit`). Job chỉ giữ trong bộ nhớ
(`KEPT_ENDED` 16, `MOST_AT_ONCE` 3). Routine chạy job ở mức ưu tiên nền.

### 11.7 Cửa thư mục, diễn tập, áp dụng

- **Cửa** (`doors.rs`): thư mục người dùng chọn trong hộp thoại hệ thống (`syn_pick_door`, `syn_add_door`); phòng đọc,
  không bao giờ ghi. Mỗi cửa là một `Door { id, name, path, opened, away, hidden }` trong `approvals.json`, hết hạn như
  `Always`; chỉ dùng từ app trừ khi người dùng cho phép dùng từ xa (`away`, `syn_door_away`). Từ chối: thư mục chứa hoặc
  nằm trong vault, app data, `/`, home, `~/Library`, path đi qua thư mục ẩn, so theo thứ trên đĩa (hoa thường, Unicode,
  link, firmlink). Tên thường là khoá bị kernel che (`BACKSTOP`), số bị che được báo khi mở cửa.
- **Diễn tập** (`rehearse.rs`): thư mục được clone vào phòng, phòng làm gì thì làm trên bản clone; rồi phòng bị dừng và
  Rust so bản clone với những gì nó ghi lúc clone (theo inode riêng của từng file, không theo tên) ra đề xuất: di chuyển,
  đổi tên, mất, mới. Thư mục có `.git` bị từ chối. Đề xuất ở `machine/rehearsals/<id>/`, hiện trên `RehearsalCard`
  (`syn-rehearsal-needed`, `syn_waiting_rehearsals`).
- **Áp dụng** (`apply.rs`, `syn_apply_rehearsal`): Rust làm, phòng không tham gia. Từng file được kiểm lại ngay trước khi
  chạm; file đổi từ lúc diễn tập thì để yên và nói ra; không ghi đè; xoá là vào Thùng rác, sau cùng. Mỗi bước ghi vào
  journal (`machine/journal/<id>.jsonl`) trước bước sau; `undo` đưa về từ journal, cả khi app chết giữa chừng, trong
  `UNDO_DAYS` (30). File không rõ là tài liệu cần thêm hộp thoại hệ thống. Danh sách hoàn tác: `syn_rehearsal_batches`,
  `syn_undo_rehearsal`.

### 11.8 Nhìn máy, ngoài phòng

Nhóm `Machine`: `machine_find` (Spotlight theo tên qua `-name`, chỉ trả tên và path, bỏ vault, thư mục ẩn, `~/Library`
trừ chỗ chứa ổ đám mây; tên file là lời người ngoài nên taint run; `MachineFiles`, chỉ ở máy), `machine_status` (pin,
đĩa, bộ nhớ, tải), `machine_reveal` (chọn file trong Finder, không mở gì), `machine_open` (chỉ tài liệu theo đuôi và byte
đầu, không thư mục, app, script, symlink, bit thực thi, file trong thư mục phòng ghi được, không địa chỉ; `/usr/bin/open`
một tham số, không shell).

**Lệnh ngoài phòng**: phần gate và hộp thoại đã có (`Capability::Execute` qua đúng một lời đồng ý cho một lần chạy, chỉ
từ hộp thoại hệ thống `syn_confirm_command`, chữ do Rust viết, hiện dòng lệnh sẽ chạy; `syn_answer_consent` từ chối "có"
cho `Execute` nếu không qua hộp thoại), nhưng chưa có tool nào khai `Execute` (`machine_host` chưa làm, §16).

### 11.9 Utilities

`run_utility` (`utility.rs`, nhóm `Utilities`): Syn chạy đúng các lệnh của màn Utilities (`commands::utilities`) trên
file vault, ra file mới cạnh file gốc, với phòng kín cho ffmpeg, LibreOffice, pdf2docx. Tham số ffmpeg do Rust viết từ
task cố định. Xem [`../features/utilities.md`](../features/utilities.md).

---

## 12. Giao diện hội thoại

Bề mặt hỏi (Messages, AskBar, QuickEntry, bôi đen rồi hỏi), cách hiển thị câu trả lời (mermaid, toán, trích dẫn, căn
cứ, hình), các nút giữ lại, các thẻ, lúc đang chạy, trình duyệt và pane: [`conversation.md`](conversation.md) §1–§6.
Luật chung: model mô tả nội dung, không mô tả hành vi; mọi nút là của app, dựng theo loại khối sau khi sanitize.

---

## 13. File đưa cho Syn

Ảnh trong chat (tối đa 4, base64 trong file hội thoại), file trong vault qua nhóm `Files`, trên macOS qua phòng và cửa
thư mục (§11), tệp Telegram qua `capture`. Không có handle `f1`, `look_at_file`, `run_python`/Pyodide. Chi tiết:
[`conversation.md`](conversation.md) §7.

---

## 14. Thiết lập, lần đầu, chế độ nhà phát triển

**Lần đầu** (`onboarding.rs`, `syn_connect_with_key`, `SynSetupCard.vue`): dán khoá → `provider_for_key` nhận hãng theo
tiền tố (`sk-ant-` Anthropic, `AIza` Gemini, `sk-` OpenAI) → liệt kê model bằng chính khoá vừa dán, chưa lưu →
`best_model` (gọi được tool, cửa sổ lớn nhất, bản đầy đủ hơn mini/lite, bỏ embedding/tts) → lúc đó mới lưu keychain, lưu
settings, bật Syn. Khoá không dùng được hay không có model nào thì không lưu gì, khoá cũ còn nguyên. Ollama là một dòng gập bên dưới (`useSynModels`, kéo model).

**Settings** (`models::syn::SynSettings` trong `Syn/settings.json`, đồng bộ): `enabled`, `provider`, `ollama_url`,
`openai_base_url`, `openai_reasoning_effort`, `default_model`, `default_models`, `temperature`, `max_tool_iterations`
(12), `num_ctx` (8.192), `max_history_messages` (50), `max_page_chars`, `rag_enabled`, `max_context_chars` (12.000),
`include_finance`, `include_feeds`, `graph_expansion_depth`, `memory_reflection`, `family_safe`, `visuals`, và hai trường
cũ `personality`, `custom_system_prompt` (đã chuyển vào `SYN.md`). Provider và địa chỉ thật lấy từ mục `provider` của
`approvals.json` (§6.4). Máy chưa từng lưu settings (máy mới) chưa có mục đó: lấy provider từ file đồng bộ nhưng
`openai_base_url` và `ollama_url` là mặc định, cho tới khi người dùng lưu settings trên máy này. Khoá API không bao giờ
ở file này.

**Màn hình**: `SynSettings.vue` (bật/tắt, model, chế độ gia đình, Telegram, kết nối, Máy); `SynHub.vue` gồm Điều Syn biết
(`SYN.md`, trí nhớ), Việc Syn làm được (kỹ năng, kết nối), Việc Syn tự làm (`RoutinesPanel`), Syn được phép (quyền), và
lối sang model. Các tab trí nhớ, kỹ năng, quyền là tab của `RunInspector.vue` ở chế độ nhúng.

**Chế độ nhà phát triển** (`synDeveloper` trong app store, theo máy; `useSynDeveloper`): token, tên tool + JSON, thống kê ở
thanh bên, nút Inspector, nhóm Generation và Context trong Settings. `RunInspector.vue` có tab runs, prompt
(`syn_preview_prompt`), tools, memory, skills, permissions, numbers.

---

## 15. Dữ liệu trên đĩa

Sync bỏ qua mọi tên bắt đầu bằng dấu chấm, file `*.db*` và `sync::utils::LOCAL_ONLY` (`Syn/syn_index.json`). Index bỏ qua
đoạn path `Syn`, `Files`, `assets`, nên thứ Syn muốn thành node nằm ở thư mục `Syn*` cấp gốc.

| Đường dẫn | Chủ | Đồng bộ | Nội dung |
| --- | --- | --- | --- |
| `Syn/<uuid>.json` | `conversation` | có (`vault_json`, người ghi sau thắng) | hội thoại, `SynMessage` (nội dung, nguồn, footing, log tool, ảnh base64, plan) |
| `Syn/syn_index.json` | `conversation` | không | chỉ mục hội thoại, dựng lại được |
| `Syn/settings.json` | `settings` | có | `SynSettings` |
| `Syn/runs/<id>.json` | `run` | có | `Run`; tối đa `KEEP_RUNS` (200), bỏ theo mtime, không bỏ run đang chờ |
| `Syn/runs/results/<id>.json` | `run` | có | kết quả đầy đủ từng bước |
| `Syn/proposals.json`, `Syn/declined.json` | `proposal` | có, gộp từng mục | đề xuất memory, lời từ chối |
| `Syn/routines.json` | `routine` | có, gộp từng mục | `Book` |
| `Syn/skill-chains.json` | `skill` | có | chuỗi đã đề nghị (`KEEP_CHAINS` 100) |
| `Syn/calibration.json` | `calibration` | có | ký tự/token theo provider và model |
| `Syn/connectors.json` | `connector::config` | có | server MCP (tên bí mật, không giá trị) |
| `SYN.md` | `instructions` | có | chỉ dẫn |
| `SynMemory/`, `SynSkills/`, `SynThreads/`, `SynConnectors/`, `SynVisuals/` | các module tương ứng | có | node |
| `Messages/YYYY-MM-DD.json` | `chat_engine::post` | có | thông báo, kết quả routine, notice |
| `.synabit/approvals.json` | `approvals` | không | §6.4 |
| `.synabit/runs/<id>.json` | `run::Guarded` | không | trạng thái an ninh của run |
| `.synabit/audit.json` | `audit` | không | §6.8 |
| `.synabit/staging/<id>.{csv,json}` | `staging` | không | sao kê đã dàn chờ Finance duyệt |
| `.synabit/migrated/` | `approvals::retire` | không | file cũ đã chuyển |
| `.trash/Syn/` | `commands::trash` | không | hội thoại và run đã xoá (30 ngày) |
| `APPDATA/state.db` (`state.result_sets`, `state.result_rows`, `state.kv_store`) | `resultset`, `telegram` | không | bảng có handle; trạng thái Telegram |
| `APPDATA/machine/` | `machine::rooms` và các module | không | `sealed`, `cells/`, `tools/`, `bootstrap/`, `prep/`, `outside/`, `doors/`, `audit.jsonl`, `journal/`, `rehearsals/` |
| `$DARWIN_USER_TEMP_DIR/synabit-outside/` | `machine::outside` | không | phòng ngoài |
| `LOCALDATA/syn-browser-session/` | `browser::JAR` | không | phiên của pane |
| Keychain `synabit`/`secrets` (`AppSecrets`) | `secrets` | không | khoá provider (`SynProvider::key_slot`), bí mật connector, token bot Telegram, `family_safe`, `syn_allowed_apps` |

---

## 16. Chưa làm

- Tự sửa: gửi câu trả lời có URL bịa hay số không nguồn lại cho model một lần trước khi trả lời; hiện chỉ dán cảnh báo.
- Hàng việc tách khỏi lệnh Tauri, tự tiếp tục khi mở lại app (hiện "Làm tiếp" bằng tay).
- Khuôn gửi cho routine: routine gửi qua connector theo khuôn đã duyệt lúc duyệt routine.
- Trigger routine theo file mới, thông báo, note đổi, không qua mirror.
- `machine_host`: lệnh ngoài phòng, dùng đường `Execute` đã có ở gate và `syn_confirm_command`.
- `machine_look`: nhìn file trong phòng, chờ `look_at_file`.
- Công cụ đã duyệt `SynTools/` (thư mục đã nằm trong danh sách phòng không được thấy, chưa có gì ghi vào).
- Đưa file bất kỳ vào chat (handle `f1`, đọc có cấu trúc docx/pptx/eml/zip, `look_at_file` cho ảnh trang PDF).
- Nút giữ một result set thành Rich Table.
- Trình duyệt hành động: bấm, điền form, chỉ khi pane hiện, mỗi lần submit một thẻ, không bao giờ trường mật khẩu.
- Pane thôi bị webview app phủ (`setFrame:` qua `objc2`, cần dời thanh địa chỉ trước) để con trỏ và bàn phím đúng.
- OAuth cho connector ([`connectors.md`](connectors.md)).
- Phòng trên Linux (Landlock, seccomp hoặc bubblewrap).
