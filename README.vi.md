# takenote

[English](README.md)

Cửa sổ ghi chú nhanh dạng tờ giấy kẻ dòng cho **Hyprland** trên **Arch Linux**.
Bấm một phím, gõ, bấm `Esc`. Mỗi ghi chú là một file Markdown thường, tên lấy từ dòng đầu.

<img src="docs/screenshot.png" width="346" alt="cửa sổ takenote">

## Tính năng

- Mở ngay: một tiến trình nền giữ sẵn cửa sổ, con trỏ đã nằm trong trang.
- Trang đang viết được giữ cho tới khi bấm `Esc`: phím bật/tắt chỉ hiện và ẩn đúng trang đó, `Esc` là xong trang, lần mở sau là trang mới. Gõ chữ đầu tiên mới có file trên đĩa.
- Tự lưu sau khi ngừng gõ 1 giây và khi ẩn cửa sổ; ghi file nguyên tử (ghi file tạm rồi đổi tên).
- Ghi chú là file `.md` trong `~/notes/`, ví dụ `2026-01-15 09.30 Calculus II by parts.md`. Tên theo dòng đầu cho đến khi bạn đổi tên bằng `Ctrl+R`.
- `Ctrl+K`: danh sách và tìm kiếm, không phân biệt hoa thường và dấu (`tieng viet` tìm được `tiếng việt`), hiểu ngày (`17/12`, `17/12/2026`, `2026-12-17`, `21:05`).
- Gộp ghi chú nhỏ: trong danh sách, tick từ hai ghi chú, bấm `Gộp`, đặt tên rồi `Enter`. Các phần xếp theo thời gian, ngăn nhau bằng đường kẻ có ngày giờ, còn ghi chú cũ vào Thùng rác.
- Ảnh: clipboard đang là ảnh (ảnh chụp màn hình, "sao chép hình ảnh" trên trình duyệt) thì `Ctrl+V` lưu vào `~/notes/images/` và hiện ngay trong note, rộng bằng trang. Nhấp đúp để mở trong trình duyệt. File ghi chú chỉ thêm một dòng `![](images/…)`.
- Công thức toán: khối `\[…\]` và `$$…$$` được vẽ ngoại tuyến ngay trên giấy kẻ mà vẫn giữ thẳng dòng kẻ cho phần chữ phía dưới. Đưa con trỏ vào khối để hiện mã LaTeX sửa trực tiếp, rời khỏi khối sẽ vẽ lại; công thức lỗi vẫn hiện mã nguồn mờ, file `.md` không đổi.
- Xuất PDF: `Ctrl+S` mở hộp thoại chọn nơi lưu (lần đầu gợi ý thư mục Downloads, các lần sau nhớ thư mục vừa chọn trong phiên) để xuất ghi chú thành file PDF khổ A4 sạch, chữ tiếng Việt sao chép được, giữ chữ đậm, vạch gộp, ảnh và công thức vector.
- Giấy kẻ dòng: chữ nằm trên đường kẻ, kể cả dòng tự xuống hàng và dấu tiếng Việt chồng nhau.
- Soạn thảo gọn: in đậm (lưu dạng `**chữ**`, dấu `**` được ẩn), xóa dòng, hoàn tác và làm lại.
- Phát triển với fcitx5 và gõ Telex (fcitx5-bamboo).
- Không dùng mạng, không thu thập dữ liệu, không có file cấu hình.

## Yêu cầu

- Arch Linux (các bản phân phối khác chưa thử).
- Hyprland, phát triển và thử trên 0.56.2 với cấu hình Lua.
- GTK 4.12 trở lên (build và thử trên 4.24.1) và Rust.
- Font khuyến nghị: Monaspace Krypton (`otf-monaspace` trong kho `extra`). Không có font này, trang dùng font monospace mặc định và khoảng cách dòng (tính theo Krypton) có thể chật hơn lý tưởng với dấu cao.

## Cài đặt

```sh
sudo pacman -S --needed gtk4 rust base-devel otf-monaspace
git clone https://github.com/kiet-ta/takenote.git
cd takenote
cargo install --path . --locked      # cài vào ~/.cargo/bin/takenote
```

### Cấu hình Hyprland

Thêm các phần sau vào `~/.config/hypr/hyprland.lua` (cấu hình Lua của Hyprland 0.55 trở lên). Ba phần đầu là cần thiết, các phần sau là tùy chọn:

