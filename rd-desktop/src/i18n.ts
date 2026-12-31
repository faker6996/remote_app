export type Language = "en" | "vi";
export const LANGUAGES: Record<Language, string> = { en: "English", vi: "Tiếng Việt" };

/** Vietnamese for every English text in the app. {0}, {1} stand for values. */
const VI = {
  // App
  "Received copied text": "Đã nhận nội dung sao chép",
  "File received": "Đã nhận file",
  "File not received": "Không nhận được file",
  "File sent": "Đã gửi file",
  "File not sent": "Không gửi được file",
  "Cannot connect": "Không kết nối được",
  "Switched to JPEG video": "Đã chuyển sang hình JPEG",

  // Home screen
  Language: "Ngôn ngữ",
  "Not shared": "Không chia sẻ",
  "Ready for connections": "Sẵn sàng nhận kết nối",
  "Connecting to the server...": "Đang nối tới máy chủ...",
  Copied: "Đã chép",
  "Copy ID": "Chép ID",
  "ID of this device": "ID của máy này",
  "Enter the ID of the other device, or give yours to the other person.":
    "Nhập ID của máy kia, hoặc gửi ID của máy này cho họ.",
  "The other person has to accept, unless you gave a password.": "Người kia phải chấp nhận, trừ khi bạn đã nhập mật khẩu.",
  "Waiting for the other device": "Đang chờ máy kia",
  "Use this ID": "Dùng ID này",
  "Remove from the list": "Xoá khỏi danh sách",
  "Remove {0} from the list": "Xoá {0} khỏi danh sách",

  "Give it a name": "Đặt tên",
  "Change the name": "Đổi tên",
  "Name {0}": "Đặt tên cho {0}",
  "Name of {0}": "Tên của {0}",
  "Name, such as “Office”": "Tên, ví dụ “Máy công ty”",

  // Access
  Access: "Quyền truy cập",
  "Decide who may connect to this device.": "Chọn ai được kết nối tới máy này.",
  "Nobody sees your screen before you accept.": "Không ai xem được màn hình trước khi bạn chấp nhận.",
  "Let others ask to connect to this device": "Cho phép người khác yêu cầu kết nối tới máy này",
  "Password saved": "Đã lưu mật khẩu",
  "Password access is off": "Đã tắt truy cập bằng mật khẩu",
  "Works until you close the app. The system keychain is unavailable: {0}":
    "Chỉ dùng được tới khi tắt ứng dụng, vì không mở được kho khoá của hệ thống: {0}",
  "Off for now, but the old password is still in the system keychain and returns next time: {0}":
    "Đã tắt cho lần này, nhưng mật khẩu cũ vẫn còn trong kho khoá của hệ thống và sẽ có hiệu lực lại ở lần mở sau: {0}",
  "Access password": "Mật khẩu truy cập",
  "On: anyone who knows the password can control this device without asking you.":
    "Đang bật: ai biết mật khẩu đều điều khiển được máy này mà không cần hỏi bạn.",
  "Off: you confirm each connection yourself.": "Đang tắt: bạn tự xác nhận từng kết nối.",
  "New password": "Mật khẩu mới",
  "At least 8 characters": "Ít nhất 8 ký tự",
  Save: "Lưu",
  "Turn off": "Tắt",
  "ID of the other device": "ID của máy kia",
  Password: "Mật khẩu",
  "Leave empty to ask for permission": "Bỏ trống để xin phép",
  Connecting: "Đang kết nối",
  Connect: "Kết nối",
  "Recent devices": "Máy gần đây",
  Server: "Máy chủ",
  "{0}. Trying again...": "{0}. Đang thử lại...",
  "Both devices need the same server. It introduces them to each other and never sees the screen.":
    "Hai máy phải dùng chung một máy chủ. Máy chủ chỉ giúp hai máy tìm thấy nhau, không xem được màn hình.",
  "This connection to the server is not encrypted. Use wss:// outside your own network.":
    "Kết nối tới máy chủ này không được mã hoá. Hãy dùng wss:// khi ra ngoài mạng nội bộ.",
  "Screen Recording (to show this screen)": "Ghi màn hình (để chia sẻ màn hình)",
  "Accessibility (to let others use the mouse and keyboard)": "Trợ năng (để người khác dùng chuột và bàn phím)",
  " and ": " và ",
  "To share this device, allow Remote Desktop in System Settings, Privacy & Security: {0}.":
    "Để chia sẻ máy này, hãy cho phép Remote Desktop trong Cài đặt hệ thống, mục Quyền riêng tư & Bảo mật: {0}.",
  "Open settings": "Mở cài đặt",
  "Keep running when I close the window": "Tiếp tục chạy khi tôi đóng cửa sổ",
  "Start with the computer": "Khởi động cùng máy tính",
  "Open the app again to get the window back.": "Mở lại ứng dụng để hiện cửa sổ.",
  "Open Remote Desktop": "Mở Remote Desktop",
  Quit: "Thoát",
  "Cannot change this setting: {0}": "Không đổi được cài đặt này: {0}",

  // Settings
  Settings: "Cài đặt",
  "Changes take effect at once.": "Thay đổi có hiệu lực ngay.",
  Appearance: "Giao diện",
  "Like the system": "Theo hệ thống",
  Light: "Sáng",
  Dark: "Tối",

  "New version": "Có bản mới",
  Version: "Phiên bản",
  "Version {0} is available. Update the other device, too.": "Đã có bản {0}. Hãy cập nhật cả máy kia.",
  "This is the latest version.": "Đây là bản mới nhất.",
  "Checking...": "Đang kiểm tra...",
  "Cannot reach GitHub. Try again later.": "Không kết nối được tới GitHub. Hãy thử lại sau.",
  "Check now": "Kiểm tra ngay",
  Download: "Tải về",
  "What is new": "Có gì mới",
  "Look for new versions": "Tự tìm bản mới",
  "Asks GitHub when the app starts and every few hours.": "Hỏi GitHub khi mở ứng dụng và vài giờ một lần.",
  "Run this in a terminal, then quit the app and open it again:":
    "Chạy lệnh này trong cửa sổ dòng lệnh, rồi thoát hẳn ứng dụng và mở lại:",
  Copy: "Chép",

  // Host session
  "Use your mouse and keyboard": "Dùng chuột và bàn phím của bạn",
  "Share copied text": "Dùng chung nội dung sao chép",
  "Send files": "Gửi file",
  "Hear your microphone": "Nghe micro của bạn",
  "In session": "Đang trong phiên",
  Waiting: "Đang chờ",
  "You can end the session at any time.": "Bạn có thể kết thúc phiên bất cứ lúc nào.",
  "Time in this session": "Thời gian của phiên này",
  "What they may do": "Họ được làm gì",
  "Someone else sees your screen": "Có người đang xem màn hình của bạn",
  "The other device lost the connection": "Máy kia bị mất kết nối",
  Allowed: "Cho phép",
  "Not allowed": "Không cho phép",
  "The connection is unstable": "Kết nối không ổn định",
  "Waiting up to one minute for them to come back. They cannot see or control anything now.":
    "Đang chờ họ quay lại, tối đa một phút. Lúc này họ không xem hay điều khiển được gì.",
  "End session": "Kết thúc",
  "Send a file": "Gửi file",

  // Dialogs
  "Use the mouse and keyboard": "Dùng chuột và bàn phím",
  "Share copied text in both directions": "Dùng chung nội dung sao chép ở cả hai chiều",
  "Send files (you confirm each one you receive)": "Gửi file (bạn xác nhận từng file nhận về)",
  "Hear this computer's microphone": "Nghe micro của máy này",
  "Another device wants to see your screen": "Có máy khác muốn xem màn hình của bạn",
  "The other person must see this same code. If theirs differs, someone is intercepting the connection: decline.":
    "Người kia phải thấy đúng mã này. Nếu mã của họ khác, có kẻ đang chen vào kết nối: hãy từ chối.",
  "Also allow them to": "Đồng thời cho phép họ",
  Decline: "Từ chối",
  Accept: "Chấp nhận",
  "Waiting for {0} to accept": "Đang chờ {0} chấp nhận",
  "Ask them to accept only if their screen shows this same code.":
    "Hãy dặn họ chỉ chấp nhận khi màn hình của họ hiện đúng mã này.",
  Cancel: "Huỷ",
  "Receive this file?": "Nhận file này?",
  "It will be saved in your Downloads folder.": "File sẽ được lưu trong thư mục Tải xuống.",
  "Save file": "Lưu file",
  "Sending {0}": "Đang gửi {0}",
  "Receiving {0}": "Đang nhận {0}",

  // Remote screen
  "This computer could not decode H.264 video, so the session switched to JPEG.":
    "Máy này không giải mã được hình H.264 nên phiên đã chuyển sang JPEG.",
  Session: "Phiên",
  "Pictures per second, data rate, round trip time": "Số hình mỗi giây, tốc độ dữ liệu, độ trễ khứ hồi",
  "Still picture": "Hình tĩnh",
  "View only": "Chỉ xem",
  Monitor: "Màn hình",
  "Monitor {0}: {1}": "Màn hình {0}: {1}",
  "Show the toolbar": "Hiện thanh công cụ",
  "Send keys": "Gửi phím",
  "Windows / Command key": "Phím Windows / Command",
  View: "Hiển thị",
  Quality: "Chất lượng",
  Faster: "Nhanh",
  Balanced: "Cân bằng",
  Sharper: "Nét",
  Size: "Kích thước",
  "Fit to window": "Vừa cửa sổ",
  "Actual size": "Đúng cỡ",
  "Video format": "Định dạng hình",
  "Remote screen: {0}": "Màn hình máy kia: {0}",
  "Turn sound on": "Bật tiếng",
  "Turn sound off": "Tắt tiếng",
  "Leave full screen": "Thoát toàn màn hình",
  "Full screen": "Toàn màn hình",
  Disconnect: "Ngắt",
  "Screen of {0}": "Màn hình của {0}",
  "The connection is unstable...": "Kết nối không ổn định...",
  "Connection lost. Reconnecting...": "Mất kết nối. Đang nối lại...",
} as const;

