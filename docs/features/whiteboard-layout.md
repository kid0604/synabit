# Bố cục và đường nối của board Syn vẽ

Syn không bao giờ viết toạ độ. Nó nói có gì và cái gì nối với cái gì (một `Sketch`); Rust xếp hộp theo nghĩa của
sơ đồ, đánh dấu những gì app nên làm thêm, rồi app — khi mở board lần đầu — xếp lại bằng ELK (chỉ với loại sơ đồ
không có bố cục mang nghĩa) và route mọi đường bằng MSAGL, gỡ rối, đặt nhãn, ghi kết quả vào file. Từ đó board là của
người dùng như mọi board khác.

Tài liệu liên quan: [`../data-model.md`](../data-model.md) (file board, merge theo từng item),
[`../syn/visuals.md`](../syn/visuals.md) (Syn vẽ sơ đồ và hình).

---

## 1. Dòng chảy

```
draw_board (Sketch) ── board.rs draw() ──► Layers │ Lanes │ Sequence      (Rust, vị trí cuối cùng hoặc tạm)
                                          │
                       left_to_elk? ──► mọi item: data.layout = "pending"
                       đường giữa hộp ──► data.routing = "pending"
                                          ▼
                              file Whiteboards/<tên>.whiteboard.json
                                          │  mở trong Whiteboard, pane cạnh chat, hay ảnh xem trước
                                          ▼
          layOutPending (autoLayout.ts, ELK) ──► routePending (autoRoute.ts, MSAGL → runsThrough → untangle → placeLabels)
                                          │
                         applyRoute: waypoints, sourceAt, targetAt, labelAt, routed: true; gỡ cờ; lưu
                                          ▼
              kéo hộp ──► đường `routed` bám theo, thả ra thì route lại (linesToFollow)
              "Tidy lines" ──► route lại các đường đang chọn
```

---

## 2. File

| Ở đâu | Làm gì |
| --- | --- |
| `src-tauri/src/syn/board.rs` | `Sketch`, `draw`, ba bố cục (`layers`, `lanes`, `sequence`), `ranks`; `left_to_elk`, `lay_out_later`, `route_later`, `reroute_lines_of`, `keep_where_they_are`; `Change` và `apply` cho `edit_board` |
| `src-tauri/src/syn/board_shapes.rs` | Danh sách shape của app (đọc `shapes.ts` lúc biên dịch) và tên thường gọi → shape |
| `src-tauri/src/syn/mindmap.rs` | Mind map: vẽ, mọc nhánh, `tidy`, theo luật bố cục của `src/mini-apps/whiteboard/mindmap.ts` |
| `src-tauri/src/syn/board_assist.rs` | Syn trên canvas (tóm tắt, ý tưởng, nhóm, "tidy this sketch into a diagram"); sơ đồ đi qua cùng `board::draw` |
| `src/mini-apps/whiteboard/autoLayout.ts` | ELK: `layOutPending`, `waitsForLayout` |
| `src/mini-apps/whiteboard/autoRoute.ts` | MSAGL: `routeLines`, `routePending`, `applyRoute`, `outlineOf`, `captionOf`, `runsThrough`, `placeLabels`, `linesToFollow`, `pathsOf` |
| `src/mini-apps/whiteboard/untangle.ts` | `untangle`, `drawingCost`, `crossingsIn` |
| `src/mini-apps/whiteboard/routing.ts` | Hình học đường của app: `Side`, `LineEnd`, `lineEndOf`, `anchorAt`, `sidesFacing`, `orthogonalRoute`, `roundedPath` |
| `src/mini-apps/whiteboard/components/WaypointEdge.vue` | Vẽ một đường từ `sourceAt`/`targetAt`, `waypoints`, `labelAt` |
| `src/mini-apps/whiteboard/WhiteboardApp.vue` | `routeWaiting` khi mở board, `tidyLines` |
| `src/mini-apps/messages/components/BoardPane.vue`, `BoardPicture.vue` | Pane board cạnh chat (xếp, route và **lưu**); ảnh xem trước trong chat (xếp và route trên bản sao, không lưu) |
| `src/shared/diagramToBoard.ts` | Một sơ đồ Mermaid đã vẽ thành board (lấy vị trí từ SVG của Mermaid) |

`elkjs` 0.12.1 và `@msagl/core` 1.1.24 (`package.json`) đều được nạp động, mỗi cái một chunk riêng (khoảng 470 KB và
140 KB nén), chỉ khi có board cần tới; cả hai chạy trên main thread.

---

## 3. Rust vẽ

### 3.1. Sketch

