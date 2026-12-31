# Kế hoạch đưa Remote Desktop lên production (v1.0)

> Tiếp nối [PLAN.md](PLAN.md). Mục tiêu: an toàn, chạy bền nhiều ngày, ít RAM/CPU, mượt, cài đặt được trên Windows, macOS và Linux.
> Lập ngày 2026-12-30 từ code tại commit `bf98f2d`; dấu tích và ghi chú cập nhật cùng ngày. Số đo ở phần 1 là của bản trước khi sửa. Số đo hiện tại: [PROJECT_STATUS.md](../PROJECT_STATUS.md).
>
> `[x]` là đã làm và đã thử được trên máy phát triển (Linux, X11). `[~]` là mới xong một phần, xem ghi chú.

## 1. Hiện trạng đo được

Đo bản release của `rd-codec` trên i5-11400, một luồng, ảnh tổng hợp giả lập màn hình văn bản. Chưa đo chụp màn hình, mạng, WebView hay toàn app.

| Bước | 1080p (p50 / p95) | 1440p | 4K |
|---|---|---|---|
| H.264 (gồm đổi màu), màn hình **đứng yên** | 8,0 / 11,0 ms | 9,1 / 17,9 ms | 20,8 / 38,7 ms |
| H.264 (gồm đổi màu), đang cuộn | 5,3 / 25,1 ms | 9,6 / 45,5 ms | 20,7 / 101,7 ms |
| Riêng đổi màu BGRA→YUV | 4,6 / 4,7 ms | 8,5 / 9,7 ms | 18,6 / 19,9 ms |
| Tìm ô ảnh thay đổi, màn hình đứng yên | 0,8 / 1,1 ms | 1,3 / 1,5 ms | 3,1 / 4,2 ms |
| JPEG Q70 cả khung hình | 50,0 / 50,5 ms | 87,8 / 88,6 ms | 199 / 221 ms |

Rút ra:

1. **Lãng phí lớn nhất là lúc màn hình đứng yên.** Luồng H.264 vẫn mã hoá đủ 30 khung/giây: 8 ms × 30 ≈ 24% một nhân CPU. Chỉ so sánh ô ảnh thì khoảng 2,4%.
2. **Đổi màu chiếm hơn nửa thời gian mã hoá**, đáng tối ưu bằng SIMD trước khi làm encoder phần cứng.
3. **Khung hình khoá gây giật.** p95 khi cuộn là 25 ms, vượt ngân sách 16,7 ms của 60 FPS. Code đang ép khung khoá mỗi 60 khung.
4. **JPEG cả khung không đạt 30 FPS ở 1080p.** Chỉ nên giữ làm phương án dự phòng.

## 2. Mục tiêu nghiệm thu v1.0

Các con số là mục tiêu đề xuất; mục ghi "đo ở GĐ 0" sẽ được chốt lại sau khi có số nền.

| Hạng mục | Mục tiêu |
|---|---|
| CPU host, 1080p, màn hình đứng yên | < 5% một nhân cho capture + codec |
| CPU host, 1080p30, đang cuộn | < 30% một nhân (phần mềm), < 10% (phần cứng) |
| FPS | 1080p60 với encoder phần cứng; 1080p30 ổn định với phần mềm |
| Độ trễ LAN từ thao tác tới hình | p95 < 100 ms |
| RAM tiến trình Rust khi chờ / trong phiên 1080p | < 60 MB / < 150 MB (đo ở GĐ 0) |
| RAM WebView | Đo ở GĐ 0, sau đó không được tăng quá 10% |
| Chạy liên tục 72 giờ | RAM tăng < 10 MB sau giờ đầu; không rò task, thread, file descriptor |
| Mất mạng 10 giây | Tự nối lại trong 5 giây sau khi có mạng |
| Truyền file 5 GB | RAM tăng < 20 MB, đúng checksum, nối tiếp được khi đứt |
| Bảo mật | Không còn lỗi mức cao/nghiêm trọng; `cargo audit` và `npm audit` sạch hoặc có lý do ghi rõ |

## 3. Quyết định kiến trúc

