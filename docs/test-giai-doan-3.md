# Thử giai đoạn 3: Yui nhìn màn hình và chỉ cho bạn

Toàn bộ phần thử đều làm trong app, giống như khi dùng thật. Bạn không cần mở PowerShell.

## Chuẩn bị (một lần)

- Mở app **Yui** bằng shortcut Yui ở Desktop. Biểu tượng Yui hiện ở khay hệ thống, góc dưới phải.
- Bấm **Ctrl+Alt+Y**, gõ `mở notepad` rồi Enter để có một cửa sổ Notepad cho Yui làm việc. Nếu Notepad mở ra tab có ghi chú thật của bạn, bấm Ctrl+N để có tab trống.

Mỗi lần thử: bấm vào Notepad, bấm **Ctrl+Alt+Y**, gõ câu, rồi Enter.

## Các câu thử

| # | Gõ vào thanh | Đạt khi |
|---|---|---|
| 1 | `chỉ cho tôi nút đóng cửa sổ` | Một con trỏ ảo bay tới nút X và khoanh nút đó lại. Yui **không bấm gì**, chuột thật của bạn vẫn đứng yên. Màn hình hiện "Yui đang chỉ cho bạn · Esc để tắt hình". |
| 2 | Bấm **Esc** | Hình mờ dần rồi tắt. Nếu không bấm gì, hình tự tắt sau 30 giây. |
| 3 | `hướng dẫn tôi lưu file này` | Số 1 hiện ở menu File, kèm dòng nhắc "Bấm File". Yui không bấm gì. Khi **bạn** bấm File, số 1 tắt và số 2 hiện ở mục Save. Bấm Esc lúc nào cũng tắt hướng dẫn. |
| 4 | Lúc hình đang hiện, chụp màn hình bằng **Win+Shift+S** | Ảnh chụp **không có** hình vẽ của Yui. Yui cố ý ẩn khỏi ảnh chụp. |
| 5 | `viết một câu chào buổi tối` | Sau vài giây, một câu chào hiện trong Notepad. |
| 6 | `bấm vào menu Edit` | Menu Edit mở ra. Yui nhìn ảnh màn hình để tìm menu. |
| 6b | `mở youtube` | YouTube mở trong trình duyệt (trang web, vì máy không cài app YouTube). |
| 7 | Gõ một câu, rồi trong lúc Yui đang nghĩ thì dùng chuột ở cửa sổ khác | Yui không tạm dừng. Yui chỉ tạm dừng khi bạn đụng chuột hay phím đúng lúc nó đang bấm hoặc gõ. |
| 8 | Lúc Yui đang gõ, bạn di chuột | Yui tạm dừng ngay và nhả hết phím. |

Mỗi câu cần hỏi model nên mất khoảng 3 đến 8 giây.

## Nếu thanh báo lỗi

- **"Khóa Gemini đã hết lượt miễn phí... thử lại sau khoảng X giờ"**: đây không phải lỗi của Yui. Tất cả khóa đã hết lượt miễn phí trong ngày. Bạn có thể chờ, thêm khóa, hoặc bật thanh toán ở aistudio.google.com. Yui tự xoay vòng các khóa trong biến `GEMINI_API_KEYS`: khóa này hết lượt thì dùng khóa kế. Model nào quá tải thì Yui bỏ qua model đó.
- **Lỗi khác, hoặc hình vẽ lệch chỗ**: chụp màn hình thanh lệnh rồi gửi mình. Gửi kèm file `%LOCALAPPDATA%\Yui\yui-log.jsonl` (dán đường dẫn này vào thanh địa chỉ của Explorer để mở). Nếu hình bị lệch, cho mình biết màn hình đang để scale bao nhiêu % (Settings > Display) và bạn dùng mấy màn hình.

---

## Phụ lục cho dev: chỉ dùng khi app không chạy được

Phần này dành cho lúc cần tìm lỗi từng bộ phận. Mình sẽ nói khi nào bạn cần đến nó. Chạy trong PowerShell ở thư mục `D:\Project\YuiAgent\yui-pr1`, với một cửa sổ Notepad đang mở có chữ "thu" trong tên:

```powershell
if (!(Test-Path $env:TEMP\thu.txt)) { New-Item $env:TEMP\thu.txt | Out-Null }; notepad $env:TEMP\thu.txt
target\release\yui.exe shot anh.jpg --target thu
target\release\yui.exe run examples\ve-thu.yui --target thu
target\release\yui.exe do "box 100 100 300 80 'thử khung'" --target thu
target\release\yui.exe ask "chỉ cho tôi nút đóng cửa sổ" --target thu
cargo test --workspace
```
