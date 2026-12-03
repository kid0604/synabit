# Hiệu năng: các probe đo được

Con số để so, không phải mục tiêu. Mỗi con số đến từ một test `#[ignore]` nằm cạnh code nó đo, để một lần chậm đi
có thể chạy lại thay vì tranh luận. Kiến trúc của các phần được đo ở [`../architecture.md`](../architecture.md) §8.

## 1. Chạy

```bash
cd src-tauri
cargo test --lib -- --ignored --nocapture --test-threads=1 \
  scan_cost list_cost text_cost backlink_cost resolver_cost version_listing_cost
```

`--test-threads=1` để các probe không tranh CPU với nhau; chạy song song, `scan_cost` và `backlink_cost` chậm đi
rõ rệt. Bản debug, SQLite trong bộ nhớ (trừ `resolver_cost` dùng file). Debug là cố ý: đó là bản chạy khi phát
triển, và số của bản release sẽ đẹp hơn thực tế ở mọi probe.

## 2. Số đo

Đo ngày 2026-11-29 trên Apple M4 (Mac mini), bản debug, một thread.

| Đo gì | Probe | Kết quả |
| --- | --- | --- |
| Quét 10.000 file, lần đầu | `commands::files::tests::scan_cost_for_ten_thousand_files` | 1,50 s |
| Quét 10.000 file, quét lại | như trên | 1,50 s |
| Một trang 60 file trong 50.000 (`query_file_page`) | `commands::files::tests::list_cost_for_fifty_thousand_files` | 99 ms, 22 KB |
| Liệt kê cả 50.000 file: SQL / dựng / serialize | như trên | 248 ms / 68 ms / 320 ms, 18 MB JSON |
| Đọc chữ 1.000 tài liệu `.docx` | `commands::files::tests::text_cost_for_a_thousand_documents` | 31,0 s (31,0 ms mỗi file) |
| Backlink trên vault 10.000 node | `commands::files::tests::backlink_cost_on_a_vault_of_ten_thousand_nodes` | 187 µs |
| Dựng `NodeResolver` trên 5.000 note: cả node / năm cột (`build_resolver`) | `commands::nodes::resolver_rows::resolver_cost_on_five_thousand_notes` | 81 ms / 25 ms |
| Liệt kê 300 phiên bản của note 39.490 ký tự | `commands::versions::tests::version_listing_cost` | 60 ms (189 µs mỗi phiên bản) |

## 3. Đọc các con số

- **Quét.** Probe quét một thư mục nguồn của Files app (`files::scan_source`, 10.000 file `.txt` trong 50 thư mục),
  không phải vault Markdown. `NodeResolver` được dựng một lần cho cả lần quét; dựng lại mỗi file thì lần quét thành
  bậc hai theo kích thước vault.
- **Liệt kê.** Files app chỉ hỏi từng trang (`query_file_page`) và danh sách id khớp bộ lọc (`query_file_ids`).
  Con số "cả 50.000" là cái giá của `query_files`, lệnh còn trả cả mảng; nó cho biết trần của hình dạng đó.
- **Đọc tài liệu.** `.docx` sinh ra có 4.000 đoạn mỗi file, lớn hơn tài liệu thường nhiều. PDF chậm hơn mỗi trang,
  nên đây là sàn, không phải lời hứa cho PDF.
- **Backlink.** Câu trả lời đến từ cạnh `attachment` trong `node_edges`, không phải tìm chuỗi con trong nội dung
  (cách cũ báo mọi note có chữ "note" là đang dùng file `note.pdf`).
- **Phiên bản.** Mỗi phiên bản được đo bằng cách checkout tài liệu Loro tới đó, nên chi phí tuyến tính theo số phiên
  bản *và* độ dài note, và được trả khi đang giữ khoá DB.

## 4. Probe khác

`syn::reflect` có một probe kích thước, `beside_the_chat_turn_it_sits_after` (độ dài prompt phản tư với 40 memory),
chạy bằng `cargo test --lib beside_the_chat_turn -- --ignored --nocapture`; xem
[`../syn/overview.md`](../syn/overview.md).