| # | Vấn đề | Đề xuất | Lý do |
|---|---|---|---|
| D1 | Nhánh QUIC (`rd-agent`, `rd-server`, `rd-client`, `rd-cli`) | Gắn tag git rồi gỡ khỏi workspace | Không chạy được (hai đầu đều `open_bi`), bỏ qua kiểm tra chứng chỉ, tăng chi phí bảo trì |
| D2 | Giải mã hình | Giữ WebCodecs trong WebView | Đã thử trên WebKitGTK 2.52.6: có H.264/VP9/AV1 nhưng **không có** `RTCPeerConnection` |
| D3 | Đường truyền | Một PeerConnection, nhiều DataChannel riêng | Hiện hình, file, chuột chung một kênh nên gửi file sẽ làm trễ chuột |
| D4 | Codec | H.264 mặc định; dự phòng JPEG theo ô | Phần cứng hỗ trợ rộng. Cần rà bằng sáng chế H.264 trước khi bán thương mại |
| D5 | Xác thực mật khẩu | PAKE (đề xuất OPAQUE) gắn với fingerprint DTLS | Signaling server bị chiếm cũng không lấy được mật khẩu hay nghe lén |
| D6 | Định danh | Mỗi máy một cặp khoá Ed25519, ID 9 số do server cấp | ID cố định, không bị máy khác đăng ký đè |

## 4. Các giai đoạn

Thứ tự phụ thuộc: `0 → 1 → 2 → 3 → 4`. Giai đoạn 5, 6, 7 chạy song song sau 3. Giai đoạn 8 cần tất cả.

### Giai đoạn 0 — Nền móng và đo lường

- [~] **0.1** CI cho Linux, Windows, macOS: `fmt`, `clippy`, test, build Tauri, `cargo audit`, `npm audit`. **Ghi chú:** đã có workflow và kiểm tra cú pháp, nhưng chưa chạy lần nào trên GitHub.
- [x] **0.2** Commit `rd-desktop/package-lock.json` (đang bị `.gitignore`) để build lặp lại được.
- [x] **0.3** Thêm `LICENSE-MIT` và `LICENSE-APACHE`: README có dẫn link nhưng file chưa tồn tại. Kiểm tra giấy phép dependency bằng `cargo deny`.
- [x] **0.4** Đổi `productName` và tiêu đề cửa sổ (đang là `--rc`), thống nhất version (code 0.1.0, tài liệu 0.2.0).
- [x] **0.5** Khởi tạo log trong app Tauri (hiện chưa có nên log bị mất): ghi file xoay vòng, giới hạn dung lượng, không ghi mật khẩu/clipboard/phím.
- [x] **0.6** Đưa benchmark codec vào repo (`criterion`); thêm số đo runtime: FPS, thời gian từng bước, RTT, hàng đợi, RSS. **Ghi chú:** số đo ghi vào log mỗi phút và hiện trên thanh công cụ.
- [x] **0.7** Thực hiện D1; cập nhật `README`, `PROJECT_STATUS`, `quick-dev.sh`.

**Xong khi:** CI xanh trên 3 hệ điều hành và có bảng số nền cho RAM, CPU, độ trễ.

### Giai đoạn 1 — Vá bảo mật và lỗi chặn

- [x] **1.1** File nhận: chỉ lấy tên file cuối, từ chối tên rỗng/`..`/tên dành riêng của Windows, không ghi đè, giới hạn kích thước và số chunk.
- [x] **1.2** Hỏi người nhận trước khi nhận file (`FileTransferResponse` đã có trong giao thức nhưng chưa dùng).
- [x] **1.3** Quyền riêng cho từng phiên: chuột/phím, clipboard, file, âm thanh. Host kiểm tra ở backend, không chỉ ẩn nút.
- [x] **1.4** Không gửi micro mặc định. Host phải tự bật cho từng phiên, nhãn ghi rõ là micro. Thu âm hệ thống làm ở 5.5.
- [x] **1.5** Task âm thanh/clipboard kết thúc không được đóng phiên (`select!` ở `lib.rs:645`).
- [x] **1.6** Thay hash SHA-256 gửi thẳng bằng D5; khoá tăng dần sau 5 lần sai; lưu dữ liệu xác thực trong keychain của hệ điều hành.
- [x] **1.7** Chế độ hỏi Accept: hiện mã xác minh ngắn giống nhau ở hai máy, tính từ chứng chỉ DTLS thật của hai đầu và hai số ngẫu nhiên có cam kết trước, để kẻ chen giữa không dò được mã trùng.
- [x] **1.8** Signaling: từ chối đăng ký đè ID, trả lỗi "không tìm thấy máy" ngay.
- [x] **1.9** Timeout thật cho mọi bước kết nối (vòng chờ hiện tại không ngắt được `recv`).
- [x] **1.10** Bật CSP trong `tauri.conf.json` (đang là `null`).

