"""PNG writing with its own deflate, so the bytes match on every machine.

`zlib.compress` output differs between zlib builds (zlib, zlib-ng, a vendor's).
This module emits one fixed-Huffman block from a greedy matcher, which depends
on nothing but the input. Chunks are IHDR, IDAT and IEND only: no colour-space
chunk, no timestamp.
"""

import struct
import zlib

GREY, RGB = 0, 2

_LENGTH_BASE = (3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43,
                51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258)
_LENGTH_EXTRA = (0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3,
                 4, 4, 4, 4, 5, 5, 5, 5, 0)
_DIST_BASE = (1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257,
              385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289,
              16385, 24577)
_DIST_EXTRA = (0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8,
               9, 9, 10, 10, 11, 11, 12, 12, 13, 13)


class _Bits:
    def __init__(self):
        self.out = bytearray()
        self.hold = 0
        self.count = 0

    def put(self, value, width):
        """Append `width` bits of `value`, least significant first."""
        self.hold |= value << self.count
        self.count += width
        while self.count >= 8:
            self.out.append(self.hold & 0xFF)
            self.hold >>= 8
            self.count -= 8

    def code(self, value, width):
        """Append a Huffman code, which the format stores most significant first."""
        self.put(int(format(value, "0{}b".format(width))[::-1], 2), width)

    def symbol(self, value):
        if value < 144:
            self.code(0x30 + value, 8)
        elif value < 256:
            self.code(0x190 + value - 144, 9)
        elif value < 280:
            self.code(value - 256, 7)
        else:
            self.code(0xC0 + value - 280, 8)

    def finish(self):
        if self.count:
            self.out.append(self.hold & 0xFF)
        return bytes(self.out)


def _slot(table, value):
    index = 0
    while index + 1 < len(table) and table[index + 1] <= value:
        index += 1
    return index


def _deflate(data):
    bits = _Bits()
    bits.put(1, 1)  # last block
    bits.put(1, 2)  # fixed Huffman
    seen = {}
    at, end = 0, len(data)
    while at < end:
        best_length, best_distance = 0, 0
        key = data[at:at + 3]
        candidates = seen.get(key, ()) if len(key) == 3 else ()
        for start in reversed(candidates):
            if at - start > 32768:
                break
            length = 0
            while length < 258 and at + length < end and data[start + length] == data[at + length]:
                length += 1
            if length > best_length:
                best_length, best_distance = length, at - start
        step = best_length if best_length >= 3 else 1
        if best_length >= 3:
            slot = _slot(_LENGTH_BASE, best_length)
            bits.symbol(257 + slot)
            bits.put(best_length - _LENGTH_BASE[slot], _LENGTH_EXTRA[slot])
            slot = _slot(_DIST_BASE, best_distance)
            bits.code(slot, 5)
            bits.put(best_distance - _DIST_BASE[slot], _DIST_EXTRA[slot])
        else:
            bits.symbol(data[at])
        for position in range(at, at + step):
            chain = seen.setdefault(data[position:position + 3], [])
            chain.append(position)
            if len(chain) > 32:
                del chain[0]
        at += step
    bits.symbol(256)
    return b"\x78\x01" + bits.finish() + struct.pack(">I", zlib.adler32(data) & 0xFFFFFFFF)


def png_bytes(rows, colour_type):
    """`rows` of texels as an 8-bit PNG: ints for GREY, 3-tuples for RGB."""

    def chunk(tag, data):
        body = tag + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body) & 0xFFFFFFFF)

    if colour_type == GREY:
        lines = [b"\x00" + bytes(row) for row in rows]
    else:
        lines = [b"\x00" + bytes(value for texel in row for value in texel) for row in rows]
    header = struct.pack(">IIBBBBB", len(rows[0]), len(rows), 8, colour_type, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"IDAT", _deflate(b"".join(lines)))
        + chunk(b"IEND", b"")
    )
