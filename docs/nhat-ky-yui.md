# Nhật ký luồng của Yui

Mỗi lần Yui Live chạy, Yui ghi một file nhật ký. Mỗi dòng trong file là **một bước** mà yêu cầu của bạn đi qua giữa các phần của Yui. Với mỗi bước, Yui ghi:

- lúc nào;
- thuộc lượt nào;
- từ phần nào sang phần nào;
- mất bao lâu;
- mang theo bao nhiêu byte và nội dung gì.

Nhờ vậy bạn tự theo dõi được từ lúc bạn nói tới lúc Yui khoanh, bấm hay trả lời, không cần hỏi ai.

## Xem ngay trong app

1. Bấm chuột phải vào icon Yui ở khay hệ thống (góc phải dưới màn hình).
2. Chọn **Xem nhật ký luồng**. Một cửa sổ mở ra:
   - **Lần chạy**: chọn lần mở Yui muốn xem. Mặc định là lần mới nhất.
   - **Theo dõi trực tiếp**: đang bật thì cứ mỗi giây cửa sổ tự thêm bước mới. Bạn vừa nói chuyện với Yui vừa nhìn được luồng chạy.
   - **Tóm tắt từng lượt** (bảng trên): mỗi câu bạn nói hoặc gõ là một lượt. Các cột mốc tính từ lúc lượt bắt đầu:
     - lúc bạn ngừng nói;
     - lúc Gemini nghe được chữ đầu tiên;
     - lúc Yui bắt đầu trả lời;
     - lúc gọi tool;
     - lúc tool xong;
     - lúc xong lượt;
     - số lần gọi model ảnh và mỗi lần mất bao lâu.

     Bấm một lượt để chỉ xem các bước của lượt đó.
   - **Sơ đồ luồng** (bảng dưới): mỗi dòng là một bước, mũi tên đi từ phần gửi sang phần nhận.
     - Trên mũi tên là tên bước, thời gian bước đó kéo dài và số byte.
     - Chữ vàng nghĩa là trên 0,3 giây, chữ đỏ là trên 1 giây.
     - Một chấm tròn trong một cột là việc xảy ra bên trong phần đó.
     - Bấm vào dòng để xem đủ nội dung.
   - **Tìm**: lọc theo chữ, ví dụ `vision`, `lỗi`, `draw`.
   - **Ẩn khung hình định kỳ**: ẩn các bước gửi ảnh màn hình đều đặn, cho đỡ rối.

## Các phần (cột) của sơ đồ

| Cột | Là gì |
|---|---|
| Bạn | Câu bạn gõ |
| Micro | Micro và bộ nhận biết lúc bạn bắt đầu và ngừng nói (VAD) |
| Thanh Yui | Thanh lệnh: bật/tắt nghe, đổi cửa sổ đích, thoát |
| Lõi Yui | Vòng chạy chính, nơi điều phối mọi thứ |
| Gemini Live | Model nói chuyện với bạn (nghe, hiểu, trả lời, gọi tool) |
| Tay | Phần tìm chỗ, đổi toạ độ, kiểm tra trước khi bấm, bấm và vẽ |
| Mắt (model ảnh) | Model nhìn ảnh để tìm icon/nút (find) hoặc trả lời câu hỏi về màn hình (check) |
| Màn hình | Ảnh chụp màn hình gửi cho model |
| Lớp vẽ | Vòng tròn, khung, chữ Yui vẽ đè lên màn hình |
| Chuột/phím | Thao tác chuột và bàn phím gửi cho Windows |
| Bộ nhớ | Bộ nhớ dài hạn (gói nhớ gửi khi mở phiên mới) |
| Việc nền | Việc dài Yui giao cho chạy nền |

## Các bước được ghi