**Xong khi:** có test cho từng lỗi trên; host không có micro giữ được phiên; nhập sai ID báo lỗi trong 3 giây.

### Giai đoạn 2 — Tái cấu trúc phiên để chạy bền

- [x] **2.1** Tách `lib.rs` (1.369 dòng) thành `commands`, `session/host`, `session/viewer`, `files`, `clipboard`, `video`.
- [x] **2.2** Một máy trạng thái duy nhất: `Idle → Connecting → Authenticating → Active → Reconnecting → Closed`.
- [x] **2.3** Dùng `CancellationToken` + `JoinSet` cho mọi task. Task con đã được huỷ theo task cha (`AbortOnDrop`, làm cùng GĐ 1); còn lại là tắt êm và thay thế cách huỷ cứng.
- [x] **2.4** Host tự quay về chế độ chờ sau mỗi phiên, giữ nguyên ID. Đã xong phần host quay về chờ (GĐ 1). Còn lại: làm viewer vẫn đang tắt vai trò host, dù giao diện vẫn hiện ID cũ.
- [x] **2.5** Không giữ khoá `AppState` khi đang chờ mạng (`send_input`, `send_key` đang làm vậy).
- [x] **2.6** Gom phần chia/ghép chunk đang lặp nhiều chỗ thành một module có test.
- [x] **2.7** Tách `App.tsx` (1.456 dòng) thành component và hook; đổi nút tắt tiếng không được đăng ký lại toàn bộ sự kiện.

**Xong khi:** chạy 200 lần kết nối/ngắt tự động, số task, thread và file descriptor về đúng mức ban đầu.

### Giai đoạn 3 — Đường truyền

- [x] **3.1** Tách kênh theo D3: **Ghi chú:** có 4 kênh. Chuột/phím đi chung kênh `control`. Kênh `video` tin cậy và đúng thứ tự: host không xếp hàng khung hình nên không bị dồn.

  | Kênh | Kiểu | Khi nghẽn |
  |---|---|---|
  | `control` | Tin cậy, đúng thứ tự | Không bỏ |
  | `input` | Tin cậy, đúng thứ tự | Gộp các lần di chuột liên tiếp |
  | `video` | Không thứ tự, không gửi lại | Bỏ khung cũ, xin khung khoá mới |
  | `audio` | Không thứ tự, không gửi lại | Bỏ gói cũ |
  | `file` | Tin cậy | Nhường băng thông cho kênh khác |

- [x] **3.2** Chống dồn hàng đợi bằng `buffered_amount`: vượt ngưỡng thì bỏ khung chưa mã hoá, không xếp hàng.
- [x] **3.3** Thêm `Hello` có phiên bản và tính năng hỗ trợ, `Ping/Pong`, `RequestKeyframe`, `SetQuality`. Giới hạn kích thước gói trước khi giải mã.
- [x] **3.4** Đã kết thúc phiên khi PeerConnection báo hỏng, mất khoảng 30 giây (GĐ 1). Còn lại: heartbeat để phát hiện nhanh hơn; tự nối lại bằng ICE restart, giữ nguyên quyền của phiên. **Ghi chú:** nối lại bằng kết nối mới kèm khoá bí mật của phiên, không dùng ICE restart. Phát hiện mất kết nối sau 8 giây.
- [x] **3.5** Sửa trao đổi ICE: tách chiều gửi và nhận. Candidate đến sớm hơn offer/answer được giữ lại thay vì bị mất (làm cùng GĐ 1).
- [x] **3.6** Tự điều chỉnh bitrate/FPS theo RTT, mất gói và độ dài hàng đợi. **Ghi chú:** chỉ chỉnh bitrate theo tốc độ gửi thực tế; FPS tự giảm khi mạng chậm.
- [ ] **3.7** Thử nghiệm sớm: so kênh `video` với RTP track ở mất gói 1%, 3%, 5% (`tc netem`). Chọn phương án tốt hơn trước khi sang GĐ 4. **Ghi chú:** đã đo kênh `video` với `scripts/weak-network.sh` và chỉnh ở 0.5.0 (RACK, chia đều kênh, hàng chờ ngắn). Chưa so với RTP: khi mất gói 1%, kênh hiện chỉ đạt 1–3 Mbit/s.
- [x] **3.8** Đánh giá nâng cấp `webrtc` 0.11. **Ghi chú:** đã lên 0.21.

