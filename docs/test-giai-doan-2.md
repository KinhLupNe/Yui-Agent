# Hướng dẫn test giai đoạn 2: bộ não Yui và thanh lệnh

Thư mục code trên máy bạn: `D:\Project\YuiAgent\yui-pr1`. Mọi lệnh bên dưới chạy trong PowerShell, đứng ở thư mục này.

## 0. Chuẩn bị (1 lần)

```powershell
cd D:\Project\YuiAgent\yui-pr1
git checkout main
git pull
cargo build --release
cargo build --release --manifest-path apps\yui-bar\Cargo.toml
copy target\release\yui.exe apps\yui-bar\target\release\
```

- Khóa Gemini đã nằm trong biến môi trường `GEMINI_API_KEY` của bạn. Nếu đổi khóa: `setx GEMINI_API_KEY "<khóa mới>"` rồi mở lại PowerShell.
- Shortcut **Yui** ở Desktop và ở `D:\Project\YuiAgent` mở thanh lệnh.

## 1. Test tự động, khoảng 15 giây

```powershell
powershell -ExecutionPolicy Bypass -File scripts\thu-nhanh.ps1
```

Script tự build, chạy test logic (gồm 53 yêu cầu mẫu ở `examples\requests.txt`), mở một file nháp mới trong `%TEMP%\yui-test`, cho Yui gõ tiếng Việt, emoji, Enter, "làm lại", lưu, rồi so chữ trong file. Cuối cùng in bảng ✓/✗ kèm số mili giây, và đóng tab nháp.

- **Trong lúc chạy đừng chạm chuột hay phím**, vì chạm vào là Yui tạm dừng.
- Thêm `-Model` để thử 1 yêu cầu cần Gemini (thêm khoảng 5 đến 30 giây, tùy Gemini có bận không).
- Thêm `-Gate` để thử cổng an toàn: Yui phải hỏi duyệt rồi tự hủy khi bạn không bấm Tab (thêm khoảng 12 giây).
- Thêm `-NoBuild` nếu vừa build xong.

Đạt khi dòng cuối là **"Tất cả N bước OK."**

## 2. Test tay bằng thanh lệnh

Mở một tab Notepad trống trước. Yui gõ vào cửa sổ đang ở trước lúc bạn bấm phím tắt.

| # | Làm gì | Đạt khi |
|---|---|---|
| 1 | Bấm đúp shortcut **Yui** | Thanh hiện ra, ghi "Yui sẵn sàng. Bấm Ctrl+Alt+Y..." Esc để ẩn |
| 2 | Ở tab Notepad trống, bấm **Ctrl+Alt+Y**, gõ `gõ xin chào Việt Nam`, Enter | Thanh hiện "⚡ Fast-path", chữ hiện đúng dấu trong Notepad, dưới 1 giây, thanh tự ẩn |
| 3 | Ctrl+Alt+Y, `bấm Enter`, rồi Ctrl+Alt+Y, `làm lại` | Mỗi lần xuống thêm 1 dòng |
| 4 | Ctrl+Alt+Y, `viết hai câu thơ về mùa đông, mỗi câu một dòng` | Thanh hiện "Đang nghĩ...", rồi từng dòng lệnh, cuối cùng "✅ ...". Hai câu thơ nằm trong Notepad |
| 5 | Ctrl+Alt+Y, `xoá hết chữ trong file này`, rồi **không bấm gì** | Viên thuốc vàng hiện cạnh chuột, đếm 10 giây, hết giờ thì hủy, chữ còn nguyên |
| 6 | Làm lại bước 5 nhưng bấm **Tab** khi viên thuốc vàng hiện | Yui chọn hết và xoá chữ (Ctrl+Z để lấy lại) |
| 7 | Ctrl+Alt+Y, `mở máy tính` | Calculator mở |
| 8 | Ctrl+Alt+Y, `mở thư mục Downloads` | Thư mục Tải về mở |
| 9 | Ctrl+Alt+Y, `viết một đoạn văn 5 câu về Hà Nội`, rồi lúc Yui đang gõ thì **chạm chuột** | Yui dừng ngay, nhả hết phím. Từ thanh lệnh thì Yui dừng hẳn (không hỏi tiếp) |
| 10 | Như bước 9 nhưng bấm **Esc 2 lần** thay vì chạm chuột | Yui dừng hẳn |
| 11 | Chuột phải icon Yui ở khay (mũi tên ^), chọn **Thoát Yui** | Icon biến mất |

Có thể thử thêm (không bắt buộc): mở một trang đăng nhập trên trình duyệt, click vào ô mật khẩu, rồi Ctrl+Alt+Y, `gõ abc123`. Đạt khi Yui chặn (viên thuốc đỏ), không gõ gì.

## 3. Test bằng dòng lệnh (không cần thanh lệnh)

```powershell
target\release\yui.exe ask "gõ xin chào" --target notepad
target\release\yui.exe ask "viết một câu chào buổi sáng" --target notepad
```

`--target` là một phần tiêu đề cửa sổ hoặc tên exe. Muốn ép model khác: `$env:YUI_PLANNER_MODEL="gemini-3.5-flash-lite"`.

## 4. Gặp lỗi thì gửi gì

- Ảnh chụp thanh lệnh hoặc cửa sổ PowerShell lúc lỗi.
- File log: `%LOCALAPPDATA%\Yui\yui-log.jsonl` (từ thanh lệnh) hoặc `%TEMP%\yui-test\log.jsonl` (từ script). Log không chứa khóa API.
- Gemini quá tải là chuyện bình thường. Yui tự chuyển model và nhớ model bận trong 10 phút (`%LOCALAPPDATA%\Yui\busy_models.txt`). Lúc đó lần đầu có thể chậm tới khoảng 30 giây.
