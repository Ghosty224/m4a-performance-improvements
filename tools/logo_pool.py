import itertools
import struct
import sys
import zlib

SIZE = 256
PAGE = 0x1000
BLOCKS = SIZE // 4
TILE_BLOCKS = 16
TILE_BITS_X = (6, 7, 9, 11)
TILE_BITS_Y = (4, 5, 8, 10)
BC3 = 77
MASK = (1 << 64) - 1


def main():
    name, source, target = sys.argv[1:4]
    pixels = tile([bc3(block) for block in blocks(read_png(source))])
    with open(target, "wb") as file:
        file.write(pool(name, pixels))
    print(f"{target}: {name} is {murmur64(name.lower().encode()):#018x}")


def pool(name, pixels):
    texture = struct.pack("<IIII", (SIZE - 1) | (SIZE - 1) << 14 | 1 << 28, BC3 << 3 | 1 << 21 | 2 << 23, 1, 0)
    table = texture + struct.pack("<Q", murmur64(name.lower().encode()))
    listing = struct.pack("<4sIII", b"ETPF", 634, 1, len(texture)) + table
    packed = zlib.compress(pixels, 9)
    pad = -len(packed) % 256
    start = 0x100 + PAGE
    end = start + len(packed) + pad
    top = PAGE + len(pixels)
    header = struct.pack("<4sIQ", b"RDS5", 3, 22 << 56 | top)
    header += struct.pack("<QQQ", chunk(0x100, 0, 0, 0), chunk(start, 8, PAGE, pad), chunk(end, 8, top, pad))
    return header.ljust(0x100, b"\0") + listing.ljust(PAGE, b"\0") + packed + bytes(pad)


def chunk(offset, codec, address, pad):
    return offset // 256 | codec << 26 | address // PAGE << 30 | pad << 52


def tile(rows):
    out = bytearray(BLOCKS * BLOCKS * 16)
    for y, x in itertools.product(range(BLOCKS), repeat=2):
        at = (y // TILE_BLOCKS * (BLOCKS // TILE_BLOCKS) + x // TILE_BLOCKS) * PAGE
        at |= sum((x >> i & 1) << bit for i, bit in enumerate(TILE_BITS_X))
        at |= sum((y >> i & 1) << bit for i, bit in enumerate(TILE_BITS_Y))
        out[at:at + 16] = rows[y * BLOCKS + x]
    return bytes(out)


def blocks(pixels):
    for y, x in itertools.product(range(0, SIZE, 4), repeat=2):
        yield [pixels[(y + j) * SIZE + x + i] for j in range(4) for i in range(4)]


def bc3(block):
    high, low = max(itertools.combinations(set(block), 2), key=lambda pair: distance(*pair), default=(block[0], block[0]))
    first, second = sorted((to_565(high), to_565(low)), reverse=True)
    a, b = from_565(first), from_565(second)
    palette = [a, b, mix(a, b), mix(b, a)]
    indices = 0
    for i, pixel in enumerate(block):
        indices |= min(range(4), key=lambda n: distance(pixel, palette[n])) << 2 * i
    return b"\xff\xff" + bytes(6) + struct.pack("<HHI", first, second, indices)


def distance(a, b):
    return sum((x - y) ** 2 for x, y in zip(a, b))


def mix(a, b):
    return tuple((2 * x + y) // 3 for x, y in zip(a, b))


def to_565(color):
    r, g, b = color
    return (r * 31 + 127) // 255 << 11 | (g * 63 + 127) // 255 << 5 | (b * 31 + 127) // 255


def from_565(value):
    return ((value >> 11) * 255 // 31, (value >> 5 & 63) * 255 // 63, (value & 31) * 255 // 31)


def read_png(path):
    with open(path, "rb") as file:
        data = file.read()
    width, height, depth, color = struct.unpack_from(">IIBB", data, 16)
    channels = {2: 3, 6: 4}.get(color)
    if (width, height, depth) != (SIZE, SIZE, 8) or channels is None:
        sys.exit(f"{path} must be a {SIZE}x{SIZE} 8-bit RGB or RGBA image")
    packed, at = b"", 8
    while at < len(data):
        length, kind = struct.unpack_from(">I4s", data, at)
        if kind == b"IDAT":
            packed += data[at + 8:at + 8 + length]
        at += length + 12
    raw, stride, above, out = zlib.decompress(packed), SIZE * channels, bytes(SIZE * channels), []
    for y in range(SIZE):
        start = y * (stride + 1)
        row = unfilter(raw[start], bytearray(raw[start + 1:start + 1 + stride]), above, channels)
        out += [tuple(row[i:i + 3]) for i in range(0, stride, channels)]
        above = row
    return out


def unfilter(kind, row, above, channels):
    for i in range(len(row)):
        left = row[i - channels] if i >= channels else 0
        corner = above[i - channels] if i >= channels else 0
        row[i] = row[i] + (0, left, above[i], (left + above[i]) // 2, paeth(left, above[i], corner))[kind] & 255
    return row


def paeth(left, up, corner):
    guess = left + up - corner
    return min((left, up, corner), key=lambda value: abs(guess - value))


def murmur64(data):
    c1, c2 = 0x87C37B91114253D5, 0x4CF5AD432745937F
    h1 = h2 = 0
    full = len(data) // 16 * 16
    for at in range(0, full, 16):
        k1, k2 = struct.unpack_from("<QQ", data, at)
        h1 ^= rotate(k1 * c1, 31) * c2 & MASK
        h1 = (rotate(h1, 27) + h2) * 5 + 0x52DCE729 & MASK
        h2 ^= rotate(k2 * c2, 33) * c1 & MASK
        h2 = (rotate(h2, 31) + h1) * 5 + 0x38495AB5 & MASK
    k1, k2 = struct.unpack("<QQ", data[full:].ljust(16, b"\0"))
    h2 ^= rotate(k2 * c2, 33) * c1 & MASK
    h1 ^= rotate(k1 * c1, 31) * c2 & MASK
    h1, h2 = h1 ^ len(data), h2 ^ len(data)
    h1 = h1 + h2 & MASK
    h2 = h2 + h1 & MASK
    return finish(h1) + finish(h2) & MASK


def rotate(value, by):
    value &= MASK
    return (value << by | value >> 64 - by) & MASK


def finish(value):
    value = (value ^ value >> 33) * 0xFF51AFD7ED558CCD & MASK
    value = (value ^ value >> 33) * 0xC4CEB9FE1A85EC53 & MASK
    return value ^ value >> 33


assert murmur64(b"radio_flash_fm") == 0x3DEBA55F48DFF63C

if __name__ == "__main__":
    main()
