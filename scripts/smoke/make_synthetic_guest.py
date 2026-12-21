#!/usr/bin/env python3
"""Writes the two synthetic launch fixtures for the emulator smoke test.

synthetic-guest.xex    A 32-bit big-endian PowerPC ELF holding the hand-assembled
                       program below. Upstream picks the loader by file magic, so
                       the .xex name only makes the library list it. The program
                       has no imports; it reports through the guest `sc`
                       instruction, which the core logs as
                       "Unhandled syscall <r0>!":
                         sum of 1..100          -> Unhandled syscall 5050!
                         7 * 6 through the stack -> Unhandled syscall 42!
                       and then spins, so the title stays in the running state.
synthetic-invalid.xex  Plain text. The core must refuse it.

Neither file contains anything from a real title.

usage: make_synthetic_guest.py <output-dir>
"""
import struct
import sys
from pathlib import Path

LOAD_ADDRESS = 0x82000000
CODE_OFFSET = 0x100
PAGE = 0x10000  # page size of the guest heap that holds images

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
    (out / "synthetic-invalid.xex").write_bytes(
        b"synthetic smoke-test fixture: not an Xbox 360 executable\n"
    )
    print(f"wrote synthetic-guest.xex ({len(elf)} bytes) and synthetic-invalid.xex to {out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
