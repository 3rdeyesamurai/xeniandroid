#!/usr/bin/env python3
"""Xenia Fold 7 binary audit: GATE-C4 (16 KB ELF), GATE-C5 (zero SVE/SVE2/SME), GATE-C6 (no libvulkan DT_NEEDED)
plus APK-level native-lib packaging checks.

usage: apk_audit.py <app.apk | dir-with-.so | single.so> [--legacy-packaging]
env:   ANDROID_NDK_ROOT   (required, NDK r29 dir; llvm-objdump/llvm-readelf/llvm-nm are taken from it)
       ANDROID_ZIPALIGN   (optional, path to build-tools 37 zipalign; adds 'zipalign -c -P 16 -v 4' to the APK check)
       CHECKS             comma list, default C4,C5,C6,APK
                            C4  = GATE-C4  every PT_LOAD p_align multiple of 0x4000 (16 KiB), AArch64 ELF64 only
                            C5  = GATE-C5  zero SVE/SVE2/SME instructions, zero undecodable words (llvm-objdump --mattr=+all)
                            C6  = GATE-C6  zero libvulkan in DT_NEEDED (and zero undefined vk* dynamic symbols)
                            APK = zip-level checks: arm64-v8a is the only ABI, legacy-packaging (DEFLATED) expectation, zipalign
exit:  0 = all green, 1 = at least one violation, 2 = usage / tool / environment error
"""
import os, re, struct, subprocess, sys, tempfile, zipfile, pathlib

PAGE = 0x4000
NDK = os.environ.get("ANDROID_NDK_ROOT") or os.environ.get("ANDROID_NDK_HOME")
if not NDK: sys.exit("apk_audit.py: ANDROID_NDK_ROOT not set (source /workspace/toolchains/env.sh)")
_HOST = {"win32": "windows-x86_64", "darwin": "darwin-x86_64"}.get(sys.platform, "linux-x86_64")
_EXE = ".exe" if sys.platform == "win32" else ""
BIN = pathlib.Path(NDK) / "toolchains/llvm/prebuilt" / _HOST / "bin"
OBJDUMP, READELF, NM = (str(BIN / (t + _EXE)) for t in ("llvm-objdump", "llvm-readelf", "llvm-nm"))
for _t in (OBJDUMP, READELF, NM):
    if not os.access(_t, os.X_OK): sys.exit(f"apk_audit.py: missing NDK tool {_t}")

CHECKS = {c.strip() for c in os.environ.get("CHECKS", "C4,C5,C6,APK").split(",") if c.strip()}   # e.g. CHECKS=C5 for check-zero-sve.sh
if not CHECKS <= {"C4", "C5", "C6", "APK"}: sys.exit(f"apk_audit.py: unknown CHECKS {sorted(CHECKS - {'C4','C5','C6','APK'})}")
failures = []
def fail(check, f, msg):
    failures.append((check, f, msg)); print(f"FAIL [{check}] {f}: {msg}")
def ok(check, f, msg=""):
    print(f"ok   [{check}] {f} {msg}")

# ---------- A. 16 KB ELF alignment (GATE-C4) ----------
def check_elf_align(path, name):
    with open(path, "rb") as fh:
        eh = fh.read(64)
        if eh[:4] != b"\x7fELF": return fail("C4", name, "not an ELF file")
        if eh[4] != 2 or eh[5] != 1: return fail("C4", name, "not ELF64 little-endian")
        e_machine = struct.unpack_from("<H", eh, 18)[0]
        if e_machine != 183: return fail("C4", name, f"e_machine={e_machine}, expected 183 (AArch64)")
        e_phoff, = struct.unpack_from("<Q", eh, 32); e_phentsize, e_phnum = struct.unpack_from("<HH", eh, 54)
        fh.seek(e_phoff); loads = []
        for _ in range(e_phnum):
            p_type, p_flags, p_off, p_vaddr, p_paddr, p_filesz, p_memsz, p_align = struct.unpack("<IIQQQQQQ", fh.read(e_phentsize)[:56])
            if p_type == 1: loads.append((p_off, p_vaddr, p_align))
    if not loads: return fail("C4", name, "no PT_LOAD segments")
    bad = [(hex(a), hex(o), hex(v)) for o, v, a in loads if a < PAGE or a % PAGE or (o - v) % a]
    if bad: fail("C4", name, f"PT_LOAD align/offset not 16KB-clean (align,off,vaddr)={bad}")
    else: ok("C4", name, "PT_LOAD align=" + ",".join(hex(a) for _, _, a in loads))

