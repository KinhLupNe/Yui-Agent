# Yui-Agent

Yui là app Windows: bạn nói hoặc gõ yêu cầu, Yui làm trên máy. Repo đã có **giai đoạn 1 "tay"** (chuột, phím, đọc giao diện) và **giai đoạn 2 "não"**: lệnh `yui ask` hiểu yêu cầu tiếng Việt, dùng luật nhanh khi có thể, còn lại gọi model Gemini lập kế hoạch và làm từng bước, có cổng an toàn hỏi duyệt hoặc chặn. Chưa có giọng nói và chụp màn hình.

## Cấu trúc

| Crate | Nội dung | Chạy ở đâu |
|---|---|---|
| `crates/yui-core` | Logic thuần: ngữ pháp lệnh, toán chuột (Fitts + lò xo), quy đổi tọa độ và DPI, bảng `#N`, vòng xác minh, nhịp gõ, log JSONL, hình con trỏ Yui | Mọi hệ điều hành, `cargo test -p yui-core` |
| `crates/yui-win` | Gọi Windows: chuột bay 120 Hz bằng SendInput, gõ Unicode, DPI, hook giành quyền, hàm thu dọn duy nhất, UI Automation, lớp con trỏ Yui | Chỉ Windows |
| `crates/yui-brain` | Prompt cho planner và decider, gọi Gemini REST (stream SSE) | Mọi hệ điều hành |
| `apps/yui-bar` | Thanh lệnh (Tauri): phím tắt mở, Enter giao cho `yui ask` | Windows, workspace riêng |
| `crates/yui-cli` | Lệnh `yui` | Windows (riêng `yui check` chạy mọi nơi) |

## Build

Cần Rust 1.88 trở lên.

```powershell
cargo build --release
target\release\yui.exe --help
```

Mỗi lần đẩy code, GitHub Actions build trên `windows-latest` và đính kèm `yui.exe` ở mục Artifacts của lần chạy.

## Dùng thử

```powershell
# Mở Notepad trước, rồi:
yui table --target notepad                 # bảng #N của Notepad
yui do "click #3" --target notepad         # chạy một lệnh
yui run examples\notepad-demo.yui --target notepad
yui pos                                    # vị trí chuột, pixel vật lý và pixel trên ảnh
```

Không có `--target` thì Yui chờ 3 giây để bạn chuyển sang cửa sổ cần điều khiển.

Trong lúc Yui chạy: **chạm chuột hoặc phím là tạm dừng** (Yui nhả hết phím và nút chuột, hỏi bạn có tiếp tục không), **Esc 2 lần trong 1 giây là dừng hẳn**, Ctrl+C trong cửa sổ lệnh cũng dừng hẳn.

## Hỏi Yui (`yui ask`)

Cần khóa Gemini trong biến môi trường người dùng `GEMINI_API_KEY` (không ghi khóa vào file nào trong repo):

```powershell
setx GEMINI_API_KEY "<khóa của bạn>"     # mở lại cửa sổ lệnh sau đó
yui ask "gõ xin chào" --target notepad   # fast-path, không gọi model
yui ask "tab tiếp" --delay 3
yui ask "mở máy tính"
yui ask "viết một bài thơ ngắn về mùa đông vào notepad" --target notepad
yui ask "làm lại"                        # lặp yêu cầu trước
```

- **Fast-path**: gõ, cuộn, âm lượng, phím tắt quen (lưu, tab tiếp, quay lại...), "bấm Ctrl+S", "mở X" chạy ngay bằng luật, không cần mạng.
- Còn lại: model nhỏ (decider) chấm độ rõ, độ rủi ro và dấu hiệu lừa trong lúc planner bắt đầu viết lệnh. Mỗi dòng lệnh chạy ngay khi model viết xong dòng đó. Sau bước làm đổi màn hình, Yui đọc lại cửa sổ rồi hỏi lượt tiếp, tối đa `--max-turns` lượt (mặc định 8).
- **Cổng an toàn**: thao tác nhạy cảm (gửi, xoá, thanh toán, Alt+F4, app ngân hàng, mở cmd...) hiện viên thuốc vàng cạnh chuột, đếm 10 giây: **Tab là đồng ý**, chạm gì khác là từ chối. Trình quản lý mật khẩu và gõ vào ô mật khẩu bị chặn (viên thuốc đỏ).
- Đổi model: `YUI_PLANNER_MODEL`, `YUI_DECIDER_MODEL` (mặc định `gemini-3.8-flash` và `gemini-3.5-flash-lite`).

