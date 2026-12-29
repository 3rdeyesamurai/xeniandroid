#!/usr/bin/env python3
"""Writes the synthetic launch fixtures for the emulator smoke test.

synthetic-guest.xex    A 32-bit big-endian PowerPC ELF holding the hand-assembled
                       program below. Upstream picks the loader by file magic, so
                       the .xex name only makes the library list it. The program
                       has no imports; it reports through the guest `sc`
                       instruction, which the core logs as
                       "Unhandled syscall <r0>!":
                         sum of 1..100          -> Unhandled syscall 5050!
                         7 * 6 through the stack -> Unhandled syscall 42!
                       and then spins, so the title stays in the running state.
synthetic-disc.iso     A disc image (GDFX volume) whose only file, default.xex, is
                       the same program. It launches from a folder picked through
                       the Storage Access Framework, where a loose .xex is not
                       offered.
synthetic-titled.xex   An XEX2 header and nothing else. Its execution-info field
                       carries TITLE_ID, which has a bundled per-title preset, so
                       the core logs "Extracted title_id", loads that preset and
                       then refuses the file: there is no image to load.
synthetic-titled-disc.iso
                       A disc image whose default.xex is that header. It shows the
                       preset being found for a disc image, also when the image
                       comes from a picked folder.
synthetic-invalid.xex  Plain text. The core must refuse it.

No file contains code or data from a real title; the titled fixtures carry a
title ID number and nothing else.

usage: make_synthetic_guest.py <output-dir>
"""
import struct
import sys
from pathlib import Path

LOAD_ADDRESS = 0x82000000
CODE_OFFSET = 0x100
PAGE = 0x10000  # page size of the guest heap that holds images
SECTOR = 2048  # disc image sector size
TITLE_ID = 0x45410968  # app/src/main/assets/profiles/games/45410968.toml

PROGRAM = [
    0x38600000,  # li    r3, 0
    0x38800064,  # li    r4, 100
    0x7C8903A6,  # mtctr r4
    0x7C632214,  # add   r3, r3, r4      <- loop
    0x3884FFFF,  # addi  r4, r4, -1
    0x4200FFF8,  # bdnz  loop
    0x7C601B78,  # mr    r0, r3
    0x44000002,  # sc                    -> Unhandled syscall 5050!
    0x38A00007,  # li    r5, 7
    0x1CA50006,  # mulli r5, r5, 6
    0x90A1FFF8,  # stw   r5, -8(r1)
    0x8001FFF8,  # lwz   r0, -8(r1)
    0x44000002,  # sc                    -> Unhandled syscall 42!
    0x48000000,  # b     .
]


def build_elf() -> bytes:
    code = b"".join(struct.pack(">I", word) for word in PROGRAM)
    ident = b"\x7fELF" + bytes([1, 2, 1]) + bytes(9)  # 32-bit, big-endian, v1
    header = ident + struct.pack(
        ">HHIIIIIHHHHHH",
        2,  # ET_EXEC
        20,  # EM_PPC
        1,
        LOAD_ADDRESS,  # entry
        52,  # program header offset
        0,
        0,
        52,  # ELF header size
        32,  # program header size
        1,  # program header count
        0,
        0,
        0,
    )
    segment = struct.pack(
        ">IIIIIIII",
        1,  # PT_LOAD
        CODE_OFFSET,
        LOAD_ADDRESS,
        LOAD_ADDRESS,
        len(code),
        PAGE,
        5,  # read + execute
        PAGE,
    )
    image = header + segment
    return image + bytes(CODE_OFFSET - len(image)) + code


def build_titled_header() -> bytes:
    info = struct.pack(">IIIIBBBBI", 0, 0, 0, TITLE_ID, 0, 0, 1, 1, 0)
    size = 0x20 + len(info)
    # magic, module flags, header size, reserved, security offset, header count
    header = b"XEX2" + struct.pack(">IIIII", 1, size, 0, size, 1)
    # one optional header: execution info (key 0x00040006) at offset 0x20
    return header + struct.pack(">II", 0x00040006, 0x20) + info


def build_disc(payload: bytes) -> bytes:
    """A GDFX volume at image offset 0: descriptor in sector 32, a one-entry
    root directory in sector 33, default.xex from sector 34."""
    name = b"default.xex"
    descriptor = b"MICROSOFT*XBOX*MEDIA" + struct.pack("<IIQ", 33, SECTOR, 0)
    descriptor = descriptor.ljust(SECTOR - 20, b"\0") + b"MICROSOFT*XBOX*MEDIA"
    # left, right (no siblings), first sector, size, attributes (normal file), name
    entry = struct.pack("<HHIIBB", 0, 0, 34, len(payload), 0x80, len(name)) + name
    root = entry.ljust(SECTOR, b"\xff")
    data = payload.ljust(-(-len(payload) // SECTOR) * SECTOR, b"\0")
    return bytes(32 * SECTOR) + descriptor + root + data


def main() -> int:
    if len(sys.argv) != 2:
        print(__doc__)
        return 2
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    elf = build_elf()
    # The layout the upstream loader reads: magic, PowerPC, entry, one segment.
    assert elf[:4] == b"\x7fELF" and len(elf) == CODE_OFFSET + 4 * len(PROGRAM)
    assert struct.unpack(">HH", elf[16:20]) == (2, 20)
    assert struct.unpack(">I", elf[24:28])[0] == LOAD_ADDRESS
    assert struct.unpack(">I", elf[CODE_OFFSET : CODE_OFFSET + 4])[0] == PROGRAM[0]
    assert sum(range(1, 101)) == 5050
    (out / "synthetic-guest.xex").write_bytes(elf)
    disc = build_disc(elf)
    # What the upstream reader checks: the magic at sector 32, the root table
    # inside the image, and the file's sectors inside the image.
    assert disc[32 * SECTOR :][:20] == b"MICROSOFT*XBOX*MEDIA" and len(disc) % SECTOR == 0
    assert struct.unpack("<II", disc[32 * SECTOR + 20 :][:8]) == (33, SECTOR)
    assert disc[34 * SECTOR :][: len(elf)] == elf and len(disc) == 35 * SECTOR
    (out / "synthetic-disc.iso").write_bytes(disc)
    titled = build_titled_header()
    # Where the upstream reader looks: the optional header table at 0x18 and
    # the title ID 12 bytes into the execution info it points to.
    assert struct.unpack(">II", titled[0x18:0x20]) == (0x00040006, 0x20)
    assert struct.unpack(">I", titled[0x2C:0x30])[0] == TITLE_ID and len(titled) == 0x38
    (out / "synthetic-titled.xex").write_bytes(titled)
    (out / "synthetic-titled-disc.iso").write_bytes(build_disc(titled))
    (out / "synthetic-invalid.xex").write_bytes(
        b"synthetic smoke-test fixture: not an Xbox 360 executable\n"
    )
    print(
        f"wrote synthetic-guest.xex ({len(elf)} bytes), synthetic-disc.iso "
        f"({len(disc)} bytes), synthetic-titled.xex ({len(titled)} bytes), "
        f"synthetic-titled-disc.iso and synthetic-invalid.xex to {out}"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
