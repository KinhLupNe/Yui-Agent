# Hướng dẫn test giai đoạn 3: mắt và hình vẽ

Giai đoạn 3 cho Yui **nhìn màn hình** (chụp, gửi ảnh cho model, bấm theo ảnh) và **vẽ lên màn hình** (khung, mũi tên, bước đánh số, chỉ chỗ). Thư mục code trên máy bạn: `D:\Project\YuiAgent\yui-pr1`.

## 0. Chuẩn bị

Nếu `yui.exe` đã được build sẵn trên máy (thư mục `target\release` có `yui.exe` mới), bỏ qua phần build, chỉ cần mở Notepad như bên dưới.

Muốn build lại thì chạy trong thư mục code, **giữ nguyên nhánh đang đứng** (đừng chuyển sang `main` khi PR giai đoạn 3 chưa merge, vì `main` lúc đó vẫn là giai đoạn 2):

```powershell
cd D:\Project\YuiAgent\yui-pr1
git pull
cargo build --release
```

**Bắt buộc:** mở Notepad với file thử trước khi chạy các lệnh bên dưới, nếu không sẽ báo "không thấy cửa sổ nào khớp "thu"":

```powershell
if (!(Test-Path $env:TEMP\thu.txt)) { New-Item $env:TEMP\thu.txt | Out-Null }; notepad $env:TEMP\thu.txt
```

File nằm trong thư mục TEMP nên không lẫn vào repo. Để cửa sổ này mở suốt lúc thử. Các lệnh bên dưới dùng `--target thu` để nhắm đúng cửa sổ đó.

## Thử nhanh trong app (thanh lệnh Yui)

Cách thử chính: dùng app y như người dùng thật, không cần gõ lệnh trong PowerShell. App chỉ nhận lời nói thường; các lệnh vẽ như `box`, `arrow` là thứ Yui tự viết ra, bạn không gõ chúng trong app.

Mở tab Notepad thử ở trên, bấm vào nó, rồi bấm **Ctrl+Alt+Y** và gõ từng câu:

| # | Gõ vào thanh | Đạt khi |
|---|---|---|
| 1 | `chỉ cho tôi nút đóng cửa sổ` | Con trỏ ảo bay tới nút X và khoanh lại, **không bấm gì**. Thanh báo "Yui đang chỉ cho bạn · Esc để tắt hình". Bấm Esc thì hình tắt |
| 2 | `hướng dẫn tôi lưu file này` | Hiện các bước đánh số 1, 2 trên menu File và mục Save (hoặc chỉ phím Ctrl+S), không bấm thật |
| 3 | `viết một câu chào buổi tối` | Chữ hiện trong Notepad sau vài giây |
| 4 | `bấm vào menu Edit` | Menu Edit mở ra (Yui nhìn ảnh màn hình để tìm) |
| 5 | Trong lúc Yui đang nghĩ (trước khi nó bấm), bạn dùng chuột ở cửa sổ khác | Yui **không** tạm dừng; nó chỉ tạm dừng nếu bạn đụng chuột đúng lúc nó đang bấm hay gõ |

Mỗi câu cần model nên mất vài giây. Nếu thanh báo khóa hết lượt thì xem mục 6.

Phần bên dưới là test từng bộ phận bằng PowerShell, chỉ cần khi một câu ở trên không đạt.

## 1. Test tự động (vài giây)

```powershell
cargo test --workspace
powershell -ExecutionPolicy Bypass -File scripts\thu-nhanh.ps1 -NoBuild
```

Đạt khi test không có `FAILED` và script in **"Tất cả N bước OK."**

## 2. Mắt: Yui chụp được màn hình

```powershell
target\release\yui.exe shot anh.jpg --target thu
start anh.jpg
```

| Đạt khi |
|---|
| In ra dòng "Đã lưu anh.jpg: 1280x... px" |
| Ảnh là cả màn hình đang có Notepad, chữ đọc được |
| Trong ảnh **không có** con trỏ tím, viên thuốc hay hình vẽ của Yui |
| Cuối dòng ghi "chụp bằng DXGI" hoặc "chụp bằng GDI". Máy có 2 card đồ họa (như laptop của bạn) dùng GDI, vẫn đạt |