**Xong khi:** gửi file 1 GB, độ trễ chuột tăng không quá 20 ms; mất mạng 10 giây tự nối lại được.

### Giai đoạn 4 — Hiệu năng và RAM

**CPU và độ mượt** (theo thứ tự lợi ích)
- [x] **4.1** Bỏ qua khung không đổi cho cả H.264; màn hình đứng yên thì giảm nhịp chụp, có thao tác thì tăng lại ngay.
- [x] **4.2** Đổi màu bằng SIMD; mục tiêu < 1,5 ms ở 1080p.
- [x] **4.3** Cấu hình encoder thật: bitrate, FPS, chế độ nội dung màn hình, đa luồng. Hiện `with_bitrate(2500)` không có tác dụng vì encoder được tạo bằng cấu hình mặc định.
- [x] **4.4** Chỉ gửi khung khoá khi được yêu cầu, thay cho mỗi 60 khung.
- [x] **4.5** Chạy capture và encode trên thread riêng, không chặn Tokio.
- [ ] **4.6** Encoder phần cứng, tự lùi về phần mềm: Media Foundation (Windows), VideoToolbox (macOS), VA-API (Linux). **Ghi chú:** chưa làm.
- [x] **4.7** Gửi khung hình lên giao diện bằng Tauri Channel dạng nhị phân, bỏ base64 trong JSON (base64 làm dữ liệu phình khoảng 33%).
- [x] **4.8** Codec khai báo theo SPS thực tế. Không có `VideoDecoder`, giải mã lỗi hoặc không ra hình thì tự chuyển JPEG và báo cho người dùng. Đã gặp trên Linux có card NVIDIA (thử trong Xvfb): GStreamer chọn `nvh264dec` và từ chối luồng. Đã xử lý ở 0.4.0: ứng dụng tránh bộ giải mã NVIDIA nên máy đó vẫn dùng H.264.

**RAM**
- [x] **4.9** Bể đệm cố định 3 khung, dùng lại thay vì cấp phát mỗi khung (một khung BGRA 1080p là 8,3 MB, 4K là 33 MB).
- [x] **4.10** Bỏ bản sao thừa: Wayland và macOS đang copy cả khung mỗi lần `capture()`. **Ghi chú:** macOS chưa biên dịch lại.
- [x] **4.11** Mọi hàng đợi có giới hạn; kênh âm thanh hiện không giới hạn.
- [x] **4.12** File đọc/ghi theo luồng từ đĩa. Bên nhận đã ghi thẳng xuống đĩa (làm cùng GĐ 1). Bên gửi vẫn nạp cả file vào RAM và đổi thành mảng số JSON khi qua IPC. **Ghi chú:** file bị đứt phải gửi lại từ đầu.
- [x] **4.13** Ẩn cửa sổ xuống tray thì giải phóng canvas, decoder và AudioContext. **Ghi chú:** đóng cửa sổ thì dừng xem.

**Xong khi:** đạt các mục CPU, RAM, FPS ở phần 2; CI báo đỏ nếu benchmark chậm đi quá 15%.

### Giai đoạn 5 — Hoàn thiện từng hệ điều hành