# ---------- B. zero SVE / SVE2 / SME instructions (GATE-C5) ----------
# Parsed from llvm-objdump text:  "    4590: d65f03c0     \t<mnemonic>\t<operands> // comment".
# Detection is done on OPERANDS/MNEMONICS only, after stripping "<symbol>" annotations and "//" comments,
# so symbol names such as <z0_symbol_neon> or <p0_dot> can never match.
INSN = re.compile(r"^\s+[0-9a-f]+:\s+([0-9a-f]{8})\s+(.*)$")
# Data words an assembler literal pool leaves in .text. FFmpeg's libavutil/aarch64/tx_float_neon.S
# loads FFT lengths with `ldr w5, =imm`; the pool sits after ff_tx_fft_sr_ns_float_neon. These exact
# words decode as no instruction at all, so they cannot hide SVE. Any other undecodable word fails.
LITERAL_POOL_WORDS = {"0001a000", "00034000", "00068000", "0001ffe4"}
SVE_REG = re.compile(r"(?<![A-Za-z0-9_.#])(?:z(?:[0-9]|[12][0-9]|3[01])(?![0-9A-Za-z_])"      # z0..z31 (also z0.s, z0[1])
                     r"|p(?:[0-9]|1[0-5])(?![0-9A-Za-z_])"                                      # p0..p15 (also p0.b, p0/z, p0/m)
                     r"|pn(?:[0-9]|1[0-5])(?![0-9A-Za-z_])"                                     # predicate-as-counter (SVE2.1/SME2)
                     r"|za(?:[0-9]+[hv]?)?(?![0-9A-Za-z_])|zt0(?![0-9A-Za-z_]))")                # SME ZA / ZT0
SVE_MNEM = re.compile(r"^(?:rdvl|addvl|addpl|rdsvl|addsvl|addspl|ctermeq|ctermne|rdffr|setffr|smstart|smstop"
                      r"|cnt[bhwd]|cnt[bhwd]|(?:sq|uq)?(?:inc|dec)[bhwdp]|cntp|ptrues?|pfalse"
                      r"|while(?:lt|le|lo|ls|gt|ge|hi|hs|rw|wr))$")
def scan_sve(path, name):
    cmd = [OBJDUMP, "-d", "--mattr=+all", str(path)]
    p = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, errors="replace")
    n = sve = unknown = pool = 0; hits = []
    for line in p.stdout:
        m = INSN.match(line)
        if not m: continue
        raw = m.group(1); body = m.group(2).split("//", 1)[0]
        if body.lstrip().startswith(("<unknown>", ".inst")):      # before "<symbol>" stripping, which would erase it
            n += 1
            if raw in LITERAL_POOL_WORDS: pool += 1
            else: unknown += 1; hits.append(("UNDECODABLE", line.strip()))
            continue
        body = re.sub(r"<[^>]*>", "", body).strip()
        if not body: continue
        n += 1
        mnem, _, ops = body.partition("\t") if "\t" in body else body.partition(" ")
        mnem = mnem.strip(); ops = ops.strip()
        if SVE_MNEM.match(mnem) or SVE_REG.search(ops):
            sve += 1
            if len(hits) < 8: hits.append(("SVE", line.strip()))
    err = p.stderr.read(); rc = p.wait()
    if rc != 0: return fail("C5", name, f"llvm-objdump exit {rc}: {err[:200]}")
    if n == 0: return fail("C5", name, "disassembly produced 0 instructions (no .text? wrong tool?)")
    if sve or unknown:
        fail("C5", name, f"{sve} SVE/SVE2/SME insns, {unknown} undecodable words in {n} insns; first hits: " + " | ".join(f"{k}: {v}" for k, v in hits[:5]))
    else: ok("C5", name, f"{n} insns scanned, 0 SVE/SVE2/SME" + (f", {pool} literal-pool data words" if pool else ""))

