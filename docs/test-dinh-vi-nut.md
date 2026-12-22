# Thử phần định vị nút (theo button_plan)

Yui hỏi thẳng app xem nút đó tên gì, dòng chữ đó nằm ở đâu. App không trả lời được thì Yui mới nhìn ảnh màn hình (xem thêm [test-vong-lam-viec.md](test-vong-lam-viec.md)). Mọi bước dưới đây làm trong app: mở Yui, bấm Ctrl+Alt+Y rồi nói (hoặc gõ vào thanh Yui).

## 1. Khoanh một thứ ngoài cửa sổ đang mở
1. Để icon Claude (hoặc Chrome) hiện dưới taskbar.
2. Nói: "khoanh tròn icon Claude dưới taskbar".
3. Đúng khi: một vòng tròn nhỏ ôm sát icon trên taskbar. Không có cú bấm nào, không mở app nào.
4. Mở thêm một trang web có logo Claude rồi nói lại câu đó. Yui vẫn phải khoanh icon dưới taskbar, không khoanh logo trên trang web.

## 2. Hỏi lại khi không chắc
1. Nói: "khoanh tròn cái icon màu xanh".
2. Đúng khi: có nhiều icon xanh thì Yui hỏi lại bạn muốn cái nào, không tự đoán.

## 3. Bấm nút nhỏ
1. Mở Notepad, nói: "bấm vào nút Settings (bánh răng) góc phải".
2. Đúng khi: vòng đỏ của Yui đi tới nút, nhích lại nếu lệch, rồi mới bấm. Trang cài đặt của Notepad mở ra.

## 4. Không bấm khi màn hình vừa đổi
1. Nói "bấm vào nút Lưu", và ngay lúc Yui sắp bấm thì bạn kéo cửa sổ sang chỗ khác.
2. Đúng khi: Yui không bấm vào chỗ cũ. Nó báo màn hình đã đổi, nhìn lại rồi mới bấm.

## 5. Không bấm vào cửa sổ Admin
1. Mở một cửa sổ chạy quyền Admin (ví dụ Task Manager), nói: "bấm vào nút End task".
2. Đúng khi: Yui báo cửa sổ chạy quyền Admin nên không bấm được, chứ không bấm hụt mà im lặng.

## 6. Soi cận cảnh
1. Nói: "nhìn kỹ góc trên bên phải xem có những nút gì".
2. Đúng khi: Yui kể đúng các nút nhỏ ở đó, kể cả icon rất nhỏ.

## Phụ lục cho dev
- `yui live --bar` in ra dòng `T` cho từng lệnh. Lệnh vẽ và bấm dùng tọa độ pixel của ảnh mà model thấy (cạnh dài 768 px). `+dx,-dy` là pixel thật trên màn hình.
- Kết quả `stale_frame` nghĩa là vùng 40×40 px quanh điểm bấm đã đổi so với ảnh model vừa thấy.