- [x] **5.1** Phím: viewer đổi mã vật lý W3C sang mã evdev, host đổi tiếp sang mã của hệ điều hành (`keymap.rs`). Đủ F1–F12, Delete, Home/End, PageUp/Down, numpad, phím bổ trợ bên phải. Đã thử thật trên X11; Windows và macOS mới biên dịch và kiểm tra bảng mã.
- [x] **5.2** Nhả toàn bộ phím/chuột đang giữ khi mất focus hoặc ngắt kết nối; viewer im lặng 3 giây trong lúc giữ phím thì host cũng tự nhả.
- [x] **5.3** Chuẩn hoá cuộn: dương là xuống/phải, 120 là một nấc; mỗi hệ điều hành tự đổi sang đơn vị của mình.
- [x] **5.4** Gửi con trỏ chuột riêng (X11 và GDI không chụp con trỏ), vẽ ngay ở viewer để thấy mượt. **Ghi chú:** Wayland và macOS vẽ con trỏ thẳng vào hình.
- [ ] **5.5** Thu âm hệ thống: WASAPI loopback, ScreenCaptureKit, PipeWire monitor. Nén Opus, phát bằng AudioWorklet có bộ đệm chống giật. **Ghi chú:** chưa làm; hiện chỉ có micro, không nén.
- [x] **5.6** Clipboard trên X11: nội dung nhận về bị mất ngay nếu máy không có trình quản lý clipboard, vì app nhả quyền sở hữu sau khi ghi. Phải giữ đối tượng `Clipboard` sống.
- [x] **5.7** Báo cho viewer biết host cấp quyền nào, để ẩn nút không dùng được và không gửi clipboard khi bị từ chối (cần đổi giao thức, làm cùng 3.3).

| | Việc cần làm |
|---|---|
| **Windows** | DXGI Desktop Duplication thay GDI; chọn màn hình thật (hiện chỉ có màn chính); DPI từng màn hình; màn hình UAC/khoá máy cần service riêng, để v1.1 |
| **macOS** | Đọc đúng stride và kích thước ảnh; toạ độ nhiều màn hình; bỏ giới hạn rộng 1920 khi có encoder phần cứng; hướng dẫn cấp quyền |
| **Linux X11** | Chụp bằng MIT-SHM + XDamage; liệt kê màn hình bằng RandR |
| **Linux Wayland** | Thoả thuận định dạng, kích thước, stride với PipeWire (hiện đoán theo 16:9); dùng chung một phiên portal cho hình và điều khiển; lưu quyền để không hỏi lại |

**Xong khi:** qua ma trận kiểm thử 3×3 (host × viewer) với bàn phím đầy đủ, 2 màn hình, DPI 100/150/200%.

### Giai đoạn 6 — Trải nghiệm mượt

- [x] **6.1** Trạng thái rõ ràng: đang tìm máy, chờ chấp nhận, đang nối lại; lỗi kèm cách xử lý.
- [~] **6.2** Màn hình cấp quyền lần đầu cho macOS và Wayland. **Ghi chú:** macOS có thông báo thiếu quyền; Wayland dùng hộp thoại của hệ thống, app chưa giải thích trước.
- [x] **6.3** Host luôn thấy ai đang xem, đang có quyền gì và nút ngắt ngay.
- [~] **6.4** Danh sách máy gần đây, đặt tên máy, nhớ cài đặt. Địa chỉ server đưa vào Cài đặt. **Ghi chú:** chưa đặt tên máy được.
- [x] **6.5** Khay hệ thống, khởi động cùng máy, chế độ truy cập không người trực thật sự (mật khẩu hiện mất khi tắt app).
- [x] **6.6** Vừa khung / 100% / toàn màn hình, gửi tổ hợp phím đặc biệt, bảng số liệu FPS–RTT–bitrate.
- [x] **6.7** Chuyển "same_pc" thành tuỳ chọn cho nhà phát triển; mặc định điều khiển đầy đủ.
- [~] **6.8** Tiếng Việt và tiếng Anh; dùng được bằng bàn phím; độ tương phản đạt chuẩn AA. **Ghi chú:** có tiếng Việt và tiếng Anh; chưa đo độ tương phản.

**Xong khi:** người dùng mới tự cài và kết nối được trong 2 phút, không cần hướng dẫn.

### Giai đoạn 7 — Hạ tầng và phát hành

