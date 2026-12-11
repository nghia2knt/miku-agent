# Ani Agent

Mascot desktop (Rust native: eframe/egui + tray-icon, avatar mặc định tên **Miku**, đổi được) để mở và theo dõi các session Claude Code — không cần mở terminal.

## Tính năng
- **Avatar luôn nổi** trên mọi màn hình/Space, kéo thả được, nhớ vị trí. Chỉ tắt bằng menu bar → *Thoát Ani Agent*.
- **Click Miku** → khung chat ngay cạnh avatar: gõ prompt, gửi vào session Claude Code, câu trả lời hiện ngay trong khung.
  Chưa có session thì tự mở ở thư mục gần nhất. Khi Claude hỏi quyền có nút nhanh 1 / 2 / 3 / Esc.
- **Card tóm tắt** chữ nhỏ luôn nằm cạnh Miku: usage hôm nay / cửa sổ 5h, từng session đang làm gì, context, thời gian.
- **Click icon trên menu bar** → giao diện lớn (terminal đầy đủ: PTY + vt100 vẽ bằng egui). Chuột phải icon → menu.
- **Không giới hạn số session**, mỗi session một tab; chip số dưới chân avatar cho biết trạng thái từng session
  (quá 6 session thì chip cuối thành **+N**, click để mở giao diện lớn). Danh sách trong card, tab chat và sidebar tự cuộn.
- **Chuột phải vào session** (chip dưới avatar, card tóm tắt, tab chat, sidebar giao diện lớn) → menu: mở chat, mở giao diện lớn,
  dừng, đổi tên, mở thư mục trong Finder, copy đường dẫn, **đóng session** (đang chạy thì phải bấm xác nhận lần nữa).
- **Báo xong**: chấm đỏ có số trên avatar, avatar lắc, bong bóng thoại, thông báo macOS + âm thanh, số đỏ trên menu bar.
  Claude cần quyền / chờ bạn → chấm vàng. Đang chạy → avatar nhún + bong bóng "…".
- **Thanh tóm tắt** dưới panel + hover avatar: từng session đang làm gì (tool đang chạy, thời gian), câu trả lời cuối.
- **Usage**: token hôm nay (in/out/cache), theo model, cửa sổ 5 giờ (giờ reset, tốc độ token/phút), context hiện tại của từng session.

## Ngôn ngữ, tên avatar, khởi động cùng hệ thống
Trong ⚙ Cài đặt → 🎛 Chung (áp dụng ngay, lưu vào `config-project.yaml`):
- **Ngôn ngữ** (`language`): mặc định `en`; có sẵn `en`, `vi`.
- **Tên avatar** (`avatar_name`): mặc định `Miku`; hiện trên card, menu, câu thoại.
- **Khởi động cùng hệ thống** (`launch_at_login`, mặc định bật): tạo/xoá LaunchAgent
  `~/Library/LaunchAgents/dev.mikuagent.desktop.login.plist`.
- **Chế độ terminal cho khung chat** (`chat_terminal`, mặc định tắt): khung chat hiện terminal thật của
  Claude Code thay vì giao diện chat; bật tắt trong Cài đặt → Chung hoặc nút `>_` trên đầu khung chat.

Tab 🌐 Ngôn ngữ: dịch từng chuỗi (cột tiếng Anh bên cạnh), lọc chuỗi chưa dịch, **＋ Thêm ngôn ngữ** bằng mã (vd `ja`)
và tên hiển thị. File nằm ở `~/Library/Application Support/dev.mikuagent.desktop/lang/<mã>.yaml`, sửa tay cũng được:
ô trống dùng tiếng Anh, giữ nguyên `{placeholder}` (`{avatar}` = tên avatar, `{you}` = cách xưng hô),
các câu thoại thay thế nhau cách bằng `|`. Tạo `lang/vi.yaml` sẽ ghi đè bản dịch tiếng Việt có sẵn.

## Mở bằng VS Code
- Chuột phải session → **⌨ Mở bằng VS Code**, hoặc nút ⌨ trên thanh chat / nút trong giao diện lớn: mở repo của session.
- Đường dẫn file trong tin nhắn (tuyệt đối, `~/…` hoặc tương đối với repo, kèm `:dòng:cột` nếu có) được gạch chân —
  click để mở đúng dòng trong VS Code (`vscode://file/…`). Tool Read/Edit/Write có nút ↗ để mở file đó.

## Chọn dự án — chỉ cần ↑↓ và ⏎
⌘⇧M (chưa có session thì bộ chọn hiện luôn, có rồi thì ⌘N) → **↑↓ chọn nhóm** (Gần đây / các nhóm dự án của bạn / Tự do) → **⏎**
→ **↑↓ chọn repo** → **⏎** là Claude chạy ở repo đó. ← / Esc / ⌫ để quay lại nhóm.
Gõ chữ ngay ở bước chọn nhóm để tìm repo trong mọi dự án. Dòng cuối **⚙ Cấu hình dự án…** mở trang cài đặt.
"Tự do" mở Claude ở thư mục `workspace` trong cấu hình.

## Cấu hình cá nhân — `config-project.yaml`
Mọi thứ mang tính cá nhân (nhóm dự án + đường dẫn, cách Miku gọi bạn, lệnh `claude`, workspace) nằm trong
`config-project.yaml`, **không nằm trong source code**:
- App đọc/ghi `~/Library/Application Support/dev.mikuagent.desktop/config-project.yaml`.
- Trong repo chỉ có `config-project.yaml.example`; `config-project.yaml` ở gốc repo đã được gitignore.
  `scripts/install.sh` copy nó vào thư mục app nếu ở đó chưa có file.
