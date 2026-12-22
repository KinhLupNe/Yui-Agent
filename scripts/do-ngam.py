"""Dựng ảnh thử ngắm cho `aim_bench`: hai màn hình giả 1920x1080 (một bảng
tính, một trang cài đặt) và danh sách chỗ thật của từng thứ trên đó.

  python scripts/do-ngam.py THU_MUC     (cần Pillow và Microsoft Edge)

Không chụp màn hình của ai: mọi thứ trong ảnh do file này vẽ ra.
"""
import html, os, subprocess, sys, time
from PIL import Image

EDGE = os.path.join(os.environ.get("ProgramFiles(x86)", ""), r"Microsoft\Edge\Application\msedge.exe")
W, H = 1920, 1080


class Page:
    def __init__(self):
        self.out, self.things = [], []

    def box(self, x, y, w, h, text="", css="", name=None):
        self.out.append(f'<div style="left:{x}px;top:{y}px;width:{w}px;height:{h}px;line-height:{h}px;{css}">{html.escape(text)}</div>')
        if name:
            self.things.append((name, x, y, w, h))

    def save(self, folder, stem):
        page = os.path.join(folder, stem + ".html")
        png = os.path.join(folder, stem + ".png")
        with open(page, "w", encoding="utf-8") as f:
            f.write('<!doctype html><meta charset="utf-8"><style>body{margin:0;background:#fff;font:14px "Segoe UI"}'
                    "div{position:absolute;box-sizing:border-box;white-space:nowrap;overflow:hidden;text-align:center}</style>" + "".join(self.out))
        subprocess.run([EDGE, "--headless", "--disable-gpu", "--hide-scrollbars", "--force-device-scale-factor=1",
                        f"--user-data-dir={os.path.join(folder, 'edge-' + stem)}", f"--window-size={W},{H}", f"--screenshot={png}",
                        "file:///" + page.replace("\\", "/")], check=True, capture_output=True, timeout=60)
        # Edge can hand the page to another process and return early.
        until = time.time() + 20
        while not os.path.exists(png) and time.time() < until:
            time.sleep(0.2)
        time.sleep(0.3)
        Image.open(png).convert("RGB").crop((0, 0, W, H)).save(os.path.join(folder, stem + ".ppm"))
        with open(os.path.join(folder, stem + ".tsv"), "w", encoding="utf-8") as f:
            f.writelines(f"{n}\t{x},{y},{w},{h}\n" for n, x, y, w, h in self.things)


def sheet():
    p = Page()
    p.box(0, 0, W, 40, "Sổ thu chi - Bảng tính", "background:#1d6f42;color:#fff")
    x = 20
    for t in ["Tệp", "Trang đầu", "Chèn", "Công thức", "Dữ liệu", "Xem"]:
        w = 30 + 9 * len(t)
        p.box(x, 44, w, 32, t, name=f"tab {t}" if t in ("Chèn", "Dữ liệu") else None)
        x += w + 8
    icons = [("B", "chữ đậm B", "font-weight:700"), ("I", "chữ nghiêng I", "font-style:italic"), ("U", "gạch chân U", "text-decoration:underline"),
             ("Σ", "tính tổng Σ", ""), ("%", "phần trăm %", ""), ("★", "ngôi sao ★", ""), ("⚙", "bánh răng ⚙", "")]
    for i, (t, n, css) in enumerate(icons):
        p.box(24 + i * 74, 92, 34, 34, t, "border:1px solid #999;font-size:18px;" + css, f"nút {n}" if t in "BΣ★⚙" else None)
    p.box(1700, 90, 120, 36, "Chia sẻ", "background:#1d6f42;color:#fff", "nút Chia sẻ")
    top, left, cw, rh = 200, 40, 96, 25
    cols = "ABCDEFGHIJKLMNOPQRS"
    want = {"A1", "B2", "C7", "A12", "F4", "H18", "D25", "M9", "B30", "K2"}
    for c, letter in enumerate(cols):
        p.box(left + c * cw, top - rh, cw, rh, letter, "background:#e6e6e6;border:1px solid #ccc")
    for r in range(32):
        p.box(0, top + r * rh, left, rh, str(r + 1), "background:#e6e6e6;border:1px solid #ccc")
        for c, letter in enumerate(cols):
            cell = f"{letter}{r + 1}"
            p.box(left + c * cw, top + r * rh, cw, rh, "", "border:1px solid #ddd", f"ô {cell} của bảng tính" if cell in want else None)
    return p


def settings():
    p = Page()
    p.box(0, 0, W, 56, "", "background:#2b2f3a")
    p.box(24, 10, 180, 36, "Cài đặt", "color:#fff;font-size:20px")
    p.box(700, 12, 460, 32, "Tìm trong cài đặt", "background:#fff;border-radius:16px;color:#888", "ô Tìm trong cài đặt")
    p.box(1850, 12, 32, 32, "✕", "color:#fff;font-size:18px", "nút đóng ✕ góc phải trên")
    p.box(1790, 12, 32, 32, "?", "color:#fff;font-size:18px", "nút trợ giúp ?")
    for i, t in enumerate(["Chung", "Giao diện", "Thông báo", "Âm thanh", "Quyền riêng tư", "Tài khoản", "Giới thiệu"]):
        p.box(0, 90 + i * 48, 260, 40, t, "background:#f2f2f2", f"mục {t} ở cột trái" if i in (1, 4, 6) else None)
    p.box(320, 90, 600, 50, "Âm thanh", "font-size:30px;text-align:left")
    for i, t in enumerate(["Âm báo tin nhắn", "Âm bàn phím", "Rung khi gọi", "Đọc to thông báo"]):
        y = 180 + i * 70
        p.box(320, y, 400, 30, t, "text-align:left;font-size:16px")
        p.box(1100, y, 52, 28, "", f"border-radius:14px;background:{'#2a7de1' if i % 2 else '#bbb'}", f"công tắc của dòng {t}")
    for i, t in enumerate(["Nhỏ", "Vừa", "Lớn"]):
        x = 320 + i * 140
        p.box(x, 490, 20, 20, "", "border:2px solid #666;border-radius:10px", f"nút tròn chọn cỡ {t}" if i != 1 else None)
        p.box(x + 28, 485, 80, 30, t, "text-align:left;font-size:16px")
    p.box(320, 600, 140, 40, "Nghe thử", "border:1px solid #888", "nút Nghe thử")
    p.box(1560, 980, 120, 40, "Huỷ", "border:1px solid #888", "nút Huỷ")
    p.box(1700, 980, 160, 40, "Lưu thay đổi", "background:#2a7de1;color:#fff", "nút Lưu thay đổi")
    p.box(320, 900, 240, 24, "Khôi phục mặc định", "color:#2a7de1;text-decoration:underline;text-align:left", "link Khôi phục mặc định")
    return p


folder = os.path.abspath(sys.argv[1])
os.makedirs(folder, exist_ok=True)
sheet().save(folder, "bang-tinh")
settings().save(folder, "cai-dat")
print("xong:", folder)