## 3. Vẽ: mọi loại hình

```powershell
target\release\yui.exe run examples\ve-thu.yui --target thu
```

Đạt khi trên màn hình hiện: khung có nhãn, vòng tròn đỏ, đường xanh lá, mũi tên cong có nhãn, hai huy hiệu bước 1 và 2, nhãn vàng, ô kính có chữ, nét bút zigzag, và con trỏ Yui bay tới giữa màn hình rồi khoanh chỗ đó.

- Hình hiện dần (khoảng 0,15 giây), **chuột thật không bị đụng tới**, bạn vẫn dùng chuột bình thường.
- Bấm **Esc**: hình mờ dần rồi tắt. Không bấm gì thì tự tắt sau 30 giây.
- Chụp màn hình bằng Win+Shift+S lúc hình đang hiện: hình của Yui **không có** trong ảnh chụp (Yui ẩn khỏi ảnh chụp, đúng thiết kế).

Thử lẻ từng lệnh (trong PowerShell, chữ bên trong lệnh để trong ngoặc đơn '...'):

```powershell
target\release\yui.exe do "box 100 100 300 80 'thử khung'" --target thu
target\release\yui.exe do "arrow 900 100 640 360 'đây nè' red" --target thu
```

## 4. Chỉ đường (Guide mode) bằng lời

Dùng thanh lệnh (Ctrl+Alt+Y) hoặc dòng lệnh:

```powershell
target\release\yui.exe ask "chỉ cho tôi nút đóng cửa sổ ở đâu" --target thu
target\release\yui.exe ask "hướng dẫn tôi cách lưu file này" --target thu
```

Đạt khi Yui **không bấm gì**, chỉ khoanh hoặc chỉ vào đúng chỗ (nút X góc trên phải; menu Tệp rồi Lưu), có thể đánh số bước. Esc để tắt hình.

## 5. Bấm theo ảnh rồi hút về phần tử

```powershell
target\release\yui.exe table --target thu
```

Chọn một nút nhỏ trong bảng (ví dụ menu Tệp, dòng có `@x,y wxh`), lấy một điểm **gần mép** nút đó, rồi:

```powershell
target\release\yui.exe do "move X,Y" --target thu
```

Đạt khi dòng kết quả có **"hút về #N"** và chuột dừng ở **giữa** nút đó, không phải ở mép.

## 6. Model nhìn ảnh

```powershell
target\release\yui.exe ask "viết một câu chào buổi tối" --target thu
```

Đạt khi chữ được gõ vào Notepad và log (`yui-log.jsonl`) không có dòng "không chụp được màn hình". Mỗi lượt gửi một ảnh khoảng 100 đến 200 KB, nên chậm hơn giai đoạn 2 một chút.

Nếu thấy "Khóa Gemini đã hết lượt miễn phí... thử lại sau khoảng X giờ": đó không phải lỗi của Yui. Gói free chỉ có khoảng 20 lượt mỗi ngày cho mỗi model. Chờ hết thời gian đó, bật thanh toán cho khóa ở aistudio.google.com, hoặc đặt khóa khác vào `GEMINI_API_KEY`. Yui nhớ model nào hết lượt và tạm bỏ qua nó đến giờ đó.

Có nhiều khóa thì đặt hết vào biến `GEMINI_API_KEYS`, cách nhau bằng dấu phẩy (mức user, không ghi vào repo):

```powershell
[Environment]::SetEnvironmentVariable("GEMINI_API_KEYS", "khoa1,khoa2,khoa3", "User")
```

Yui dùng model tốt nhất với từng khóa lần lượt; khóa nào hết lượt thì chuyển sang khóa kế, hết cả thì mới xuống model yếu hơn. Dòng "↪ ... đã dùng ..." ghi khóa bằng 6 ký tự mã hóa, không lộ khóa thật.

## 7. Gặp lỗi thì gửi gì

- Dòng lỗi trong PowerShell, và file `yui-log.jsonl` trong thư mục đang đứng (hoặc `%LOCALAPPDATA%\Yui\yui-log.jsonl` nếu chạy từ thanh lệnh).
- Nếu hình vẽ lệch chỗ: cho biết màn hình đang ở scale bao nhiêu % (Settings > Display) và có mấy màn hình.