- **Lần đầu mở app** sẽ tự hiện trang cài đặt để thêm thư mục dự án (hoặc bấm "Để sau").
- Bản cũ lưu dự án trong `config.json` sẽ được tự chuyển sang `config-project.yaml`.

## Cài đặt trong giao diện lớn (⚙)
Mở bằng menu bar → *Cài đặt…*, nút ⚙ ở sidebar, hoặc dòng *⚙ Cấu hình dự án…* trong bộ chọn session.
| Tab | Làm gì |
|---|---|
| 📁 Dự án | thêm / sửa / xoá / sắp xếp nhóm dự án, chọn thư mục bằng Finder, chọn màu, đếm số repo |
| 🎛 Chung | cách xưng hô (có xem trước), lệnh `claude`, workspace, âm thanh / thông báo, các file của app |
| 📝 CLAUDE.md | sửa `~/.claude/CLAUDE.md` hoặc CLAUDE.md của repo đang mở session, ngay trong app |
| ⚡ Skills · 🤖 Agents · ⌨ Commands | liệt kê (user / project / plugin) kèm mô tả, lọc, mở file, tạo mới từ mẫu |
| ⚙ settings.json | xem nhanh model, statusline, plugin, hooks, permissions của Claude Code (chỉ đọc, env chỉ hiện tên) |
| 🔌 MCP | danh sách MCP server user / local / `.mcp.json` của repo (không hiện env / header) |

## Khi Claude hỏi trong terminal
App giữ bản sao màn hình terminal (vt100). Khi Claude hỏi trust folder, hỏi quyền hay một menu bất kỳ, khung chat
hiện màn hình đó. Lúc ô nhập đang trống, **↑ / ↓ / ⏎ gửi thẳng vào menu của Claude** (không cần chuột);
gõ chữ thì vẫn là nhắn tin bình thường. Vẫn có nút 1 / 2 / 3 / ↑ / ↓ / Enter / Esc và nút 🖥 để xem màn hình bất cứ lúc nào.

## Thông báo
Dùng thông báo native của macOS (UserNotifications): **bấm vào thông báo là mở đúng session** trong khung chat.
Lần đầu chạy macOS sẽ hỏi quyền gửi thông báo cho Ani Agent — chọn Allow
(hoặc System Settings → Notifications → Ani Agent). Chạy bằng `cargo run` (không có bundle) thì quay về osascript.

## Usage gói Claude (% như `/usage`)
Ô nhỏ góc dưới-trái cạnh Miku: **5h** = session hiện tại (cửa sổ 5 giờ), **7d** = cả tuần. Thanh đổi vàng ≥70%, đỏ ≥90%.
Hover để xem giờ reset. Số liệu lấy từ `rate_limits` mà Claude Code gửi cho statusline: các session mở trong Miku chạy
statusline `statusline.sh` của app — script này gửi số liệu về app rồi chạy tiếp statusline gốc trong `~/.claude/settings.json`,
nên terminal vẫn hiện như cũ. Giá trị cuối được lưu ở `plan-usage.json`, mở lại app vẫn còn.

## Bong bóng thoại
Trên đầu Miku luôn có một bong bóng tóm tắt các session bằng giọng Miku ("Em đang sửa code cho billing api, 2 cái kia
done rồi ạ ✅", "Em đang cần anh duyệt cho user auth ạ 🙏"…). Màu theo tâm trạng: xanh dương đang làm, vàng chờ anh,
xanh lá xong việc. Bấm vào bong bóng để mở session liên quan.

## Quyền truy cập file của macOS
Claude chạy như tiến trình con của Ani Agent, nên macOS hỏi quyền (Documents, Desktop, …) đứng tên **Ani Agent**.
Cấu hình ở **System Settings → Privacy & Security → Files & Folders → Ani Agent**
(hoặc **Full Disk Access**). App ký ad-hoc nên sau mỗi lần build lại, macOS có thể hỏi lại.

## Phím tắt
| Phím | Tác dụng |
|---|---|
| ⌘⇧M | mở khung chat cạnh Miku (toàn cục) |
| Enter / ⇧Enter / Esc (chat) | gửi / xuống dòng / thu gọn |
| ⌘T | session mới |
| ⌘1–9 | chuyển session (session #1–#9) |
| ⌘W | ẩn giao diện lớn |
| ⌘K | xoá màn hình terminal |
| ⇧⏎ | xuống dòng trong prompt |
| Kéo file vào terminal | dán đường dẫn |

## Hoạt động thế nào
Mỗi session chạy `$SHELL -l -i -c "exec claude --settings <hooks-settings.json>"` trong một PTY.
File `~/Library/Application Support/dev.mikuagent.desktop/hooks-settings.json` khai báo hook
`SessionStart / UserPromptSubmit / PreToolUse / PostToolUse / Notification / Stop`, mỗi hook `curl` về
server nội bộ `127.0.0.1:<port ngẫu nhiên>` kèm token ngẫu nhiên. `~/.claude/settings.json` không bị sửa.

Usage đọc từ `~/.claude/projects/**/*.jsonl` (chỉ đọc, incremental, 20 giây/lần).

Trạng thái app (vị trí avatar, thư mục gần đây, âm thanh): `~/Library/Application Support/dev.mikuagent.desktop/config.json`.

## Build
```sh
cargo run                 # chạy thử
./scripts/bundle.sh       # → target/release/bundle/Ani Agent.app (ký ad-hoc)
```
Cần Rust (rustup) và Xcode Command Line Tools.