```rust
Sketch { items: Vec<SketchItem>, links: Vec<SketchLink> }
SketchItem { label, shape?, group?, lane?, fields: Vec<String>, row?, col? }
SketchLink { from, to, label?, order?, start?, end?, dashed }
```

- `label` là danh tính: không rỗng, không trùng (không phân biệt hoa thường).
- `group` thành frame; nhóm lồng bằng `/` (`"DC 1/Network Hub"`).
- `fields` (tối đa 40) làm item thành một bảng/lớp, mỗi field một hàng; một đường có thể kết thúc ở một field:
  `"orders.user_id"` (`field_name` lấy phần tên trước `:`, `(`, khoảng trắng).
- `start`/`end` là tên đầu đường (`END_NAMES`: `arrow`, `open`, `triangle`, `diamond`, `circle`, `one`, `many`,
  `one-many`, `zero-one`, `zero-many`…); mặc định đầu xa là mũi tên, đầu gần không có gì.
- `row`, `col` chỉ để ghi đè chỗ Rust tự chọn.

### 3.2. Bố cục theo thứ có trong sketch

`arrangement(sketch)`:

| Khi | Bố cục | Hình |
| --- | --- | --- |
| Có link mang `order` | `Sequence` | Participant cạnh nhau; mỗi đầu message là một thanh activation nhỏ trên lifeline ở độ cao của message; lifeline là các đoạn nét đứt giữa các thanh (`data.lifeline`) |
| Có item mang `lane` | `Lanes` | Mỗi lane một dải ngang; dòng chảy từ trái sang phải, cột là hạng theo link, như nhau ở mọi lane |
| Còn lại | `Layers` | Nhóm thành cột cạnh nhau, item ngoài nhóm thành một hàng phía trên; trong cột, item nằm dưới mọi thứ nuôi nó (hạng = đường dài nhất, `ranks`); hàng canh giữa |

`ranks` bẻ vòng trước khi xếp hạng, ở chỗ người đọc sẽ bẻ: đi từ đầu sơ đồ (item không ai trỏ tới, theo thứ tự viết),
đường tới một bước đang đi dở là đường quay lại và không tính hạng. `even_out` cho các hộp cùng loại cùng bề rộng.

Bố cục theo nghĩa (hai site đứng cạnh nhau, lane, thứ tự thời gian) là thứ người dùng đã yêu cầu rõ, nên Rust giữ nó
và không giao cho ELK (§4.1).

### 3.3. Đường Rust vẽ

| Đường | `type` | Cạnh | Cờ |
| --- | --- | --- | --- |
| Giữa hai hộp (Layers, Lanes) | `step` | `sides_facing` theo vị trí hộp, ghi vào `sourceHandle`/`targetHandle`; `data.sides = "auto"` | `data.routing = "pending"` |
| Tới hoặc từ một field của bảng | `default` (cong) | `sides_beside`: chỉ trái/phải; hai bảng chồng nhau thì phải nối phải | không, và không có `sides` |
| Message của sequence | `straight` | Cố định theo thanh activation | không |
| Lifeline | (đoạn nối thanh) | — | `data.lifeline = true` |

`line_data` ghi `label`, `markerStart`, `markerEnd` (mặc định `arrow`), `dashStyle: "dashed"`.

Cờ nằm **trên từng đường, không trên board**, vì `edit_board` thêm một đường thì chỉ đường đó cần route, và sync gộp
hai bản board theo từng phần tử (`board_merge`).

### 3.4. Những thứ khác vẽ ra board

- **Mind map** (`draw_board` với `mindmap`, hoặc `mindmap::draw`): item `mindmap` nối từ cha tới con; bố cục do
  `mindmap.rs` tính theo luật của app, kiểu ghi ở `data.layout` của gốc: không có (hai bên), `right`, `down`. Không qua
  ELK hay MSAGL. Đường giữa hai item mind map do `edit_board connect` thêm là quan hệ (`data.relation = true`, nét đứt).
- **`draw_freely`**: Syn vẽ SVG thành nét mực và item, ở toạ độ của chính nó. Không có bố cục, không có route.
- **Mermaid → board** (`diagramToBoard.ts`, gọi từ `src/mini-apps/messages/keepAsBoard.ts` khi giữ một sơ đồ trong
  chat thành board): vị trí lấy từ SVG Mermaid đã vẽ; đường
  là `default` với `sides: "auto"`, cạnh chọn theo vị trí hộp; waypoint của Mermaid không dùng. Không có cờ.