# ---------- C. no direct libvulkan DT_NEEDED (GATE-C6) ----------
NEEDED = re.compile(r"\(NEEDED\)\s+Shared library: \[(.+?)\]")
def check_vulkan(path, name):
    dyn = subprocess.run([READELF, "-d", str(path)], capture_output=True, text=True)
    needed = NEEDED.findall(dyn.stdout)
    bad = [n for n in needed if re.match(r"^libvulkan(\.so(\.[0-9]+)*)?$", n)]
    # belt and braces: undefined dynamic symbols vkXxx mean prototypes were linked (VK_NO_PROTOTYPES missing)
    nm = subprocess.run([NM, "-D", "--undefined-only", str(path)], capture_output=True, text=True).stdout
    vk = sorted({l.split()[-1].split("@")[0] for l in nm.splitlines() if re.match(r"^\s*U\s+vk[A-Z]", l)})
    if bad or vk: fail("C6", name, f"DT_NEEDED={bad} undefined vk* symbols={vk[:6]}")
    else: ok("C6", name, "NEEDED=" + ",".join(needed))

# ---------- D. APK packaging of native libs ----------
def check_zip(apk, legacy):
    z = zipfile.ZipFile(apk)
    so = [i for i in z.infolist() if i.filename.startswith("lib/") and i.filename.endswith(".so")]
    abis = {i.filename.split("/")[1] for i in so}
    if abis != {"arm64-v8a"}: fail("APK", apk, f"ABI dirs {sorted(abis)}; expected exactly ['arm64-v8a']")
    with open(apk, "rb") as fh:
        for i in so:
            fh.seek(i.header_offset); lh = fh.read(30)
            nlen, xlen = struct.unpack_from("<HH", lh, 26); data_off = i.header_offset + 30 + nlen + xlen
            stored = i.compress_type == zipfile.ZIP_STORED
            if legacy and stored: fail("APK", i.filename, "STORED but useLegacyPackaging=true expects DEFLATED (extracted at install)")
            elif stored and data_off % PAGE: fail("APK", i.filename, f"stored .so data offset {data_off} not 16KB aligned")
            else: ok("APK", i.filename, "stored@%d (16KB-aligned)" % data_off if stored else "deflated (legacy packaging, install-time extraction; zip alignment N/A)")
    za = os.environ.get("ANDROID_ZIPALIGN")
    if za:
        r = subprocess.run([za, "-c", "-P", "16", "-v", "4", apk], capture_output=True, text=True)
        out = (r.stdout + r.stderr).strip()
        if r.returncode == 0: ok("APK", "zipalign -c -P 16 -v 4", out.splitlines()[-1])
        else: fail("APK", "zipalign -c -P 16 -v 4", out[-300:])

def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]; legacy = "--legacy-packaging" in sys.argv
    if len(args) != 1:
        print(__doc__, file=sys.stderr); sys.exit(2)
    if not pathlib.Path(args[0]).exists(): print(f"apk_audit.py: no such path {args[0]}", file=sys.stderr); sys.exit(2)
    src = pathlib.Path(args[0])
    with tempfile.TemporaryDirectory() as td:
        if src.is_file() and zipfile.is_zipfile(src):
            if "APK" in CHECKS: check_zip(str(src), legacy)
            zipfile.ZipFile(src).extractall(td, members=[n for n in zipfile.ZipFile(src).namelist() if n.startswith("lib/") and n.endswith(".so")])
            root = pathlib.Path(td)
        elif src.is_file(): root = src.parent
        else: root = src
        libs = [src] if (src.is_file() and not zipfile.is_zipfile(src)) else sorted(root.rglob("*.so"))
        if not libs: fail("APK", str(src), "no .so files found")
        for so in libs:
            name = str(so.relative_to(root))
            if "C4" in CHECKS: check_elf_align(so, name)
            if "C6" in CHECKS: check_vulkan(so, name)
            if "C5" in CHECKS: scan_sve(so, name)
    print(f"\n{len(failures)} violation(s)"); sys.exit(1 if failures else 0)
main()
