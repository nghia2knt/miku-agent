# Miku Agent — plan

Desktop mascot (Rust native: eframe/egui, tray-icon, portable-pty) làm "cửa ngõ" vào Claude Code trên macOS.

## Mục tiêu
1. Avatar Miku luôn nổi trên màn hình (always-on-top, mọi Space, không ẩn), kéo thả được, nhớ vị trí.
2. Click avatar → mở panel; trong panel chạy Claude Code thật (PTY + vt100 vẽ bằng egui), dùng y như terminal.
3. Không giới hạn số session song song, mỗi session là một tab.
4. Session xong việc → chấm đỏ trên avatar (kèm số), bong bóng thoại, thông báo macOS + âm thanh.
   Claude cần quyền / đang chờ input → chấm vàng.
5. Thanh message tóm tắt tất cả session (trạng thái, tool đang chạy, câu trả lời cuối).
6. Thống kê usage: token hôm nay, cửa sổ 5 giờ, theo model, context hiện tại của từng session.
7. Icon trên menu bar: mở panel, tạo session, bật/tắt âm, đổi avatar, Quit (cách duy nhất tắt app).

## Kiến trúc

```
┌──────────── eframe app (Rust) ────────────┐
│ avatar window  (transparent, on-top)       │
│ panel viewport (terminal tabs + summary)   │  ← AppState + waker → repaint
│ tray menu                                  │
│                                            │
│ SessionManager ── portable-pty ── zsh -l -i -c "claude --settings hooks.json"
│ HookServer (127.0.0.1:random, token)  ◀── curl từ Claude Code hooks
│ UsageScanner (~/.claude/projects/**/*.jsonl, 60s)
└────────────────────────────────────────────┘
```

### Phát hiện trạng thái — Claude Code hooks
- Mỗi session chạy `claude --settings <app-data>/hooks-settings.json` (không đụng `~/.claude/settings.json`).
- Hook gọi `curl` về HookServer với env `MIKU_AGENT_SID/PORT/TOKEN` mà app inject vào PTY.
- `SessionStart` → idle, lưu transcript path · `UserPromptSubmit` → working, lưu prompt
- `PreToolUse` → activity "đang chạy Bash…" · `Notification` → needs-input (vàng)
- `Stop` → done (đỏ, unseen) + đọc câu trả lời cuối & context tokens từ transcript
- Process thoát → exited.
- Badge được xoá khi mở tab session đó.

### Usage
Quét transcript JSONL đã sửa trong 24h, dedupe theo `message.id + requestId`, cộng
input / output / cache-write / cache-read cho: hôm nay, 5 giờ gần nhất, theo model.

## Các bước
1. App native eframe/egui (bản Tauri đầu tiên đã bỏ).
2. Backend: config, state, PTY manager, hook server, transcript reader, usage scanner, notify, tray.
3. Avatar window: ảnh, animation theo trạng thái, badge, chip session, bong bóng, drag vs click.
4. Panel: sidebar session + usage, terminal tabs, thanh tóm tắt, tạo/đóng/đổi tên session.
5. `scripts/bundle.sh` tạo `.app`; `scripts/install.sh` cài vào /Applications + login item.

## Gợi ý mở rộng (chưa làm)
- Hotkey toàn cục đã có (⌘⇧M); thêm hotkey mở thẳng session N.
- Quick prompt: gõ prompt vào bong bóng avatar → gửi vào session đang idle.
- Avatar nhiều biểu cảm (ảnh riêng cho working/done/needs-input) hoặc sprite Live2D.
- Ước tính chi phí theo bảng giá; % hạn mức gói (cần API của Claude).
- Resume session cũ (`claude --resume`) từ danh sách ai-title.