- [~] **7.1** Client hỗ trợ `wss://` (`tokio-tungstenite` đang khai báo không có tính năng TLS) và địa chỉ server mặc định thật thay cho `localhost`. **Ghi chú:** có `wss://`; chưa có server công khai để đặt làm mặc định, đặt lúc build bằng `VITE_SIGNALING_URL`.
- [x] **7.2** Signaling: giới hạn tần suất (kích thước gói, thời gian chờ và heartbeat đã xong ở GĐ 1); tắt êm; `/health` và metrics.
- [x] **7.3** TURN (coturn) với tài khoản ngắn hạn do signaling cấp, thay cho mật khẩu cố định trong biến môi trường.
- [~] **7.4** Docker Compose: signaling + coturn + reverse proxy TLS; cảnh báo khi dịch vụ ngừng. **Ghi chú:** chưa có cảnh báo khi dịch vụ ngừng.
- [~] **7.5** Bộ cài: MSI/NSIS, DMG, DEB/RPM/AppImage. Ký số Windows, ký và notarize macOS. **Ghi chú:** workflow tạo bộ cài, chưa ký số.
- [ ] **7.6** Tự cập nhật có chữ ký, kênh beta/stable, quay lại bản cũ được. **Ghi chú:** 0.5.0 báo khi có bản mới; việc cài vẫn làm bằng tay.
- [ ] **7.7** Báo lỗi crash chỉ khi người dùng đồng ý; tài liệu quyền riêng tư. **Ghi chú:** chưa làm.

**Xong khi:** cài từ bộ cài trên máy sạch, kết nối qua hai mạng khác nhau, kể cả khi buộc đi qua TURN.

### Giai đoạn 8 — Kiểm thử bền và phát hành

- [ ] **8.1** Chạy liên tục 72 giờ trên cả 3 hệ điều hành, ghi RSS, CPU, task, file descriptor mỗi phút. **Ghi chú:** chưa làm.
- [~] **8.2** Giả lập mạng xấu: mất gói 1–5%, trễ 50–200 ms, đổi Wi-Fi sang 4G, máy ngủ rồi thức. **Ghi chú:** mới thử host treo 12 giây.
- [~] **8.3** Fuzz bộ giải mã giao thức và tên file. **Ghi chú:** có test dữ liệu hỏng ngẫu nhiên và tên file xấu, chưa fuzz dài.
- [x] **8.4** Tải signaling: 5.000 máy cùng trực tuyến. **Ghi chú:** thử trên một máy: 65 MB RAM, 1,4% một nhân.
- [ ] **8.5** Rà soát bảo mật độc lập phần xác thực, file và cập nhật.
- [ ] **8.6** Beta với người dùng thật, sửa hết lỗi nghiêm trọng rồi mới gắn v1.0.

## 5. Mốc phát hành

| Bản | Gồm | Dùng được cho |
|---|---|---|
| v0.3 alpha | GĐ 0–1 | Nội bộ, mạng LAN |
| v0.5 beta | GĐ 2–4 | Dùng thử hằng ngày |
| v0.9 RC | GĐ 5–7 | Beta công khai |
| v1.0 | GĐ 8 đạt toàn bộ phần 2 | Production |

## 6. Rủi ro

| Rủi ro | Cách giảm |
|---|---|
| Encoder phần cứng khác nhau giữa các máy | Luôn có đường phần mềm; tự kiểm tra lúc khởi động |
| `webrtc` 0.11 không đạt khi mất gói | Thử nghiệm 3.7 làm trước, còn kịp đổi hướng |
| Wayland khác nhau giữa GNOME, KDE, wlroots | Công bố danh sách môi trường hỗ trợ, kiểm thử từng cái |
| Bằng sáng chế H.264 | Rà pháp lý trước khi bán; VP9/AV1 là phương án thay |
| Bị lợi dụng để lừa đảo | Host luôn thấy cảnh báo và nút ngắt; giới hạn tần suất; kênh báo cáo |

## 7. Để sau v1.0

Ứng dụng di động, điều khiển màn hình UAC/đăng nhập, ghi hình phiên, tài khoản và quản lý nhóm máy, in từ xa.