| Bước | Từ → tới | ms là gì | Nội dung |
|---|---|---|---|
| Yui Live khởi động | Lõi | | số khoá API (không ghi khoá), cửa sổ đích |
| bật nghe / tắt nghe / thoát / đổi cửa sổ đích | Thanh → Lõi | | tên cửa sổ |
| gõ chữ | Bạn → Thanh | | câu bạn gõ (bắt đầu lượt mới) |
| gửi câu chữ / giữ câu chữ | Lõi → Live | | câu gửi đi |
| bắt đầu nói (VAD) | Micro → Lõi | | bắt đầu lượt mới |
| báo bắt đầu nói (activityStart) | Lõi → Live | | |
| ngừng nói (VAD) | Micro → Lõi | thời gian bạn nói | |
| gửi hết âm thanh + báo ngừng nói | Lõi → Live | độ dài giọng đã gửi | số byte âm thanh |
| mở phiên Live / phiên Live mở / lỗi | Lõi ↔ Live | thời gian mở phiên | mới hay nối tiếp, lỗi nếu có |
| gửi gói nhớ | Bộ nhớ → Live | | nội dung gói |
| ghi chú màn hình | Lõi → Live | | cửa sổ, kích thước ảnh, vùng thanh Yui, hình đang vẽ |
| gửi khung hình | Màn hình → Live | | byte ảnh JPEG |
| chữ nghe được đầu tiên / nghe được (chốt) | Live → Lõi | | chữ Gemini nghe được |
| Yui bắt đầu trả lời / Yui xong lượt / bị ngắt lời | Live → Lõi | | câu Yui nói |
| gọi tool X | Live → Lõi | | tham số tool |
| giao X | Lõi → Tay | | tham số |
| hiểu dòng N | Tay | | dòng model viết và dòng sau khi đổi toạ độ/tìm chỗ |
| lấy khung hình để tìm | Màn hình → Tay | | kích thước ảnh |
| hỏi model ảnh / trả lời / lỗi | Tay ↔ Mắt | thời gian một lần gọi | câu hỏi, câu trả lời |
| lượt 1 (cả màn hình) / lượt 2 (soi gần) | Tay | thời gian lượt đó | hộp tìm được (px màn hình) |
| dùng lại chỗ đã tìm | Tay | | khi màn hình chỗ đó chưa đổi |
| đã định vị | Tay | cả hai lượt | tâm và bán kính vòng |
| kiểm tra trước khi bấm: chặn | Tay | | lý do (cửa sổ Admin, màn hình đã đổi, trúng thanh Yui) |
| dòng N | Tay → Lớp vẽ hoặc Chuột/phím | thời gian chạy dòng | dòng lệnh và kết quả |
| X xong (ok/lỗi) | Tay → Lõi | cả tool | kết quả |
| trả kết quả X | Lõi → Live | | nội dung trả về model |
| gửi ảnh soi cận cảnh | Lõi → Live | | byte ảnh |
| hiện chữ (say) | Lõi → Lớp vẽ | | chữ |
| việc nền báo / kết thúc | Việc nền → Lõi/Live | thời gian chạy | |
| huỷ tool, phiên sắp đóng, Live báo lỗi, mất kết nối | Live → Lõi | | chi tiết |

## File ở đâu

`%LOCALAPPDATA%\Yui\logs\live-<thời điểm>.jsonl`. Mỗi lần chạy có một file, Yui giữ 30 file mới nhất. Mỗi dòng là một JSON:

```json
{"t":2541.3,"wall":1766342400123,"turn":3,"from":"hands","to":"vision","kind":"hỏi model ảnh gemini-3.5-flash-lite","bytes":180233,"since_turn":1460,"info":"Find: icon Claude trên taskbar"}
```

| Trường | Nghĩa |
|---|---|
| `t` | ms tính từ lúc Yui mở |
| `wall` | giờ thật (ms từ 1970); trang xem đổi sang giờ máy bạn |
| `turn` | số lượt (0 là trước câu đầu tiên) |
| `from`, `to` | phần gửi, phần nhận (bảng cột ở trên) |
| `kind` | tên bước |
| `ms` | bước kéo dài bao lâu (nếu có) |
| `bytes` | số byte mang theo (nếu có) |
| `since_turn` | ms tính từ đầu lượt |
| `info` | nội dung, tối đa 600 ký tự |

**Không bao giờ có khoá API trong nhật ký.** Mọi chữ đều đi qua bộ lọc trước khi ghi. Chỗ nào có `key=...` hay khoá Google sẽ hiện là `[ẩn]`.

## Quy tắc cho tính năng mới

Mọi tính năng thêm vào Yui sau này đều **phải** ghi bước của nó vào nhật ký này:

- Dùng `yui_core::trace::hop(từ, tới, "tên bước", ms, bytes, nội dung)` hoặc `trace::note(...)`.
- Cột nào chưa có thì thêm vào `trace::Lane` và vào `LANES` trong `apps/yui-bar/ui/log.js`.
- Thêm dòng vào bảng "Các bước được ghi" ở trên.

## Phụ lục cho dev

- Code ghi log: `crates/yui-core/src/trace.rs`. Các chỗ gọi nằm trong `crates/yui-cli/src/live.rs`.
- Trang xem log: `apps/yui-bar/ui/log.html`, `log.js` và `log.css`. Trang đọc file qua lệnh `trace_list`/`trace_read` của `yui-bar.exe` và chỉ đọc file `.jsonl` trong thư mục logs.
- Log cũ `yui-log.jsonl` (từng lệnh của `yui ask`) vẫn giữ như trước.