- **Board assist** (`board_assist.rs`): sơ đồ đi qua `board::draw`, nên mang cùng cờ `layout`/`routing`; app dán nó
  vào chỗ trống gần vùng chọn (`useBoardAssist.ts`), đặt `sides: "auto"` cho mọi đường.

---

## 4. ELK — xếp lại khi mở

### 4.1. Board nào

Rust đánh dấu (`left_to_elk`): bố cục `Layers` **và** không item nào có `group`, `row` hay `col`. Tức flowchart, data
flow, bảng và đường nối giữa chúng. Không dùng ELK cho lane, sequence, board có nhóm (ELK chồng hai site lên nhau),
hay khi Syn đã nói rõ hàng/cột. `lay_out_later` đặt `data.layout = "pending"` lên **mọi item**: sync gộp theo item, nên
bản đã xếp mới hơn ở mọi item nó dời.

App kiểm lại (`planOf` trong `autoLayout.ts`): chỉ xếp khi mọi item có cỡ, là `shape` hoặc `frame`, và mọi frame chỉ
chứa các hàng field (tức là một bảng). Board không qua được (ví dụ một edit đã thêm frame vùng, hay một sticky) thì
**chỉ gỡ cờ, không dời gì**. Board qua được thì cả board được xếp lại, rồi cờ được gỡ khỏi mọi item.

### 4.2. ELK được giao gì

- Mỗi hộp một node; mỗi bảng một node với hai cổng mỗi hàng (trái `WEST`, phải `EAST`, `portConstraints: FIXED_POS`).
  Item có chữ bên dưới (hình người, icon: `captionOf`) được tính thêm phần chữ vào chiều cao.
- `elk.algorithm: layered`, `elk.edgeRouting: ORTHOGONAL`, hướng `DOWN`, hoặc `RIGHT` khi có bảng (đường ra ở cạnh phải
  hàng nguồn, vào ở cạnh trái hàng đích). Khoảng cách: giữa hạng 56 (giữa bảng 96), giữa hộp 40, đường–hộp 20,
  đường–đường 12. `nodePlacement: BRANDES_KOEPF` (`BALANCED`), `thoroughness: 50`, greedy switch `TWO_SIDED`, nhãn
  `CENTER`.
- **Thứ tự của Syn**: node đưa vào theo vị trí Rust đã xếp (trên xuống, trái sang); lần đầu chạy với
  `considerModelOrder: NODES_AND_EDGES` và `cycleBreaking: MODEL_ORDER`, nên bước mà câu hỏi gửi quay lại vẫn nằm trên
  câu hỏi.
- **Sáu lần thử** (`TRIES`): theo thứ tự Syn; bỏ model order; bỏ model order với `cycleBreaking: GREEDY` và
  `randomSeed` 1–4. Mỗi lần chạy trên một bản sao, tính `drawingCost`; giữ lần rẻ nhất, bằng nhau thì lần đầu (thứ tự
  của Syn) thắng. Lý do: giảm cắt nhau của ELK là heuristic phụ thuộc điểm bắt đầu.
- **Shape nhọn** (hình thoi, ellipse — shape chỉ chạm được ở giữa cạnh, `reachOf`) có đầu đường cố định ở bốn đỉnh
  (`cornersOf`): đường vào ở đỉnh trên; chỉ một câu trả lời ra đỉnh dưới, các câu khác ra hai bên, cái xa hơn chọn
  trước; đường quay lại vào đỉnh bên phía nó, trừ khi bên đó đã có câu trả lời đi ra. Hình có chữ bên dưới không bao
  giờ nhận đường ở cạnh dưới (`sidesOf`).
- Đường tới cả một bảng (không tới hàng cụ thể) chọn hàng chung tên với bảng bên kia, không thì hàng đầu
  (`joiningRow`).

### 4.3. Kết quả

Vị trí hộp mới, và mỗi đường ELK vẽ được ghi đúng như router ghi (`applyRoute`, §5.4), nên cũng bám theo hộp khi kéo.
Đường nào của ELK đi xuyên hộp (`runsThrough`) thì bỏ, để router lo. Bản thắng được `untangle` tiếp (§5.3). ELK lỗi
(ví dụ WebView không chạy được) thì board giữ bố cục Rust, đường vẫn được route, và lần mở sau thử lại.

---

## 5. Route — MSAGL, rồi gỡ rối

### 5.1. Khi nào

- **Mở board:** `routePending` route mọi đường có `data.routing = "pending"`, sau `layOutPending`. Chạy trong
  `WhiteboardApp.vue` (`routeWaiting`, mỗi khi board hiện tại được nạp), trong `BoardPane.vue` (và lưu vào file, vì
  người dùng thường thấy board Syn vừa vẽ ở đó trước), và trong `BoardPicture.vue` (trên bản sao, chỉ để vẽ ảnh xem trước).
  Đường không route được (đầu không có cỡ, hộp nối chính nó) vẫn bị gỡ cờ: hỏi lại lần sau cũng ra cùng câu trả lời.
