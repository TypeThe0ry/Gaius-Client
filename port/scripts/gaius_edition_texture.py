#!/usr/bin/env python3
"""Deterministic generator for the Gaius original "JAVA ON WEB EDITION" title texture."""

from __future__ import annotations

import struct
import zlib

# Original hand-drawn pixel-art palette (8 RGBA colors) for the 2x2-scaled 256x32 title grid.
_PALETTE = {
    '.': bytes([0, 0, 0, 0]),
    'a': bytes([0, 0, 0, 232]),
    'k': bytes([0, 0, 0, 255]),
    'd': bytes([61, 57, 56, 255]),
    's': bytes([112, 102, 98, 255]),
    'm': bytes([184, 174, 170, 255]),
    'l': bytes([208, 197, 192, 255]),
    'h': bytes([235, 226, 223, 255]),
}
_FILTERS = '0012424242424242424242424242424242424242424242421242220000000000'
# Rows 1..26 (of 0..31) in the 256x32 2x2-scaled grid; rows 0 and 27..31 are transparent.
_ROWS = (
    '...kkkkkkkkkkkk....kkkkkkkk....kkkkkk....kkkkkk....kkkkkkkk............kkkkkkkkkkkk..kkkkkk....kkkkkk......kkkkkk........kkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkk..........kkkkkkkkkkkkkkkkkkkkkkkkkk....kkkkkkkkkkkkkkkkkkkkkkkkkkkkkk..kkkkkkkkkkkk..kkkkkk....kkkkkk.',
    '...khhhhhhhhhhk....khhhhhhk....khhhhk....khhhhk....khhhhhhk............khhhhhhhhhhk..khhhhk....khhhhk......khhhhk........khhhhkkhhhhhhhhhhhhkkhhhhhhhhhhk..........khhhhhhhhhhhhkkhhhhhhhhhhk....khhhhhhkkhhhhhhhhhhhhkkhhhhhhk..khhhhhhhhhhk..khhhhk....khhhhk.',
    '...kmmmmmmllllk..kkkllmmllkkk..kllllk....kllllk..kkkllmmllkkk........kkkllmmmmmmllkkkkllllkkk..kllllk......kllllk........kllllkkllllmmmmmmmmkkllllmmmmllkkk........kllllmmmmmmmmkkllllmmmmllkkk..kmmllmmkkmmmmllllmmmmkkmmllmmkkkkllmmmmmmllkkkkllllkkk..kllllk.',
    '...kssssssllllk..khhllssllhhk..kllllk....kllllk..khhllssllhhk........khhllssssssllhhkkllllhhk..kllllk......kllllk........kllllkkllllsssssssskkllllssssllhhk........kllllsssssssskkllllssssllhhk..kssllsskkssssllllsssskkssllsskkhhllssssssllhhkkllllhhk..kllllk.',
    '...kkkkkkkllllkkkkllmmkkmmllkkkkllllk....kllllkkkkllmmkkmmllkkk......kllllkkkkkkllllkkllllllk..kllllk......kllllk........kllllkkllllkkkkkkkkkkllllkkkkmmllkkk......kllllkkkkkkkkkkllllkkkkmmllkkkkkkllkkkkkkkkllllkkkkkkkkllkkkkllllkkkkkkllllkkllllllk..kllllk.',
    '...kddddddllllkkhhllssddssllhhkkllllk....kllllkkhhllssddssllhhk......kllllddddddllllkkllllllk..kllllk......kllllk........kllllkkllllddddddddkkllllddddssllhhk......kllllddddddddkkllllddddssllhhkkddllddkkddddllllddddkkddllddkkllllddddddllllkkllllllk..kllllk.',
    '...kddddddllllkkllllddddddllllkkllllk....kllllkkllllddddddllllk......kllllddddddllllkkllllllkkkkllllk......kllllk........kllllkkllllddddddddkkllllddddddllmmk......kllllddddddddkkllllddddddllllkkddllddkkddddllllddddkkddllddkkllllddddddllllkkllllllkkkkllllk.',
    '...kkkkkkkllllkkllllddkkddllllkkllllk....kllllkkllllddkkddllllk......kllllkkkkkkllllkkllllllhhkkllllk......kllllk........kllllkkllllkkkkkkkkkkllllkkkkhhllssk......kllllkkkkkkkkkkllllkkkkddllllkkkkllkkkkkkkkllllkkkkkkkkllkkkkllllkkkkkkllllkkllllllhhkkllllk.',
    '...aaaaaakllllkkllllddkkddllllkkmmllk....kllmmkkllllddkkddllllk......kllllkaaaakllllkkllllmmllkkllllk......kllllk..kkkk..kllllkkllllkkkkkkkaakllllkkkkllmmkkk......kllllkkkkkkkaakllllkaakddllllkaakllkaaaaaakllllkaaaaaakllkaakllllkaaaakllllkkllllmmllkkllllk.',
    '...aaaaaakllllkkllllkkkkkkllllkkssllk....kllsskkllllkkkkkkllllk......kllllkaaaakllllkkllllssllkkllllk......kllllk..khhk..kllllkkllllhhhhhhkaakllllhhhhllssddk......kllllhhhhhhkaakllllkaakkkllllkaakllkaaaaaakllllkaaaaaakllkaakllllkaaaakllllkkllllssllkkllllk.',
    '.........kllllkkllllkkkkkkllllkkddllkkkkkkllddkkllllkkkkkkllllk......kllllk....kllllkkllllddllkkllllk......kllllkkkkllkkkkllllkkllllmmmmmmk..kllllmmmmllddddk......kllllmmmmmmk..kllllk..aakllllk..kllk......kllllk......kllk..kllllk....kllllkkllllddllkkllllk.',
    '.........kllllkkllllhhhhhhllllkkddllhhkkhhllddkkllllhhhhhhllllk......kllllk....kllllkkllllddllhhllllk......kllllkkhhllhhkkllllkkllllssssssk..kllllssssllhhkkk......kllllssssssk..kllllk..aakllllk..kllk......kllllk......kllk..kllllk....kllllkkllllddllhhllllk.',
    '.kkkkkk..kllllkkllllmmmmmmllllkkddmmllkkllmmddkkllllmmmmmmllllk......kllllk....kllllkkllllddmmllllllk......kllllkkllmmllkkllllkkllllkkkkkkk..kllllkkkkmmllkkk......kllllkkkkkkk..kllllk....kllllk..kllk......kllllk......kllk..kllllk....kllllkkllllddmmllllllk.',
    '.khhhhk..kllllkkllllssssssllllkkkkssllkkllsskkkkllllssssssllllk......kllllk....kllllkkllllkkssllllllk......kllllkkllssllkkllllkkllllddddddk..kllllddddssllhhk......kllllddddddk..kllllk....kllllk..kllk......kllllk......kllk..kllllk....kllllkkllllkkssllllllk.',
    '.kllllk..kllllkkllllkkkkkkllllkaakddllkkllddkaakllllkkkkkkllllk......kllllk....kllllkkllllkkddllllllk......kmmllkkllddllkkllmmkkllllddddddk..kllllddddddllllk......kllllddddddk..kllllk..kkkllmmk..kllk......kllllk......kllk..kllllk....kllllkkllllkkddllllllk.',
    '.kllllk..kllllkkllllddddddllllkaakddllhhllddkaakllllddddddllllk......kllllk....kllllkkllllkkddllllllk......kssllhhllddllhhllsskkllllkkkkkkk..kllllkkkkddllllk......kllllkkkkkkk..kllllk..khhllssk..kllk......kllllk......kllk..kllllk....kllllkkllllkkddllllllk.',
    '.kmmllkkkkllmmkkllllddddddllllk..kddmmllmmddk..kllllddddddllllk......kmmllkkkkkkllmmkkllllkkddmmllllk......kddllllmmddmmllllddkkllllkkkkkkkkkkllllkkkkddllmmk......kllllkkkkkkkkkkllllkkkkllmmddkkkkllkkk....kllllk....kkkllkkkkmmllkkkkkkllmmkkllllkkddmmllllk.',
    '.kssllhhhhllsskkllllkkkkkkllllk..kkkssllsskkk..kllllkkkkkkllllk......kssllhhhhhhllsskkllllkkkkssllllk......kddllllsskkssllllddkkllllhhhhhhhhkkllllhhhhhhllssk......kllllhhhhhhhhkkllllhhhhllssddkkhhllhhk....kllllk....khhllhhkkssllhhhhhhllsskkllllkkkkssllllk.',
    '.kddmmmmmmmmddkkmmmmkaaaakmmmmk..aakddmmddkaa..kmmmmkaaaakmmmmk......kddmmmmmmmmmmddkkmmmmkaakddmmmmk......kddmmmmddkkddmmmmddkkmmmmmmmmmmmmkkmmmmmmmmmmmmddk......kmmmmmmmmmmmmkkmmmmmmmmmmddddkkmmmmmmk....kmmmmk....kmmmmmmkkddmmmmmmmmmmddkkmmmmkaakddmmmmk.',
    '.kddssssssssddkksssskaaaakssssk..aakddssddkaa..ksssskaaaakssssk......kddssssssssssddkksssskaakddssssk......kkkssssddkkddsssskkkksssssssssssskkssssssssssssddk......ksssssssssssskkssssssssssddkkkkssssssk....kssssk....ksssssskkddssssssssssddkksssskaakddssssk.',
    '.kddddkkkkddddkkddddk....kddddk....kddddddk....kddddk....kddddk......kddddkkkkkkddddkkddddk..kddddddk......aakddddddkkddddddkaakddddkkkkkkkkkkddddkkkkkkddddk......kddddkkkkkkkkkkddddkkkkddddkaakkkddkkk....kddddk....kkkddkkkkddddkkkkkkddddkkddddk..kddddddk.',
    '.kkkddddddddkkkkddddk....kddddk....kkkddkkk....kddddk....kddddk......kkkddddddddddkkkkddddk..kkkddddk......aakddddkkkkkkddddkaakddddddddddddkkddddddddddddkkk......kddddddddddddkkddddddddddkkkaakddddddk....kddddk....kddddddkkkkddddddddddkkkkddddk..kkkddddk.',
    '.aakddddddddkaakddddk....kddddk....aakddkaa....kddddk....kddddk......aakddddddddddkaakddddk..aakddddk........kddddkaaaakddddk..kddddddddddddkkddddddddddddkaa......kddddddddddddkkddddddddddkaa..kddddddk....kddddk....kddddddkaakddddddddddkaakddddk..aakddddk.',
    '.aakkkkkkkkkkaakkkkkk....kkkkkk....aakkkkaa....kkkkkk....kkkkkk......aakkkkkkkkkkkkaakkkkkk..aakkkkkk........kkkkkkaaaakkkkkk..kkkkkkkkkkkkkkkkkkkkkkkkkkkkaa......kkkkkkkkkkkkkkkkkkkkkkkkkkaa..kkkkkkkk....kkkkkk....kkkkkkkkaakkkkkkkkkkkkaakkkkkk..aakkkkkk.',
    '...aaaaaaaaaa..aaaaaa....aaaaaa......aaaa......aaaaaa....aaaaaa........aaaaaaaaaaaa..aaaaaa....aaaaaa........aaaaaa....aaaaaa..aaaaaaaaaaaaaaaaaaaaaaaaaaaa........aaaaaaaaaaaaaaaaaaaaaaaaaa....aaaaaaaa....aaaaaa....aaaaaaaa..aaaaaaaaaaaa..aaaaaa....aaaaaa.',
    '...aaaaaaaaaa..aaaaaa....aaaaaa......aaaa......aaaaaa....aaaaaa........aaaaaaaaaaaa..aaaaaa....aaaaaa........aaaaaa....aaaaaa..aaaaaaaaaaaaaaaaaaaaaaaaaaaa........aaaaaaaaaaaaaaaaaaaaaaaaaa....aaaaaaaa....aaaaaa....aaaaaaaa..aaaaaaaaaaaa..aaaaaa....aaaaaa.',
)


