#!/usr/bin/env python3
"""Print the Gear table used by src/cdc.rs.

Entry i is the first 8 bytes (big endian) of MD5 over 64 copies of byte i.
That is the construction in the destor C code that the FastCDC authors
published, and the one fastcdc-rs uses, so cut points match both.
"""
import hashlib

values = [
    int.from_bytes(hashlib.md5(bytes([i]) * 64).digest()[:8], "big")
    for i in range(256)
]
for row in range(0, 256, 4):
    print("    " + ", ".join(f"0x{v:016x}" for v in values[row : row + 4]) + ",")
