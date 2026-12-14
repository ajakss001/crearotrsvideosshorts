"""Generate premium Apple-style monochrome black & silver icons (icon.png & multi-size favicon.ico)."""

from __future__ import annotations

import struct
from pathlib import Path

import cv2
import numpy as np

FRONTEND_DIR = Path(__file__).resolve().parent.parent / "frontend"


def _rounded_rect_mask(size: int, margin: float, radius: float) -> np.ndarray:
    """Return an anti-aliased float32 mask [0..1] for a squircle/rounded rectangle."""
    yy, xx = np.mgrid[0:size, 0:size].astype(np.float32)
    half = size * 0.5
    inner_half = half - margin - radius
    dx = np.maximum(np.abs(xx - half) - inner_half, 0.0)
    dy = np.maximum(np.abs(yy - half) - inner_half, 0.0)
    dist = np.sqrt(dx * dx + dy * dy) - radius
    # Smooth 1.2px edge antialiasing
    return np.clip(0.5 - dist * 0.9, 0.0, 1.0)


def _draw_master_icon(size: int = 512) -> np.ndarray:
    """Render high-res BGRA icon and downsample with INTER_AREA for ultra-crisp edges."""
    img = np.zeros((size, size, 4), dtype=np.float32)

    # Vertical sleek graphite-to-obsidian gradient background inside rounded squircle
    yy = np.linspace(0.0, 1.0, size, dtype=np.float32)[:, None]
    xx = np.linspace(-1.0, 1.0, size, dtype=np.float32)[None, :]
    radial = np.clip(1.0 - np.sqrt(xx * xx + (yy - 0.15) ** 2) * 0.65, 0.0, 1.0)

    base_val = 16.0 + (1.0 - yy) * 26.0 + radial * 14.0
    img[:, :, 0] = base_val
    img[:, :, 1] = base_val
    img[:, :, 2] = base_val + 1.5  # subtle cool titanium tint

    outer_mask = _rounded_rect_mask(size, margin=size * 0.055, radius=size * 0.21)
    inner_mask = _rounded_rect_mask(size, margin=size * 0.072, radius=size * 0.195)
    rim = np.clip(outer_mask - inner_mask, 0.0, 1.0)

    # Metallic silver rim lighting (stronger at top like anodized aluminum / glass)
    rim_boost = (0.35 + 0.65 * (1.0 - yy)) * 145.0 * rim
    img[:, :, :3] = np.clip(img[:, :, :3] + rim_boost[:, :, None], 0, 255)
    img[:, :, 3] = outer_mask * 255.0

    bgra = np.clip(img, 0, 255).astype(np.uint8)

    # Draw crisp vertical 9:16 frame silhouette + precision play/cut glyph
    cx = size // 2
    cy = size // 2
    frame_w = int(size * 0.34)
    frame_h = int(size * 0.56)
    x1 = cx - frame_w // 2
    y1 = cy - frame_h // 2
    x2 = cx + frame_w // 2
    y2 = cy + frame_h // 2
    corner_r = int(size * 0.055)
    stroke = max(4, int(size * 0.036))

    # Draw rounded frame on an overlay for smooth alpha blending
    overlay = bgra.copy()
    # Frame fill (subtle dark slate)
    pts_inner = _rounded_box_pts(x1, y1, x2, y2, corner_r)
    cv2.fillPoly(overlay, [pts_inner], (36, 36, 40, 255), lineType=cv2.LINE_AA)
    # Crisp titanium-white rounded border
    cv2.polylines(overlay, [pts_inner], True, (242, 242, 247, 255), thickness=stroke, lineType=cv2.LINE_AA)

    # Horizontal precision cut hairline + center play triangle
    cut_y = y1 + int(frame_h * 0.31)
    cv2.line(overlay, (x1 + stroke, cut_y), (x2 - stroke, cut_y), (142, 142, 147, 255), max(2, stroke // 2), cv2.LINE_AA)

    tri_r = int(size * 0.092)
    tri_cy = y1 + int(frame_h * 0.63)
    tri_pts = np.array(
        [
            [cx - int(tri_r * 0.55), tri_cy - int(tri_r * 0.85)],
            [cx - int(tri_r * 0.55), tri_cy + int(tri_r * 0.85)],
            [cx + int(tri_r * 0.95), tri_cy],
        ],
        dtype=np.int32,
    )
    cv2.fillPoly(overlay, [tri_pts], (245, 245, 247, 255), lineType=cv2.LINE_AA)

    # Preserve outer squircle alpha
    overlay[:, :, 3] = bgra[:, :, 3]
    return overlay


def _rounded_box_pts(x1: int, y1: int, x2: int, y2: int, r: int, steps: int = 10) -> np.ndarray:
    pts: list[list[int]] = []
    corners = [
        (x2 - r, y1 + r, -90, 0),
        (x2 - r, y2 - r, 0, 90),
        (x1 + r, y2 - r, 90, 180),
        (x1 + r, y1 + r, 180, 270),
    ]
    for ccx, ccy, a_start, a_end in corners:
        for i in range(steps + 1):
            ang = np.deg2rad(a_start + (a_end - a_start) * (i / steps))
            pts.append([int(round(ccx + r * np.cos(ang))), int(round(ccy + r * np.sin(ang)))])
    return np.array(pts, dtype=np.int32)


def _write_ico_from_pngs(png_entries: list[tuple[int, bytes]], out_path: Path) -> None:
    """Pack PNG-encoded icon frames into a valid Windows multi-size .ico file."""
    count = len(png_entries)
    header = struct.pack("<HHH", 0, 1, count)
    offset = 6 + 16 * count
    dir_entries = bytearray()
    payload = bytearray()

    for size, data in png_entries:
        dim_byte = 0 if size >= 256 else size
        dir_entries.extend(struct.pack("<BBBBHHII", dim_byte, dim_byte, 0, 0, 1, 32, len(data), offset))
        payload.extend(data)
        offset += len(data)

    out_path.write_bytes(bytes(header) + bytes(dir_entries) + bytes(payload))


def main() -> None:
    FRONTEND_DIR.mkdir(parents=True, exist_ok=True)
    master = _draw_master_icon(512)

    icon_256 = cv2.resize(master, (256, 256), interpolation=cv2.INTER_AREA)
    cv2.imwrite(str(FRONTEND_DIR / "icon.png"), icon_256)

    png_entries: list[tuple[int, bytes]] = []
    for sz in (16, 32, 48, 256):
        resized = icon_256 if sz == 256 else cv2.resize(master, (sz, sz), interpolation=cv2.INTER_AREA)
        ok, buf = cv2.imencode(".png", resized)
        if not ok:
            raise RuntimeError(f"Failed to encode {sz}x{sz} icon frame")
        png_entries.append((sz, buf.tobytes()))

    _write_ico_from_pngs(png_entries, FRONTEND_DIR / "favicon.ico")
    print(f"Generated {FRONTEND_DIR / 'icon.png'} and {FRONTEND_DIR / 'favicon.ico'}")


if __name__ == "__main__":
    main()
