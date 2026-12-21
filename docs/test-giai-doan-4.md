# Thử giai đoạn 4: Yui hiện chữ lên màn hình

Giai đoạn này Yui chưa nói thành tiếng. Thay vào đó, lời Yui hiện thành chữ ở cuối màn hình, gõ ra từng chữ. Khi chỉ dẫn, Yui còn đặt được ô kính mờ, chữ to nhỏ và thẻ ghi chú tự xuống dòng.

Toàn bộ phần thử làm trong app.

## Chuẩn bị

- Mở app **Yui** bằng shortcut Yui ở Desktop.
- Bấm **Ctrl+Alt+Y**, gõ `mở notepad` rồi Enter. Nếu Notepad mở ra tab có ghi chú thật của bạn, bấm Ctrl+N để có tab trống.

Mỗi lần thử: bấm vào Notepad, bấm **Ctrl+Alt+Y**, gõ câu, rồi Enter.

## Các câu thử

| # | Gõ vào thanh | Đạt khi |
|---|---|---|
| 1 | `viết một đoạn ngắn giới thiệu bản thân` | Trước khi gõ, ở giữa cuối màn hình hiện ô kính mờ có chấm tím và chữ "Yui". Câu Yui nói hiện ra từng chữ. Ô chữ tự tắt sau vài giây. |
| 2 | `giải thích cho tôi các menu của Notepad` | Yui viết chữ hoặc thẻ ghi chú cạnh các menu. Thẻ dài tự xuống dòng, chữ đọc rõ trên cả nền sáng lẫn nền tối. Bấm Esc là tắt hết. |
| 3 | `làm một bảng tóm tắt các phím tắt của Notepad ngay trên màn hình` | Một ô kính mờ lớn hiện ra, bên trong có tiêu đề to và các dòng chữ nhỏ hơn. |
| 4 | Lúc chữ đang hiện, chụp màn hình bằng **Win+Shift+S** | Ảnh chụp **không có** chữ hay ô kính của Yui. |
| 5 | Lúc chữ đang hiện, bấm vào Notepad và gõ thử | Bạn gõ được bình thường. Chữ của Yui không chặn chuột hay bàn phím. |
| 6 | `hướng dẫn tôi lưu file này` | Vẫn như giai đoạn 3: số 1 ở File, bạn bấm File thì số 2 hiện ở Save. Lời nhắc hiện thành chữ. |

Không có câu nào sai một cách bắt buộc: model tự chọn cách hiển thị. Nếu thấy chữ nằm đè lên thanh lệnh hay thanh taskbar, hoặc bị cắt mất, chụp màn hình bằng điện thoại rồi gửi mình (Win+Shift+S không chụp được chữ của Yui).

## Nếu thanh báo lỗi

- **"Khóa Gemini đã hết lượt miễn phí..."**: tất cả khóa đã hết lượt trong ngày. Bạn có thể chờ hoặc thêm khóa.
- **Lỗi khác**: chụp thanh lệnh rồi gửi mình, kèm file `%LOCALAPPDATA%\Yui\yui-log.jsonl`.

---

## Phụ lục cho dev: chỉ dùng khi app không chạy được

Xem mọi loại hình và chữ cùng lúc, không cần model. Chạy trong PowerShell ở thư mục `D:\Project\YuiAgent\yui-pr1`, với một cửa sổ Notepad đang mở:

```powershell
target\release\yui.exe run examples\ve-thu.yui --target notepad
```

Muốn chụp được lớp vẽ để kiểm tra (chỉ khi dev): đặt `$env:YUI_OVERLAY_IN_CAPTURE="1"` trước lệnh trên.
