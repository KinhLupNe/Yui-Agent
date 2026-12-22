# Thử vòng làm việc: gọi tên, đo chỗ, làm, nhìn lại

Gemini chỉ gọi tên thứ cần làm ("nút Lưu", "dòng tiêu đề"). Yui tự đo chỗ của nó: hỏi tên nút từ app, rồi tìm dòng chữ trong app, sau cùng mới nhìn ảnh. Mọi bước dưới đây làm trong app: mở Yui, bấm Ctrl+Alt+Y rồi nói (hoặc gõ vào thanh Yui).

## 1. Tô đúng dòng tiêu đề (5 app)
Làm lần lượt với một trang báo trong Chrome, một trang trong Edge, một file Word, một file PDF và Notepad.
1. Nói: "tô vàng dòng tiêu đề".
2. Đúng khi: màu vàng phủ kín đúng dòng tiêu đề, từ chữ đầu tới chữ cuối. Tiêu đề dài hai dòng thì cả hai dòng đều được tô. Không dính dòng trên hay dòng dưới.
3. Nói: "tô xanh câu ..." và đọc một câu có trên màn hình. Đúng khi câu đó được tô.

## 2. Dời cửa sổ và bảng vẽ
1. Mở một tài liệu, nói: "mở bảng vẽ".
2. Nói: "kéo bảng vẽ sang một bên cho đỡ che". Đúng khi: bảng trượt sang bên ít che tài liệu nhất và nhỏ lại nếu nó quá rộng. Chuột của bạn không bị giành.
3. Nói: "vẽ một hình tròn lên bảng". Đúng khi: hình nằm trên giấy ở chỗ mới.
4. Nói: "để Chrome nửa trái, Word nửa phải", rồi "phóng to Chrome", rồi "thu nhỏ Word".
5. Nói: "đóng bảng vẽ". Đúng khi: bảng đóng một lần là xong.

## 3. Khoanh, mũi tên, nhãn
1. Nói: "khoanh nút ... rồi chỉ mũi tên vào nó". Đúng khi: vòng ôm sát nút, mũi tên dừng ở mép nút, không đè lên chữ.

## 4. Nói thêm khi Yui đang làm
1. Nói: "mở Notepad rồi gõ một đoạn giới thiệu về Hà Nội". Trong lúc Yui làm, nói: "xong thì cho mình biết nhé".
2. Đúng khi: Yui đợi bạn nói hết câu rồi làm tiếp, không bỏ dở.
3. Làm lại, lần này chen: "không phải, gõ về Huế". Đúng khi: Yui dừng phần chưa làm rồi làm theo ý mới.
4. Làm lại, chen: "dừng". Đúng khi: Yui dừng ngay.

## 5. Tự nhìn lại
1. Nói: "bấm vào menu Tệp trong Notepad".
2. Đúng khi: kết quả có dòng "kiểm tra lại: đạt". Nếu menu không mở, Yui phải nói là chưa được, không được báo xong.

## 6. Menu nhiều bước
1. Trong Notepad, nói: "vào Tệp, chọn Lưu thành, đặt tên là thu-1".
2. Đúng khi: Yui tìm "Lưu thành" sau khi menu đã mở, và "ô Tên tệp" sau khi hộp thoại đã mở.

## Nếu sai
Gửi file nhật ký mới nhất trong `%LOCALAPPDATA%\Yui\logs`. Các dòng "theo tên từ app", "đo khung thật trong hộp của ảnh" và "đã định vị" cho biết Yui tìm bằng cách nào và ở đâu.

## Phụ lục cho dev
- `yui_core::aim`: tách lời gọi thành loại, tên, vị trí; chấm điểm tên; khớp hộp của ảnh với khung thật.
- `yui_core::anchor`: đổi một dòng vẽ có tên thành hình bám khung thật.
- `yui_core::place`: các chỗ đặt cửa sổ và cách tìm cửa sổ theo tên.
- `yui_win::names`: đọc UI Automation ở luồng riêng, tối đa 900 ms, để app chậm không giữ tay của Yui.