- **Kéo hộp:** đường có `data.routed` đi theo hộp như đường bậc thang tự tìm lối trong lúc kéo (`WaypointEdge`), và
  được route lại khi thả (`linesToFollow`), cùng một bước hoàn tác với cú kéo. Căn hộp và phím mũi tên cũng vậy.
- **"Tidy lines"** (menu khi chọn nhiều thứ, menu của một đường): `tidyLines` route lại các đường được chọn, trừ
  lifeline, từ vị trí hộp trên canvas; một bước hoàn tác.
- Đường người dùng tự bẻ góc bị gỡ `routed`, và từ đó góc đứng yên.

### 5.2. MSAGL và vật cản

`routeLines(boxes, lines, around)`: `routeRectilinearEdges` của MSAGL route các đường **cùng nhau**, giãn đầu đường
dọc cạnh và giữ khoảng cách giữa các đoạn song song (padding 6, separation 8). Hộp không dời. Frame và nét mực không
phải vật cản.

- Vật cản là `Outline` (`outlineOf`): khung của item từ `data.width/height` trong file (không phải số canvas đo, vốn
  làm tròn), cộng `reach` (đoạn cạnh thật sự thẳng, đọc từ `path` của shape: đường chỉ chạm cạnh ở đó, cạnh không có
  đoạn thẳng thì chạm ở giữa, như đỉnh hình thoi) và `hull` (bao lồi, đưa cho MSAGL để đường ra thẳng từ đỉnh). Shape
  viền không phủ kín khung (đám mây) hay vẽ bằng cung (người que) được coi là chữ nhật; MSAGL ném lỗi trên outline thì
  chạy lại với toàn khung chữ nhật.
- MSAGL có lúc trả đường **xuyên qua hộp**. Mọi đường được kiểm (`runsThrough`); xuyên thì thay bằng router của app
  (`orthogonalRoute`) giữa hai đầu MSAGL đã chọn; vẫn xuyên thì để `untangle` tìm lối khác.

### 5.3. Gỡ rối (`untangle.ts`)

Đường máy vẽ thì không cắt nhau, trừ khi bố cục không cho phép. Mỗi đường đang cắt hoặc chạy đè đường khác được thử
lại vài chục cách: mọi cặp cạnh với tới nhau, vài vị trí trên mỗi cạnh (`PROMISING = 3` cặp cạnh mỗi vị trí), các dạng
L, Z (đoạn giữa ở vài chỗ), vòng ngoài. Giữ cách rẻ nhất theo chi phí:

| | Chi phí |
| --- | ---: |
| Một chỗ cắt (`CROSSING`) | 1000 |
| Một đoạn chạy dọc đường khác, cách dưới 6 px (`ALONG`, `APART`) | 1500 |
| Một chỗ gấp (`BEND`) | 30 |
| Một pixel chiều dài (`PIXEL`) | 0,25 |

Chạy dọc nhau đắt hơn cắt nhau vì hai đường đè nhau đọc như một. Mỗi lần đổi chỉ làm tổng giảm nên quá trình dừng;
tối đa `ROUNDS = 4` vòng. Đường đi thẳng ra khỏi hộp ít nhất `STUB = 20` px trước khi rẽ. Các đường khác của board
(`pathsOf`, gồm đường người dùng tự uốn) vào qua `around`: đường mới né chúng nhưng không bao giờ dời chúng. Đường
MSAGL không route được cũng có lối nếu tìm được cách không xuyên hộp.

### 5.4. Nhãn và kết quả

`placeLabels` trượt nhãn dọc đường của nó tới chỗ không đè nhãn khác và không đè hộp (cỡ nhãn ước theo
`labelSize`); vị trí ghi là một tỉ lệ dọc đường. `applyRoute` ghi vào đường: `type: "step"`, `waypoints`, `sourceAt`,
`targetAt`, `labelAt`, `routed: true`, gỡ `routing`; `sides: "auto"` được giữ để nếu mọi góc bị xoá, đường lại tự tìm
lối từ hai đầu hiện có. Toạ độ ghi tới một phần mười pixel.

---

## 6. Trường trong file board quan trọng cho bố cục

Định dạng board do `src/mini-apps/whiteboard/boardFile.ts` quyết định (`WBNode`, `WBEdge`); Rust ghi đúng định dạng ấy.

