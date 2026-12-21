# Thử chế độ Live: nói chuyện liên tục với Yui

Giờ Yui nói chuyện với bạn như một người ngồi cạnh. Yui nghe bạn nói, nhìn màn hình khoảng mỗi giây một hình, và tự làm trên máy trong lúc vẫn trò chuyện. Lời Yui hiện thành chữ trên thanh lệnh và ở cuối màn hình; Yui **không đọc thành tiếng**.

Toàn bộ phần thử làm trong app.

## Chuẩn bị

- Thoát Yui đang chạy: chuột phải icon Yui ở khay hệ thống, chọn **Thoát Yui**. Sau đó mở lại Yui bằng shortcut ở Desktop.
- Bấm **Ctrl+Alt+Y**. Ô nhập giờ ghi "Cứ nói chuyện với Yui, hoặc gõ...". Từ đây bạn cứ nói, không cần bấm gì thêm giữa các câu.

## Các bước thử

| # | Nói gì (sau Ctrl+Alt+Y) | Đạt khi |
|---|---|---|
| 1 | "Chào Yui, trên màn hình mình đang có gì?" | Chữ bạn nói hiện dần trong ô. Khoảng 1 đến 2 giây sau khi bạn ngừng, câu trả lời của Yui hiện trên thanh (dòng 💬), rồi hiện ở cuối màn hình. Yui gọi bạn là "bạn". |
| 2 | "Mở Notepad giúp mình" | Yui nói một câu ngắn ("Để mình mở...") rồi tự mở Notepad. Dòng nhỏ dưới thanh cho biết Yui đang làm gì. Xong Yui báo lại. |
| 3 | Nói tiếp luôn, không bấm phím: "Viết vào đó một câu chào buổi sáng" | Yui nhớ là đang nói về Notepad và gõ vào đó. Nếu Notepad mở lại các tab cũ của bạn, hãy bấm Ctrl+N để có tab trống trước. |
| 4 | "Viết một đoạn dài về mùa xuân", và khi Yui đang gõ thì nói "**dừng lại**" | Yui dừng ngay trước dòng lệnh kế tiếp, và không làm gì thêm tới khi bạn nói câu mới. |
| 5 | "Chỉ cho mình nút lưu file ở đâu" | Yui không bấm gì mà chỉ khoanh hoặc chỉ vào chỗ đó trên màn hình. |
| 6 | Gõ vào ô rồi Enter: "cảm ơn Yui" | Gõ cũng là nói chuyện: Yui trả lời như khi bạn nói. |
| 7 | Không nói gì khoảng 20 giây | Thanh tự ẩn. Bấm Ctrl+Alt+Y rồi nói "lúc nãy mình nhờ gì nhỉ?": Yui vẫn nhớ (trong vòng 3 phút thì Yui nối lại ngay cuộc nói chuyện cũ). |

Trong lúc Yui làm, bạn chạm chuột hoặc bàn phím thì Yui dừng tay và hỏi lại. Esc 2 lần vẫn là dừng hẳn.

## Nếu thanh báo lỗi

- **"ℹ Chưa dùng được Live, Yui chuyển về cách nói từng lệnh"**: không mở được phiên Live (mạng hoặc khóa). Yui vẫn dùng được theo cách cũ: mỗi lần nói một lệnh, Yui làm xong rồi thôi.
- **"🎤 micro: ..."**: xem phần lỗi micro trong [test-giong-noi.md](test-giong-noi.md).
- **Yui hiểu sai hoặc làm sai**: chụp màn hình bằng điện thoại rồi gửi mình, kèm file `%LOCALAPPDATA%\Yui\yui-log.jsonl`.

## Riêng tư

- Yui **không lưu** video màn hình hay tiếng micro. Yui chỉ lưu chữ: lời bạn nói, lời Yui, các thao tác và kết quả, trong `%LOCALAPPDATA%\Yui\memory.db`.
- Ảnh màn hình chỉ được lưu khi một bước bị lỗi, để xem lại, và tự xóa sau 7 ngày.

---

## Phụ lục cho dev: chỉ dùng khi app không chạy được

```powershell
target\release\yui.exe live              # nói chuyện ngay trong cửa sổ dòng lệnh
target\release\yui.exe live cau.wav      # dùng file WAV 16 kHz mono thay cho micro
```

Biến môi trường:

- `YUI_LIVE=0`: thanh lệnh dùng cách cũ (nói hoặc gõ từng lệnh).
- `YUI_LIVE_MODEL`: model Live, mặc định `gemini-live-1`.
- `YUI_LIVE_MEDIA_RES`: độ phân giải khung hình, mặc định `MEDIA_RESOLUTION_MEDIUM`. Đặt `none` để bỏ.
- `YUI_LIVE_OUTPUT=TEXT`: yêu cầu model trả lời bằng chữ thay vì tiếng.
- `YUI_STT_DEBUG=1`: in mọi tin nhắn từ máy chủ ra stderr.