## Thanh lệnh (`yui-bar`)

```powershell
cargo build --release
cargo build --release --manifest-path apps\yui-bar\Cargo.toml
copy target\release\yui.exe apps\yui-bar\target\release\
apps\yui-bar\target\release\yui-bar.exe
```

- Đứng ở cửa sổ muốn Yui làm, bấm **Ctrl+Alt+Y** (hoặc bấm icon Yui ở khay; đổi phím bằng biến `YUI_BAR_HOTKEY`, phím bị app khác giữ thì Yui thử Win+Alt+Y rồi Ctrl+Shift+Y và báo phím đang dùng), gõ yêu cầu, Enter.
- Thanh lệnh trả focus cho cửa sổ đó, hiện từng bước Yui đang làm, xong thì tự ẩn. Esc 2 lần để dừng, Esc lúc đang gõ để đóng thanh.
- Thanh lệnh ẩn khỏi ảnh chụp màn hình. Icon ở khay hệ thống có mục Thoát.
- `yui-bar.exe` tìm `yui.exe` cùng thư mục, không có thì tìm trong PATH. Log ghi vào `%LOCALAPPDATA%\Yui\yui-log.jsonl`. Nhật ký luồng của Yui Live ghi vào `%LOCALAPPDATA%\Yui\logs\`, xem bằng khay Yui → Xem nhật ký luồng ([docs/nhat-ky-yui.md](docs/nhat-ky-yui.md)); mọi tính năng mới phải ghi bước của nó vào đây.

## Lệnh

```text
click [#N | X,Y | +dx,-dy] [right|middle] [double]
move  #N | X,Y | +dx,-dy
down [right|middle]      up [right|middle]
drag  <đích> <đích>
scroll [<đích>] -3       (số âm cuộn xuống)
type  [#N] "một dòng chữ"
press Ctrl+L
wait  500                (mili giây)
open  "notepad"          (app, trang web, file hoặc thư mục)
say   "câu nói"          done "tóm tắt"         confirm "việc cần duyệt"
```

- `#N`: phần tử trong bảng `#N` (UI Automation).
- `X,Y` không dấu: pixel trên ảnh 1280 px của màn hình chứa cửa sổ đích (thêm `--native` để dùng pixel vật lý 1:1).
- `+dx,-dy` có dấu ở cả hai số: dịch từ vị trí chuột, tính bằng pixel vật lý.
- `type` chỉ nhận một dòng. Muốn xuống dòng dùng `press Enter` riêng.
- File có một dòng sai cú pháp thì không chạy dòng nào. Một dòng lỗi lúc chạy thì hủy các dòng sau.

## Tùy chọn

| Tùy chọn | Ý nghĩa |
|---|---|
| `--target <tên>` | Cửa sổ đích theo một phần tiêu đề hoặc tên exe |
| `--hwnd <số>` | Cửa sổ đích theo handle (thanh lệnh dùng) |
| `--delay <giây>` | Chờ trước khi bắt đầu |
| `--speed deliberate\|balanced\|fast` | 1200, 2400 (mặc định), 4000 điểm/giây. Mức nào chuột cũng bay, không bao giờ nhảy |
| `--native` | `X,Y` là pixel vật lý |
| `--no-verify` | Bỏ vòng xác minh sau mỗi lệnh |
| `--log <file>`, `--no-log` | Log JSONL từng chặng của mỗi lệnh (mặc định `yui-log.jsonl`) |
| `--json` | `yui table` in JSON |
| `--max-turns <n>` | Số lượt tối đa của `yui ask` (mặc định 8) |

## Test

- Giai đoạn 2: [docs/test-giai-doan-2.md](docs/test-giai-doan-2.md). Test nhanh: `powershell -ExecutionPolicy Bypass -File scripts\thu-nhanh.ps1`.

## Thiết kế

Bản thiết kế đầy đủ nằm ngoài repo. Phần giai đoạn 1 là mục 11. Mã nguồn tham khảo: Freefall và Hover (đều MIT), xem `THIRD_PARTY_LICENSES`.
