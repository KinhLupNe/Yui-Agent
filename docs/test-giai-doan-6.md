# Thử giai đoạn 6: vẽ mở rộng và bảng vẽ

Cứ mở Yui như thường ngày rồi làm theo các bước dưới. Mọi thứ làm ngay trong app, bằng giọng nói hoặc gõ vào thanh Yui.

Nếu muốn xem Yui làm gì ở từng bước, bấm chuột phải vào icon Yui ở khay hệ thống và chọn **Xem nhật ký luồng**.

## A. Vẽ thêm trên màn hình

1. **Bút tô nền.** Mở một trang có nhiều chữ, ví dụ một bài báo. Nói: *"tô vàng dòng tiêu đề"*.
   - Đúng: một vệt vàng trong suốt nằm dọc theo dòng tiêu đề, vẫn đọc được chữ bên dưới. Yui không bấm gì.
2. **Ghim nhãn.** Nói: *"ghim chữ 'bấm vào đây' vào nút tìm kiếm"*.
   - Đúng: một chấm tròn nằm trên nút, cạnh đó là nhãn "bấm vào đây" nối với chấm bằng một vạch ngắn.
3. **Tẩy theo đường quét.** Nhờ Yui vẽ vài nét: *"vẽ ba gạch chân dưới ba dòng đầu"*. Sau đó nói: *"tẩy gạch ở giữa đi"*.
   - Đúng: chỉ nét ở giữa biến mất, hai nét kia còn nguyên.
4. **Khoanh chọn rồi chép, dán.** Nhờ Yui vẽ một mũi tên và một nhãn. Sau đó nói: *"chép cái mũi tên với nhãn đó sang bên phải"*.
   - Đúng: Yui khoanh vùng quanh hai hình, chép rồi dán một bản giống hệt ở bên phải. Bản cũ vẫn còn.
   - Nói *"cắt"* thay cho *"chép"* thì bản cũ biến mất.

Hình vẽ trên màn hình vẫn tự mờ sau khoảng 20 giây, như trước.

## B. Bảng vẽ riêng

1. **Mở bảng.** Bấm chuột phải vào icon Yui ở khay hệ thống, chọn **Mở bảng vẽ**. Hoặc nói *"mở bảng vẽ"*.
   - Đúng: một cửa sổ "Yui: bảng vẽ" hiện ra, nền tối. Trên cùng có thanh công cụ: Bút, Tô nền, Tẩy, Khoanh chọn, Dán, Chép, Cắt, các ô màu, Mới, Xoá hết, Mở bảng, Lưu.
2. **Tự vẽ bằng chuột.**
   - Chọn **Bút**, chọn màu đỏ, kéo chuột vẽ một vòng.
   - Chọn **Tô nền**, kéo một vệt ngang.
   - Đúng: nét hiện ngay khi bạn kéo và giữ nguyên khi thả chuột (không mờ dần như trên màn hình). Dòng dưới cùng ghi số hình.
3. **Tẩy bằng chuột.** Chọn **Tẩy** rồi kéo một đường cắt ngang nét đỏ.
   - Đúng: nét đỏ biến mất, vệt tô nền còn nguyên. Dòng dưới cùng ghi "đã tẩy @…".
4. **Khoanh, chép, dán bằng chuột.**
   - Vẽ vài nét, chọn **Khoanh chọn**, kéo một vòng bao quanh các nét đó. Dòng dưới cùng ghi "đã chọn @…".
   - Bấm **Chép**, rồi bấm vào một chỗ trống trên bảng.
   - Đúng: bản chép hiện ở chỗ vừa bấm. Có thể dùng Ctrl+C, Ctrl+X, Ctrl+V và phím Delete.
5. **Yui vẽ lên bảng.** Khi bảng đang mở, nói: *"vẽ sơ đồ ba bước làm bánh mì lên bảng"*.
   - Đúng: Yui vẽ các ô, mũi tên, số bước và chữ **bên trong cửa sổ bảng vẽ**, không vẽ lên app khác.
   - Bạn vẽ thêm bằng chuột rồi nói *"xoá mũi tên cuối"* thì Yui xoá đúng hình đó.
6. **Lưu và mở lại.**
   - Bấm **Ctrl+Shift+S** (hoặc nút Lưu), gõ tên "Thử 1", bấm Lưu.
   - Bấm **Mới**: bảng trống.
   - Mở ô **Mở bảng…**, chọn "Thử 1".
   - Đúng: mọi nét hiện lại đúng như lúc lưu.
   - Cũng nói được: *"lưu bảng tên Thử 2"*, *"mở lại bảng Thử 1"*.
   - File nằm ở `Documents\Yui\Boards`. Mỗi file là chữ thường, mỗi dòng một hình, mở bằng Notepad đọc được.
7. **Đóng bảng.** Đóng cửa sổ bảng vẽ, rồi nhờ Yui vẽ lên bảng.
   - Đúng: Yui nói bảng chưa mở (hoặc tự mở lại) chứ không vẽ lung tung lên màn hình.

## Nếu có gì sai

Mở **Xem nhật ký luồng**, tìm chữ `bảng vẽ` hoặc `lỗi`, rồi chụp màn hình gửi lại. Nhật ký ghi rõ mỗi dòng Yui vẽ: dòng gốc, toạ độ sau khi đổi, và kết quả.

## Phụ lục cho dev

- Lõi: `crates/yui-core/src/draw.rs` (marker, pin, `Edit`: eraser/select/copy/cut/paste) và `crates/yui-core/src/board.rs` (bảng, file `.yuiboard`, vẽ bằng cùng bộ render).
- Bảng nằm trong `yui-bar` (`apps/yui-bar/src/board.rs`, `ui/board.*`). Yui Live gửi dòng `B draw ...` theo px màn hình. Thanh đổi sang đơn vị bảng (1600×1000), rồi trả `boardstate` cho yui.exe để model biết trên bảng có gì.
- Test: `cargo test -p yui-core board phase6`.