| Ở đâu | Trường | Nghĩa |
| --- | --- | --- |
| item | `position`, `data.width`, `data.height` | Khung; router và ELK đọc cỡ từ file |
| item | `data.shapeType` | Shape (`shapes.ts`), quyết định `reach`/`hull` và chữ bên dưới |
| item | `data.field` | Item là một hàng field của bảng (nằm trong frame của bảng) |
| item | `data.layout` | `"pending"`: chờ ELK. Ở gốc mind map: kiểu bố cục `right`/`down` |
| item | `updated` | Dấu thời gian để merge theo item |
| đường | `type` | `step` (bậc thang, được route), `default` (cong), `straight` |
| đường | `sourceHandle`, `targetHandle` | Cạnh (`top right bottom left`); dùng khi không có `sourceAt`/`targetAt` |
| đường | `data.sides` | `"auto"`: cạnh tự theo vị trí hai hộp |
| đường | `data.routing` | `"pending"`: chờ router |
| đường | `data.routed` | Góc là của router; đường bám theo hộp và được route lại khi hộp dời |
| đường | `data.waypoints` | Các góc giữa hai đầu, `[{x, y}]` |
| đường | `data.sourceAt`, `data.targetAt` | `LineEnd { side, t }`, `t` từ 0 tới 1 dọc cạnh (trên/dưới: trái sang phải; trái/phải: trên xuống); `lineEndOf` kẹp `t`, mặc định 0,5 |
| đường | `data.labelAt` | Vị trí nhãn, tỉ lệ dọc đường |
| đường | `data.label`, `markerStart`, `markerEnd`, `dashStyle` | Nhãn, đầu đường, nét |
| đường | `data.lifeline`, `data.relation` | Đoạn lifeline của sequence (không route, không gỡ rối); quan hệ giữa hai ý mind map |

Ai đọc `sourceAt`/`targetAt`/`labelAt`: `WaypointEdge.vue`, nên Whiteboard, board nhúng sửa được trong note
(`InlineBoardEditor.vue`), pane và ảnh xem trước trong chat. **Không đọc:** ảnh xem trước SVG của board nhúng trong note
(`WhiteboardNodeView.vue`, vẽ đường từ `sourceHandle`) và export draw.io/Excalidraw (`exporters.ts`, dùng `waypoints`
nhưng đầu đường ở giữa cạnh).

---

## 7. `edit_board`: cái gì dời

Luật: **không gì đã nằm trên board dời đi, trừ khi một `place` nói vậy.**

- `add`, `connect`: đường mới giữa hai hộp có `routing: "pending"` (đường tới field thì không). Không đặt cờ `layout`.
- `place` (dời một hộp sang cạnh hộp khác) và `move_into` (đưa vào frame): các đường `step` nối vào hộp bị gỡ
  `waypoints`, `sourceAt`, `targetAt`, `labelAt`, `routed` và được đánh dấu route lại (`reroute_lines_of`).
- `place` còn gỡ mọi cờ `layout` (`keep_where_they_are`): xếp lại sẽ đặt hộp đi chỗ khác.

---

## 8. Test

- `src/mini-apps/whiteboard/__tests__/autoLayout.spec.ts`, `autoRoute.spec.ts`, `untangle.spec.ts`, `routing.spec.ts`,
  chạy trên chính các board Rust vẽ trong `__tests__/fixtures/` (`change-request-drawn.json`, `elk-flowchart.json`,
  `elk-dfd.json`, `elk-dfd-figures.json`, `elk-erd.json`, `elk-erd-tables.json`): mọi đường được route và không đường
  nào xuyên hộp, vòng quay lại vẫn là vòng quay lại, mỗi câu trả lời một đỉnh, bảng nối đúng hàng, nhãn không đè nhau,
  flowchart và data flow không có chỗ cắt, ELK giữ lần thử ít cắt nhất.
- Test Rust trong `src-tauri/src/syn/board.rs` cho `draw`, các bố cục và `apply`; sketch thật trong
  `src-tauri/src/syn/testdata/`.

---

## 9. Chưa làm

- Board có nhóm do Rust xếp cột theo thứ tự Syn đưa; chưa có bước giảm cắt nhau trong `layers()`.
- Đường vẫn chạy ngang tiêu đề frame (frame không phải vật cản); đường có thể đi vòng xa để né một chỗ cắt.
- Ảnh xem trước của board nhúng trong note và export draw.io/Excalidraw đọc `sourceAt`/`targetAt`/`labelAt`.
- Chạy ELK trong worker (`elk-api` + `elk-worker.min.js`) nếu thấy giật trên máy yếu.
