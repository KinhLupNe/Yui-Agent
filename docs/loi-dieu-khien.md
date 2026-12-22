# Lõi điều khiển của Yui

Một khối duy nhất quyết định việc gì được làm, làm tới đâu và báo lại gì. Live và giả live chỉ đổi lời nói thành yêu cầu, đổi lời gọi tool thành lệnh. Code nằm ở `yui_core::work` (logic thuần, thử được trên mọi hệ điều hành); Windows chỉ là một cách cài đặt của `World`.

## Vì sao làm lại
Ba thiếu sót của lõi cũ sinh ra gần hết lỗi:
1. Không nơi nào giữ "việc đang làm": lệnh không gắn với yêu cầu nào nên bị làm lặp hoặc bị bỏ oan.
2. Ba nguồn sự thật cãi nhau: app, ảnh, và một model thứ hai chấm ảnh.
3. Lệnh là "gửi phím chuột" chứ không phải "đạt một trạng thái", nên chạy hai lần là hỏng.

## A. Cảnh
- Phần nhẹ, đọc ở mỗi bước: cửa sổ và hộp thoại đang ở trước, thứ đang có con trỏ.
- Cây tên của app chỉ đọc khi cần tìm (Excel mất khoảng 290 ms mỗi lần).
- Thứ tự tin: app, rồi ảnh. Ảnh không bao giờ phủ định điều app nói. Ảnh chỉ dùng để tìm thứ app không đặt tên, và chỉ bấm khi hai lượt nhìn đồng ý.

## B. Sổ việc (`ledger`)
- Mỗi câu của người dùng là một **yêu cầu** có số, và **số lần sửa ý**. Mỗi lệnh thuộc một yêu cầu ở một lần sửa.
- Mỗi lúc chỉ một lệnh chạy. Đợi lâu không phải lý do để bỏ.
- Lệnh trùng trong cùng yêu cầu: đang đợi hoặc đang chạy thì dùng chung một biên nhận, xong rồi thì trả biên nhận cũ. Ngoại lệ: lệnh vốn lặp (cuộn, phím, bấm nút như "Tiếp") được làm lại nếu model gọi **sau khi** đã nhận biên nhận.
- Lời nói có bốn loại: yêu cầu mới; việc thêm (việc cũ vẫn chạy); lời sửa (phần chưa làm của ý cũ bị huỷ, có biên nhận); dừng (huỷ hết, khoá tới yêu cầu mới). Tiếng ừ à không đổi gì.
- Lệnh dùng số chỉ nhận khi nó dựa trên hình chụp **sau** lúc thao tác gần nhất kết thúc. Lệnh gọi tên thì tìm lại khi tới lượt.
- Không lời gọi nào biến mất: mỗi lời gọi có đúng một biên nhận.

## C. Hành động là đích (`deed`)
Mỗi hành động biết đích của nó đọc ở đâu. Đã đạt thì không làm gì; làm lại bao nhiêu lần cũng ra một kết quả.

| Hành động | Đích |
|---|---|
| Chọn ô, tab, mục | app báo thứ đó đang được chọn |
| Nhập vào ô lưới | ô có đúng giá trị, sau bước chốt (Enter) |
| Nhập vào ô một dòng | ô có đúng chữ, thay chữ cũ |
| Gõ nối vào văn bản | có thêm đúng đoạn đó; bị ngắt thì chỉ gõ phần thiếu |
| Điền vùng nhiều ô | cả vùng khớp, chỉ sửa ô sai |
| Bật, tắt | trạng thái của công tắc |
| Bấm nút một lần (Gửi, Lưu, OK) | có thay đổi app báo được; **không bao giờ tự bấm lại** |

Trước mỗi thao tác có ba cửa, mỗi cửa một lý do từ chối riêng:
1. Có được phép không (viên xác nhận, ô mật khẩu, cửa sổ quản trị).
2. Cảnh và đích còn đúng không: đọc lại khung ngay trước khi nhấn; thứ đó dời đi thì tìm lại một lần.
3. Windows đã nhận sự kiện chưa (hook thấy đúng sự kiện mang thẻ của Yui).

Từ chối ở cửa 1, 2 là **chưa chạm gì**. Không có xác nhận ở cửa 3 là **không rõ**, có thể đã có hiệu lực.

Khi gõ, nơi nhận chữ bị khoá: cửa sổ hoặc con trỏ đổi thì ngừng, ghi đã gõ tới ký tự nào.

Người dùng chạm chuột chỉ ngắt việc đang cần chuột, gõ phím chỉ ngắt việc đang cần bàn phím. Vẽ và chờ thì chạy tiếp.

## D. Ba kết quả
- **ĐẠT**: kèm bằng chứng đọc từ app.
- **KHÔNG LÀM ĐƯỢC**: lý do, đã chạm gì chưa, tên gần nhất.
- **KHÔNG RÕ**: app không cho đọc. Hình mới được gửi để chính model đang lái tự nhìn.

Lô nhiều dòng: một dòng hỏng thì bỏ các dòng sau, nhả mọi phím và nút Yui giữ, biên nhận chia ba nhóm: đã làm, chưa làm, chưa rõ.

## E. Đo
Mỗi thao tác ghi hai số: từ lúc chụp hình tới lúc bấm, và từ lúc có yêu cầu tới lúc xác nhận xong.

## F. Test
- `work::fake` là một app giả có lưới (giữ chữ chưa chốt như Excel), ô nhập, nút, công tắc, hộp thoại, độ trễ, thứ biến mất.
- Diễn lại chuỗi lỗi đã gặp (lệnh lặp trong hàng, bấm lại khi chưa chốt, thứ cần bấm đã mất, dừng).
- Hàng nghìn chuỗi ngẫu nhiên: lặp, trễ, đổi ý, dừng, nút biến mất, người dùng chạm chuột. Luật luôn đúng: không gõ hai lần; không bấm thứ không được yêu cầu; không lệnh nào chạm máy sau khi dừng; mỗi lời gọi đúng một biên nhận; không báo ĐẠT khi app nói khác.

## Nằm ở đâu
- `yui-core/src/work/`: `ledger.rs` (sổ việc), `deed.rs` (hành động và đích), `mod.rs` (Cảnh và `World`), `fake.rs` và `replay.rs` (app giả, bài thử).
- `yui-win/src/touch.rs`: từng cú bấm, phím, đoạn chữ; nhìn lại ngay trước khi chạm và chờ hook xác nhận.
- `yui-cli/src/world.rs`: Windows đóng vai `World`. `hands.rs`: tìm chỗ theo tên, vẽ, soi. `live.rs`: chỉ nói chuyện, không giữ trạng thái việc.
- Chạy lâu: `YUI_TALKS=100000 cargo test --release -p yui-core --lib thousands`. Xem một chuỗi: `YUI_SEED=101 cargo test -p yui-core --lib thousands`.

## Nguồn ý tưởng, nói cho đúng
Lấy từ tài liệu về Skydive: lệnh gắn với việc và khung hình, một nơi giữ quyền điều khiển, biên nhận kèm hình mới cho chính model đang lái, hỏng thì dừng, không lặp mù. Tài liệu **không** chứng minh Skydive đọc kết quả từ app hay có bộ hậu kiểm chung. Phần "đích đọc từ app" là thiết kế riêng của Yui, vì model nhìn của Yui yếu hơn.

## Chưa đo
Excel có báo đúng ô đang chọn qua UI Automation không. Chưa đo thì lõi coi là không rõ, không báo ĐẠT chỉ vì đã bấm.
