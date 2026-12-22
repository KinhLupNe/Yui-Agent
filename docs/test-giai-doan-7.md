# Thử giai đoạn 7: vỏ app và khôi phục sau khi bị tắt ngang

Mở Yui như thường ngày. Mọi bước dưới đây làm trong app, trong khay hệ thống, hoặc trong Task Manager của Windows.

## A. Khay hệ thống

1. Rê chuột lên icon Yui ở khay (nếu không thấy, bấm mũi tên ^ cạnh đồng hồ).
   - Đúng: dòng chữ hiện ra cho biết Yui đang làm gì: "sẵn sàng (nói chuyện liên tục)", "đang làm việc, gửi màn hình cho Google Gemini" hoặc "tắt nghe", kèm phím mở thanh lệnh.
2. Nhờ Yui làm một việc, rồi rê chuột lên icon lần nữa trong lúc Yui làm.
   - Đúng: chữ đổi thành "đang làm việc…". Làm xong thì trở lại "sẵn sàng".
3. Bấm chuột phải vào icon.
   - Đúng: menu có Mở thanh lệnh, Nghe giọng nói, Mở bảng vẽ, Xem nhật ký luồng, **Cài đặt**, Thoát Yui.

## B. Cài đặt

Bấm chuột phải vào icon Yui và chọn **Cài đặt**.

1. **Thời gian mờ hình vẽ.** Đổi "Hình vẽ trên màn hình tự mờ sau" thành 5 giây rồi bấm **Lưu**.
   - Dòng báo hiện "Đã lưu. Phần nghe đã khởi động lại…".
   - Nhờ Yui *"khoanh tròn nút Start"*. Đúng: vòng tròn mờ đi sau khoảng 5 giây, không phải 20 giây.
   - Đặt lại 20 khi thử xong.
2. **Hiện Yui khi quay màn hình.** Tích ô này rồi bấm Lưu. Mở thanh lệnh Yui, rồi chụp màn hình bằng Win+Shift+S.
   - Đúng: thanh Yui có trong ảnh chụp.
   - Bỏ tích, Lưu, chụp lại: thanh Yui không còn trong ảnh.
3. **Mở Yui khi bật máy.** Tích ô này, Lưu. Mở Task Manager, sang mục **Startup apps**.
   - Đúng: có dòng "Yui".
   - Bỏ tích, Lưu: dòng đó biến mất (có thể phải bấm F5 trong Task Manager).
4. **Phím tắt.** Gõ phím khác, ví dụ `Ctrl+Shift+U`, rồi Lưu. Thoát Yui (chuột phải icon, Thoát Yui) và mở lại.
   - Đúng: phím mới mở được thanh lệnh. Xoá ô phím tắt rồi Lưu để Yui quay về phím mặc định.
   - Gõ một phím sai, ví dụ `abc`: Yui báo lỗi, không lưu.
5. **Khoá Gemini.** Mục này chỉ ghi "Yui tìm thấy N khoá…". Không có khoá nào hiện ra, cũng không có ô nào để gõ khoá.

## C. Khôi phục khi Yui bị tắt ngang

1. Nhờ Yui một việc vài bước, ví dụ: *"mở Máy tính, tính 12 nhân 34, rồi cộng thêm 100"*.
2. Trong lúc Yui đang làm, mở Task Manager. Ở tab **Details**, chọn `yui.exe` và bấm **End task**. Chỉ tắt `yui.exe`, để nguyên `yui-bar.exe`.
3. Chờ khoảng 3 giây.
   - Đúng: thanh Yui tự chạy lại phần nghe và hiện dòng: *"Lần trước Yui bị tắt ngang khi đang làm dở. Nói "làm tiếp"…"*.
   - Yui **không tự làm tiếp**.
4. Mở thanh lệnh và nói hoặc gõ: *"có gì dở không?"*.
   - Đúng: Yui kể ngắn việc còn dở và hỏi có làm tiếp không.
5. Nói *"làm tiếp"*.
   - Đúng: Yui nhìn màn hình trước, rồi làm nốt từ bước còn dở. Phép nhân đã làm rồi thì không làm lại từ đầu.
6. Lặp lại bước 1 và 2, nhưng lần này nói một việc mới thay vì "làm tiếp".
   - Đúng: Yui làm việc mới, không quay lại việc cũ.

Nếu có gì lạ: mở **Xem nhật ký luồng**, tìm chữ `khôi phục` hoặc `tắt ngang`, rồi chụp màn hình gửi lại.

## D. Bản cài .msi

Khi có file `Yui_0.1.0_x64_en-US.msi`, bấm đúp để cài, rồi bấm Next tới hết.

- Đúng: Start menu có Yui. Mở lên là chạy như bản đang dùng.
- File cài nằm ở `apps\yui-bar\target\release\bundle\msi\`.
- Gỡ bằng **Settings → Apps**.

## Phụ lục cho dev

- Khôi phục: `crates/yui-brain/src/memory.rs`.
  - Bảng `runs` có các cột work, pid, epoch, status (`running`/`paused`/`idle`/`dropped`) và snapshot, tối đa 7 MiB.
  - `recover()`, `claim()`, `snapshot()` và `finish()`. `guard()` chặn ghi khi epoch đã đổi.
  - `yui live` nhận lại việc dở khi khởi động và báo model bằng note `[Yui] RECOVERY`.
- Cài đặt: `apps/yui-bar/src/settings.rs` và `ui/settings.*`, lưu ở `%LOCALAPPDATA%\Yui\settings.json`.
  - Biến môi trường (`YUI_BAR_HOTKEY`, `YUI_VOICE`, `YUI_LIVE`) vẫn thắng cài đặt.
  - Khởi động cùng Windows dùng khoá `HKCU\…\Run`, tên giá trị là `Yui`.
- Bản cài: `scripts/build-msi.ps1`, cấu hình `apps/yui-bar/tauri.msi.conf.json`. Cần Tauri CLI 2: `cargo install tauri-cli --version "^2" --locked`.
- Test: `cargo test -p yui-brain memory`. Test của `settings` chạy cùng `cargo test` trong `apps/yui-bar`.