def _paeth(a: int, b: int, c: int) -> int:
    p = a + b - c
    pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
    if pa <= pb and pa <= pc:
        return a
    return b if pb <= pc else c


def _chunk(ctype: bytes, data: bytes) -> bytes:
    crc = zlib.crc32(ctype + data) & 0xFFFFFFFF
    return struct.pack(">I", len(data)) + ctype + data + struct.pack(">I", crc)


def render_png() -> bytes:
    """Render the 512x64 RGBA PNG deterministically using only the Python standard library."""
    width, height, bpp = 512, 64, 4
    row_bytes = width * bpp
    blank_row = bytes(row_bytes)
    pix = bytearray(height * row_bytes)
    for offset, row in enumerate(_ROWS, start=1):
        line = b"".join(_PALETTE[ch] * 2 for ch in row)
        pix[(offset * 2) * row_bytes:(offset * 2 + 1) * row_bytes] = line
        pix[(offset * 2 + 1) * row_bytes:(offset * 2 + 2) * row_bytes] = line
    raw = bytearray()
    for y in range(height):
        ft = int(_FILTERS[y])
        cur = pix[y * row_bytes:(y + 1) * row_bytes]
        prev = pix[(y - 1) * row_bytes:y * row_bytes] if y > 0 else blank_row
        raw.append(ft)
        if ft == 0:
            raw.extend(cur)
        elif ft == 1:
            raw.extend((cur[i] - (cur[i - bpp] if i >= bpp else 0)) & 0xFF for i in range(row_bytes))
        elif ft == 2:
            raw.extend((cur[i] - prev[i]) & 0xFF for i in range(row_bytes))
        elif ft == 4:
            raw.extend(
                (cur[i] - _paeth(cur[i - bpp] if i >= bpp else 0, prev[i], prev[i - bpp] if i >= bpp else 0)) & 0xFF
                for i in range(row_bytes)
            )
        else:
            raise ValueError(f"unsupported PNG filter type: {ft}")
    compressor = zlib.compressobj(9, zlib.DEFLATED, 15, 8, zlib.Z_FILTERED)
    idat = compressor.compress(bytes(raw)) + compressor.flush()
    ihdr = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + _chunk(b"IHDR", ihdr) + _chunk(b"IDAT", idat) + _chunk(b"IEND", b"")