```lua
-- 1. Bật/tắt cửa sổ: đang ẩn thì hiện, đang hiện thì ẩn.
-- Quick Phrase của fcitx5 cũng dùng SUPER+grave mặc định; bind này lấy phím đó (SUPER+; vẫn mở được).
hl.bind("SUPER + grave", hl.dsp.exec_cmd("~/.cargo/bin/takenote"))

-- 2. Chạy tiến trình nền khi đăng nhập (đặt cạnh các lệnh tự khởi động khác).
hl.exec_cmd("~/.cargo/bin/takenote --background")

-- 3. Cửa sổ nổi, hình chữ nhật vuông góc, ở góc trên phải, cách mép màn hình 24 px.
--    Muốn đặt ở giữa thì dùng `center = true` thay cho `move`.
hl.window_rule({
  match = { class = "^(io\\.github\\.kiet-ta\\.takenote)$" },
  float = true,
  size = { 346, 311 },
  move = { "monitor_w-window_w-24", "24" },
  border_size = 0, -- trang tự vẽ khung mỏng
  rounding = 0,    -- Hyprland bo góc mọi cửa sổ theo mặc định; giữ góc vuông
  no_anim = true,  -- hiện và ẩn ngay, không chạy hiệu ứng cửa sổ
  pin = true,      -- luôn nằm trên cửa sổ khác, theo sang mọi workspace, cho tới khi bạn ẩn
})
```

Tùy chọn: nếu bạn bật `decoration.dim_inactive`, mọi cửa sổ không được chọn đều bị làm tối, nên các cửa sổ bạn đang đọc sẽ tối đi ngay khi note nhận focus. Đoạn sau tắt làm tối trong lúc note đang mở và bật lại khi note ẩn:

```lua
local dim_inactive_default = true -- giá trị bạn đặt trong decoration.dim_inactive
local takenote_class = "io.github.kiet-ta.takenote"

hl.on("window.open", function(w)
  if w.class == takenote_class then
    hl.config({ decoration = { dim_inactive = false } })
  end
end)
hl.on("window.close", function(w)
  if w.class == takenote_class then
    hl.config({ decoration = { dim_inactive = dim_inactive_default } })
  end
end)
```

(Đã kiểm tra trên Hyprland 0.56.2 bằng cách đọc lại tùy chọn với `hyprctl getoption decoration:dim_inactive`: `false` khi note mở, `true` sau khi ẩn. Hiệu ứng nhìn thấy trên các cửa sổ khác chưa được đo. Nếu tải lại cấu hình lúc note đang mở thì dim bật lại cho tới lần mở hoặc ẩn tiếp theo.)

Tùy chọn: mở note đúng chỗ và đúng cỡ bạn để lần trước (bind mặc định của Hyprland: `SUPER` + kéo chuột phải để đổi cỡ cửa sổ nổi). Cửa sổ Wayland không tự đặt vị trí được, nên Hyprland phải nhớ hộ. Đặt đoạn này sau window rule ở trên:

```lua
local state = os.getenv("XDG_STATE_HOME") or (os.getenv("HOME") .. "/.local/state")
local position_file = state .. "/takenote-position"

local function place(x, y, width, height)
  local rule = {
    name = "takenote-position", -- cùng tên: rule mới thay rule cũ
    match = { class = "^(io\\.github\\.kiet-ta\\.takenote)$" },
    move = { "min(" .. x .. ",monitor_w-window_w)", "min(" .. y .. ",monitor_h-window_h)" },
  }
  if width then
    rule.size = { "min(" .. width .. ",monitor_w)", "min(" .. height .. ",monitor_h)" }
  end
  hl.window_rule(rule)
end

local f = io.open(position_file, "r")
if f then
  local line = f:read("l") or ""
  f:close()
  local x, y, width, height = line:match("^(%d+) (%d+) (%d+) (%d+)$")
  if not x then x, y = line:match("^(%d+) (%d+)$") end -- older file: only the spot
  if x then place(x, y, width, height) end
end

hl.on("window.close", function(w)
  if w.class ~= "io.github.kiet-ta.takenote" or not w.monitor then return end
  local x = math.max(0, math.floor(w.at.x - w.monitor.x))
  local y = math.max(0, math.floor(w.at.y - w.monitor.y))
  local width, height = math.floor(w.size.x), math.floor(w.size.y)
  place(x, y, width, height)
  local out = io.open(position_file, "w")
  if out then
    out:write(x, " ", y, " ", width, " ", height, "\n")
    out:close()
  end
end)
```