/** Vietnamese for messages from the backend (src-tauri/src and crates/rd-transport) */
const VI_MESSAGES: Record<string, string> = {
  "The other device is already in a session": "Máy kia đang trong một phiên khác",
  "Password access is not enabled on the other device": "Máy kia không bật truy cập bằng mật khẩu",
  "Too many password attempts. Try again in {0} seconds": "Nhập sai mật khẩu quá nhiều lần. Thử lại sau {0} giây",
  "Wrong password": "Sai mật khẩu",
  "Verification failed": "Xác minh không thành công",
  "The session has ended": "Phiên đã kết thúc",
  "The two devices run different versions of the app. Update both and try again":
    "Hai máy dùng hai phiên bản khác nhau. Hãy cập nhật cả hai rồi thử lại",
  "The connection was declined": "Kết nối bị từ chối",
  "The other device could not prove its identity": "Máy kia không chứng minh được danh tính",
  "Connection lost: {0}": "Mất kết nối: {0}",
  "The other device did not answer": "Máy kia không trả lời",
  "The connection was lost": "Mất kết nối",
  "There is no active session": "Không có phiên nào đang chạy",
  "The other device cannot capture its screen": "Máy kia không chụp được màn hình",
  "The other device can no longer capture its screen": "Máy kia không còn chụp được màn hình",
  "Use at least {0} characters": "Dùng ít nhất {0} ký tự",
  "This is the ID of this device": "Đây là ID của chính máy này",
  "Files are not allowed in this session": "Phiên này không cho phép gửi file",
  "The other person ended the session": "Người kia đã kết thúc phiên",
  "This file offer has expired": "Lời mời nhận file này đã hết hạn",
  "Cannot create file: {0}": "Không tạo được file: {0}",
  "The connection was closed": "Kết nối đã đóng",
  "Cannot read the file: {0}": "Không đọc được file: {0}",
  "This is not a file": "Đây không phải là file",
  "The file is too large": "File quá lớn",
  "The other device declined the file": "Máy kia từ chối nhận file",
  "The other device stopped the transfer": "Máy kia đã dừng nhận file",
  "The other device could not save the file": "Máy kia không lưu được file",
  "The other device did not confirm the file": "Máy kia không xác nhận đã nhận file",
  "Cannot reach the signaling server: {0}": "Không nối được tới máy chủ: {0}",
  "Lost connection to the signaling server": "Mất kết nối tới máy chủ",
  "This ID is in use by another device": "ID này đang được máy khác dùng",
  "No device with this ID is online": "Không có máy nào với ID này đang trực tuyến",
  "Too many attempts. Wait a few minutes and try again": "Thử quá nhiều lần. Hãy chờ vài phút rồi thử lại",
  "The signaling server reported: {0}": "Máy chủ báo lỗi: {0}",
  "Could not open a direct connection to the other device": "Không mở được kết nối trực tiếp tới máy kia",
};

const systemLanguage: Language = navigator.language.toLowerCase().startsWith("vi") ? "vi" : "en";
let language: Language = systemLanguage;

export const defaultLanguage = systemLanguage;

/** Takes effect with the next render */
export function setLanguage(next: Language) {
  language = next;
  document.documentElement.lang = next;
}

const fill = (text: string, values: (string | number)[]) =>
  text.replace(/\{(\d)\}/g, (_, index) => String(values[Number(index)] ?? ""));

/** Text in the language of the user */
export function t(text: keyof typeof VI, ...values: (string | number)[]): string {
  return fill(language === "vi" ? VI[text] : text, values);
}

const patterns = Object.entries(VI_MESSAGES).map(([english, vietnamese]) => {
  const parts = english.split(/\{\d\}/).map((part) => part.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"));
  return { pattern: new RegExp(`^${parts.join("(.*)")}$`, "s"), vietnamese };
});

/** Translate a message from the backend. Unknown ones stay as they are. */
export function tMessage(message: unknown): string {
  const text = String(message);
  if (language === "en") return text;
  for (const { pattern, vietnamese } of patterns) {
    const match = pattern.exec(text);
    if (match) return fill(vietnamese, match.slice(1));
  }
  return text;
}
