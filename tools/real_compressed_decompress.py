#!/usr/bin/env python3
"""The decompressor `tests/real_compressed.rs` supplies to kmodkit: input on stdin, output on stdout.

    python tools/real_compressed_decompress.py <gzip|xz|zstd> <max_output>

Python 3.14 standard library only (`zlib`, `lzma`, `compression.zstd`). Exit status: 0 and the bytes on stdout; 1 the input
is not a complete stream of that format (the message is on stderr); 2 usage; 3 the output would exceed max_output, in which
case nothing is written.

The reader is deliberately strict where kmod 34.4 is lenient or the reverse is documented in docs/real-compressed.md: a
stream may consist of several members (gzip), streams (xz) or frames (zstd), and is refused when it is cut short or when
bytes other than zero padding follow the last one. It never produces more than max_output + 1 bytes before it stops.
"""

from __future__ import annotations

import sys
import zlib

CHUNK = 1 << 16


class Truncated(Exception):
    pass


class TooBig(Exception):
    pass


def room(out: bytearray, cap: int) -> int:
    left = cap + 1 - len(out)
    if left <= 0:
        raise TooBig
    return left


def take(out: bytearray, piece: bytes, cap: int) -> None:
    out += piece
    if len(out) > cap:
        raise TooBig


def zero_pad(rest: bytes) -> bool:
    return not rest.strip(b"\0")


def gzip_members(data: bytes, cap: int) -> bytes:
    out = bytearray()
    rest = data
    while rest and not zero_pad(rest):
        d = zlib.decompressobj(wbits=31)  # gzip wrapper
        buf = rest
        while True:
            take(out, d.decompress(buf, room(out, cap)), cap)
            if d.eof:
                break
            buf = d.unconsumed_tail
            if not buf:
                raise Truncated("gzip member is cut short")
        rest = d.unused_data
    if not data:
        raise Truncated("empty input")
    return bytes(out)


def pull(factory, data: bytes, cap: int, what: str) -> bytes:
    """xz and zstd decompressors share an interface: decompress(data, max_length), eof, needs_input, unused_data."""
    out = bytearray()
    rest = data
    if not data:
        raise Truncated("empty input")
    while rest and not zero_pad(rest):
        d = factory()
        take(out, d.decompress(rest, room(out, cap)), cap)
        while not d.eof and not d.needs_input:
            take(out, d.decompress(b"", room(out, cap)), cap)
        if not d.eof:
            raise Truncated(f"{what} stream is cut short")
        rest = d.unused_data
    return bytes(out)


def main() -> int:
    if len(sys.argv) != 3 or sys.argv[1] not in ("gzip", "xz", "zstd"):
        print(__doc__, file=sys.stderr)
        return 2
    fmt, cap = sys.argv[1], min(int(sys.argv[2]), 1 << 40)  # the decompressors take a C ssize_t
    data = sys.stdin.buffer.read()
    try:
        if fmt == "gzip":
            out = gzip_members(data, cap)
        elif fmt == "xz":
            import lzma

            out = pull(lambda: lzma.LZMADecompressor(format=lzma.FORMAT_XZ), data, cap, "xz")
        else:
            from compression import zstd

            out = pull(zstd.ZstdDecompressor, data, cap, "zstd")
    except TooBig:
        print("output above max_output", file=sys.stderr)
        return 3
    except Truncated as e:
        print(str(e), file=sys.stderr)
        return 1
    except Exception as e:  # zlib.error, lzma.LZMAError, compression.zstd.ZstdError, ...
        print(f"{type(e).__name__}: {e}", file=sys.stderr)
        return 1
    sys.stdout.buffer.write(out)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