(Đã kiểm tra trên Hyprland 0.56.2 với một màn hình: vị trí và cỡ còn giữ sau khi ẩn, vị trí còn giữ sau `hyprctl reload` và được kéo vào trong màn hình. Chưa thử với màn hình thứ hai.)

Nếu bạn dùng `hyprland.conf` kiểu cũ, hãy chuyển ba quy tắc trên sang cú pháp của phiên bản Hyprland bạn đang dùng; phần đó chưa được thử ở đây.
Class cửa sổ (app id Wayland) là `io.github.kiet-ta.takenote`.

## Cách dùng

| Phím | Việc |
|---|---|
| `` SUPER+` `` | Hiện hoặc ẩn note, vẫn trang đang viết |
| `Esc` | Đóng danh sách hoặc ô đổi tên; không có gì mở thì lưu, ẩn, và lần mở sau là trang mới. Khi bộ gõ đang giữ một từ chưa chốt, `Esc` dành cho bộ gõ trước |
| `Ctrl+K` | Danh sách và tìm kiếm (mới nhất ở trên); `Enter` mở, `Lên`/`Xuống` di chuyển; tick ô để gộp |
| `Ctrl+V` | Dán chữ, hoặc lưu và hiện ảnh đang có trên clipboard |
| `Ctrl+R` | Đổi tên ghi chú (để trống: lại theo dòng đầu) |
| `Ctrl+B` | In đậm đoạn chọn; không chọn gì thì bật/tắt đậm khi đang gõ |
| `Ctrl+Shift+K` | Xóa dòng hiện tại |
| `Ctrl+Z` / `Ctrl+Shift+Z` | Hoàn tác / làm lại |
| `Ctrl+S` | Xuất ghi chú ra PDF A4 (mở hộp thoại chọn chỗ lưu) |
| `Ctrl+N` | Lưu trang này và mở trang mới |

Chuột: kéo trên dòng chữ là bôi chọn. Kéo ở lề đỏ hoặc phần giấy trống dưới dòng cuối là di chuyển tờ giấy (con trỏ đổi thành bàn tay).

Dòng lệnh: `takenote` (bật/tắt), `takenote --background` (chạy nền, không hiện cửa sổ), `takenote --quit` (lưu và thoát), `takenote <file.md>` (mở một ghi chú). Đặt `TAKENOTE_DIR` để lưu ghi chú ở thư mục khác `~/notes`.

## Hạn chế đã biết

- Mới thử trên một máy (Arch Linux, Hyprland 0.56.2, GTK 4.24.1, tỉ lệ màn hình 1,25, fcitx5-bamboo); máy khác có thể khác.
- Thỉnh thoảng Hyprland mở cửa sổ mà không chuyển focus. Ứng dụng xin focus lại sau 150, 400 và 800 ms. Trong một lần chạy 40 vòng, cửa sổ luôn có focus trong vòng 1 giây; đó là mẫu đo, không phải bảo đảm.
- Ẩn cửa sổ bằng phím tắt đúng lúc bộ gõ đang giữ một từ chưa chốt (Telex giữ từ cho đến khi bấm cách) có thể làm mất từ đó.
- Nếu tiến trình bị tắt bằng SIGTERM, có thể mất tối đa khoảng 1 giây chữ gõ cuối. `takenote --quit` thì lưu trước.
- Nếu hộp thoại lưu PDF của `Ctrl+S` mở trực tiếp trong tiến trình takenote (không qua `xdg-desktop-portal`), rule Hyprland chỉ khớp theo `class` có thể ép hộp thoại nhỏ thành `346×311`. Nếu gặp, thêm `title = "^takenote$"` vào phần `match` của window rule.
- Kích thước, màu và phím tắt cố định trong mã nguồn, không có file cài đặt.
- Chưa có soạn thảo kiểu vi, ảnh hay đồng bộ.

## Tài liệu

- [Kiến trúc và quyết định thiết kế](docs/ARCHITECTURE.md) (tiếng Anh)
- [Kiểm thử và kết quả đo](docs/TESTING.md) (tiếng Anh)
- [Đóng góp](CONTRIBUTING.md), [Quy tắc ứng xử](CODE_OF_CONDUCT.md), [Chính sách bảo mật](SECURITY.md), [Lịch sử thay đổi](CHANGELOG.md)

## Giấy phép

[MIT](LICENSE)

Chương trình nhúng font KaTeX (qua `ratex-katex-fonts`, [SIL OFL 1.1](assets/fonts/KaTeX-OFL.txt)) và Latin Modern Roman ([GUST Font License](assets/fonts/GUST-FONT-LICENSE.txt)) để vẽ công thức.
