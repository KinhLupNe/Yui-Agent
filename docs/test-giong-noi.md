# Thử phần nghe giọng nói: nói lệnh cho Yui

Giờ bạn nói được với Yui. Mic luôn mở sẵn. Khi thanh lệnh mở, hoặc khi Yui đang làm, Yui nghe bạn nói: chữ hiện dần trong ô khi bạn còn đang nói, và bạn ngừng khoảng một giây là câu tự được gửi. Đang lúc Yui làm, bạn nói chen vào là Yui dừng lại ngay, rồi làm theo câu mới.

Yui vẫn chưa nói thành tiếng: lời của Yui vẫn hiện bằng chữ như giai đoạn 4.

Toàn bộ phần thử làm trong app.

## Chuẩn bị

- Thoát Yui đang chạy: chuột phải vào icon Yui ở khay hệ thống (góc phải taskbar), chọn **Thoát Yui**. Sau đó mở lại Yui bằng shortcut ở Desktop.
- Cần có micro: mic của laptop, tai nghe có mic hoặc webcam đều được. Nếu Windows hỏi quyền dùng micro thì bấm cho phép.
- Bấm **Ctrl+Alt+Y**. Bên trái ô nhập giờ có **4 cột sóng âm** thay cho chấm hồng, và bên phải có **nút micro**.

## Các bước thử

| # | Làm gì | Đạt khi |
|---|---|---|
| 1 | Bấm **Ctrl+Alt+Y** rồi nói "alo alo" | 4 cột nhún theo giọng bạn và chuyển sang màu hồng khi bạn nói. Khi bạn im lặng, các cột nằm thấp và đứng yên. |
| 2 | Bấm **Ctrl+Alt+Y** rồi nói "mở notepad" | Chữ hiện dần trong ô khi bạn còn đang nói. Bạn ngừng nói khoảng 1 giây thì câu tự gửi, rồi Yui mở Notepad. |
| 3 | Ở Notepad (tab trống, Ctrl+N), bấm **Ctrl+Alt+Y** rồi nói "viết một đoạn văn dài về mùa xuân". Trong lúc Yui đang gõ, nói "**dừng lại**" | Yui dừng gõ ngay, và thanh hiện "■ Đã dừng theo lời bạn". |
| 4 | Bấm **Ctrl+Alt+Y** rồi nói "mở Edge". Trong lúc Yui đang làm, nói "**à không, mở máy tính bỏ túi**" | Yui bỏ việc cũ. Thanh hiện "↪ Làm theo câu mới..." rồi Yui mở Calculator. |
| 5 | Bấm **Ctrl+Alt+Y** rồi gõ tay vài chữ, trong lúc đó nói chuyện với người bên cạnh | Chữ bạn gõ giữ nguyên, không bị lời nói ghi đè. Bấm Enter thì Yui làm theo chữ bạn gõ. |
| 6 | Bấm **Ctrl+Alt+Y**, ho một tiếng hoặc gõ nhẹ lên bàn | Không có gì được gửi đi. |
| 7 | Bấm **nút micro** bên phải thanh | Sóng âm biến mất và chấm hồng hiện lại. Lúc này Yui không nghe nữa. Bấm lại nút để bật. Bạn cũng có thể bật hoặc tắt từ khay: chuột phải icon Yui, chọn **Nghe giọng nói**. |

Mẹo: nói như nói với người, không cần chậm. Tên app tiếng Anh (Chrome, Notepad, Excel, Zalo...) Yui nghe đúng.

## Nếu thanh báo lỗi

- **"🎤 micro: không có micro"**: máy chưa có micro, hoặc micro đang bị tắt trong Windows. Mở Settings, vào Privacy & security, chọn Microphone, rồi bật "Let desktop apps access your microphone".
- **"ℹ không dùng được nghe trực tiếp... chuyển sang nghe cả câu rồi chép"**: vẫn dùng được, chỉ là chữ không hiện dần nữa. Bạn nói xong thì chữ hiện cả câu một lần, chậm hơn khoảng 1 giây.
- **Nói mà cột sóng âm không nhún**: có thể Windows đang dùng micro khác. Chuột phải icon loa ở taskbar, chọn Sound settings, rồi chọn đúng micro ở mục Input.
- **Lỗi khác**: chụp thanh lệnh bằng điện thoại rồi gửi mình, kèm file `%LOCALAPPDATA%\Yui\yui-log.jsonl`.

---

## Phụ lục cho dev: chỉ dùng khi app không chạy được

Chạy trong PowerShell ở thư mục `D:\Project\YuiAgent\yui-pr1`:

```powershell
target\release\yui.exe listen            # nói một câu, in chữ nghe được
target\release\yui.exe listen --keep     # nghe tiếp nhiều câu
target\release\yui.exe listen file.wav   # nghe từ file WAV 16 kHz mono 16 bit
```

Biến môi trường:

- `YUI_VOICE=0`: Yui mở lên với chức năng nghe đang tắt.
- `YUI_STT_MODE=batch`: bỏ nghe trực tiếp, chỉ gửi cả câu sau khi nói xong.
- `YUI_STT_MODEL`: đổi model nghe trực tiếp (mặc định `gemini-3.5-transcribe-live`).
- `YUI_VOICE_LANG`: mã ngôn ngữ, mặc định `vi-VN`. Để trống thì model tự nhận ngôn ngữ.
