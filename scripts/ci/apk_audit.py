#!/usr/bin/env python3
"""Xenia Fold 7 binary audit: GATE-C4 (16 KB ELF), GATE-C5 (zero SVE/SVE2/SME), GATE-C6 (no libvulkan DT_NEEDED)
plus APK-level native-lib packaging checks.

usage: apk_audit.py <app.apk | dir-with-.so | single.so> [--legacy-packaging]
env:   ANDROID_NDK_ROOT   (required for C5/C6, NDK r29 dir; llvm-objdump/llvm-readelf/llvm-nm are taken from it)
       XENIA_LLVM_BIN     (optional, directory with host-runnable LLVM 21 llvm-objdump/llvm-readelf/llvm-nm; overrides the NDK's)
       ANDROID_ZIPALIGN   (optional, path to build-tools 37 zipalign; adds 'zipalign -c -P 16 -v 4' to the APK check)
       CHECKS             comma list, default C4,C5,C6,APK
                            C4  = GATE-C4  every PT_LOAD p_align multiple of 0x4000 (16 KiB), AArch64 ELF64 only
                            C5  = GATE-C5  zero SVE/SVE2/SME instructions, zero undecodable words (llvm-objdump --mattr=+all)
                            C6  = GATE-C6  zero libvulkan in DT_NEEDED (and zero undefined vk* dynamic symbols)
                            APK = zip-level checks: arm64-v8a is the only ABI, legacy-packaging (DEFLATED) expectation, zipalign
                            REL = release-intended APKs only (not in the default): android:debuggable is not true, and no .so
                                  carries PGO instrumentation (__llvm_profile_* symbols or __llvm_prf_* sections)
                            ADT = libadrenotools (ADR-0013, not in the default): libadrenotools.so, libhook_impl.so and
                                  libmain_hook.so present (in an APK: under lib/arm64-v8a/ and DEFLATED, i.e. extracted
                                  into nativeLibraryDir), libmain_hook.so needs libhook_impl.so, none of the three needs
                                  libvulkan*, and no PT_LOAD of any .so is both writable and executable (EC-3)
                            LIC = APK only (not in the default): assets/licenses/THIRD_PARTY_NOTICES.md is packaged and
                                  not empty (the licence notices the app shows; AppSec M2)
exit:  0 = all green, 1 = at least one violation, 2 = usage / tool / environment error
"""
import os, re, struct, subprocess, sys, tempfile, zipfile, pathlib

PAGE = 0x4000
CHECKS = {c.strip() for c in os.environ.get("CHECKS", "C4,C5,C6,APK").split(",") if c.strip()}   # e.g. CHECKS=C5 for check-zero-sve.sh
KNOWN_CHECKS = {"C4", "C5", "C6", "APK", "REL", "ADT", "LIC"}
if not CHECKS <= KNOWN_CHECKS: sys.exit(f"apk_audit.py: unknown CHECKS {sorted(CHECKS - KNOWN_CHECKS)}")
# C4 and APK are pure Python, so they also run where only a Windows NDK exists (WSL). C5/C6 need LLVM 21 tools
# that run on this host: the NDK's, or XENIA_LLVM_BIN (a directory with llvm-objdump/llvm-readelf/llvm-nm).
OBJDUMP = READELF = NM = None
if CHECKS & {"C5", "C6"}:
    BIN = os.environ.get("XENIA_LLVM_BIN")
    _EXE = ".exe" if sys.platform == "win32" else ""
    if not BIN:
        NDK = os.environ.get("ANDROID_NDK_ROOT") or os.environ.get("ANDROID_NDK_HOME")
        if not NDK: sys.exit("apk_audit.py: ANDROID_NDK_ROOT not set (source /workspace/toolchains/env.sh)")
        _HOST = {"win32": "windows-x86_64", "darwin": "darwin-x86_64"}.get(sys.platform, "linux-x86_64")
        BIN = pathlib.Path(NDK) / "toolchains/llvm/prebuilt" / _HOST / "bin"
    OBJDUMP, READELF, NM = (str(pathlib.Path(BIN) / (t + _EXE)) for t in ("llvm-objdump", "llvm-readelf", "llvm-nm"))
    for _t in (OBJDUMP, READELF, NM):
        if not os.access(_t, os.X_OK): sys.exit(f"apk_audit.py: missing LLVM tool {_t}")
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

NOTICES_ASSET = "assets/licenses/THIRD_PARTY_NOTICES.md"
def check_notices(apk):
    z = zipfile.ZipFile(apk)
    try: info = z.getinfo(NOTICES_ASSET)
    except KeyError: return fail("LIC", apk, f"{NOTICES_ASSET} is not packaged")
    if info.file_size == 0: fail("LIC", NOTICES_ASSET, "empty")
    else: ok("LIC", NOTICES_ASSET, f"{info.file_size} bytes")

# ---------- E. release-intended APK: not debuggable, not PGO-instrumented ----------
# Pure Python (binary AndroidManifest.xml + ELF section/symbol tables), so it needs neither aapt2 nor the NDK.
DEBUGGABLE_ATTR = 0x0101000F
def _axml_strings(buf, off):
    count, _, flags, start = struct.unpack_from("<IIII", buf, off + 8)
    utf8 = bool(flags & 0x100); out = []
    for i in range(count):
        p = off + start + struct.unpack_from("<I", buf, off + 28 + 4 * i)[0]
        if utf8:
            p += 2 if buf[p] & 0x80 else 1                       # UTF-16 length, unused
            n = buf[p]; p += 1
            if n & 0x80: n = ((n & 0x7F) << 8) | buf[p]; p += 1
            out.append(buf[p:p + n].decode("utf-8", "replace"))
        else:
            n = struct.unpack_from("<H", buf, p)[0]; p += 2
            if n & 0x8000: n = ((n & 0x7FFF) << 16) | struct.unpack_from("<H", buf, p)[0]; p += 2
            out.append(buf[p:p + 2 * n].decode("utf-16-le", "replace"))
    return out
def manifest_debuggable(buf):
    """True, False, or None when <application> sets android:debuggable to something other than a literal boolean."""
    strings, resmap, pos = [], [], 8
    while pos + 8 <= len(buf):
        ctype, hsize, csize = struct.unpack_from("<HHI", buf, pos)
        if csize < 8: raise ValueError("corrupt binary manifest chunk")
        if ctype == 0x0001: strings = _axml_strings(buf, pos)
        elif ctype == 0x0180: resmap = list(struct.unpack_from(f"<{(csize - hsize) // 4}I", buf, pos + hsize))
        elif ctype == 0x0102:
            ext = pos + hsize
            name = struct.unpack_from("<I", buf, ext + 4)[0]
            astart, asize, acount = struct.unpack_from("<HHH", buf, ext + 8)
            if strings[name] == "application":
                for a in range(acount):
                    at = ext + astart + a * asize
                    aname = struct.unpack_from("<I", buf, at + 4)[0]
                    is_dbg = (aname < len(resmap) and resmap[aname] == DEBUGGABLE_ATTR) or strings[aname] == "debuggable"
                    if is_dbg:
                        dtype, data = buf[at + 15], struct.unpack_from("<I", buf, at + 16)[0]
                        return (data != 0) if dtype == 0x12 else None
                return False
        pos += csize
    return False
def elf_profile_markers(path):
    """Names of __llvm_prf_* sections and defined __llvm_profile_* symbols (.dynsym and .symtab)."""
    with open(path, "rb") as fh: d = fh.read()
    if d[:4] != b"\x7fELF" or d[4] != 2: return []
    shoff, = struct.unpack_from("<Q", d, 0x28); shentsize, shnum, shstrndx = struct.unpack_from("<HHH", d, 0x3A)
    sh = [struct.unpack_from("<IIQQQQIIQQ", d, shoff + i * shentsize) for i in range(shnum)]
    def cstr(off): return d[off:d.index(b"\0", off)].decode("latin-1")
    shstr = sh[shstrndx][4] if shnum else 0
    hits = [cstr(shstr + s[0]) for s in sh if cstr(shstr + s[0]).startswith("__llvm_prf_")]
    for s in sh:
        if s[1] not in (2, 11): continue                          # SHT_SYMTAB, SHT_DYNSYM
        strtab = sh[s[6]][4]
        for o in range(s[4], s[4] + s[5], 24):
            st_name, _, _, st_shndx = struct.unpack_from("<IBBH", d, o)
            n = cstr(strtab + st_name)
            if st_shndx != 0 and n.startswith("__llvm_profile_"): hits.append(n)
    return sorted(set(hits))
def check_release(apk):
    z = zipfile.ZipFile(apk)
    try: dbg = manifest_debuggable(z.read("AndroidManifest.xml"))
    except (KeyError, ValueError, IndexError, struct.error) as e: return fail("REL", apk, f"cannot read binary AndroidManifest.xml: {e}")
    if dbg is None: fail("REL", apk, "android:debuggable is not a literal boolean; refusing a release-intended APK")
    elif dbg: fail("REL", apk, 'android:debuggable="true" (a -PxeniaPgo=generate or debug build) must not be signed for release')
    else: ok("REL", apk, "not debuggable")
def check_release_so(path, name):
    markers = elf_profile_markers(path)
    if markers: fail("REL", name, f"PGO-instrumented (-Cprofile-generate): {markers[:6]}")
    else: ok("REL", name, "no __llvm_profile_* / __llvm_prf_* markers")

# ---------- F. libadrenotools packaging and W^X (ADR-0013) ----------
# Pure Python (program headers and PT_DYNAMIC), so it needs no NDK either.
ADT_LIBS = ("libadrenotools.so", "libhook_impl.so", "libmain_hook.so")
PF_X, PF_W, PT_LOAD, PT_DYNAMIC, DT_NEEDED, DT_STRTAB = 1, 2, 1, 2, 1, 5
def elf_phdrs(d):
    """[(p_type, p_flags, p_offset, p_vaddr, p_filesz)] of an ELF64 little-endian image (bytes of at least the headers)."""
    if d[:4] != b"\x7fELF" or d[4] != 2 or d[5] != 1: raise ValueError("not an ELF64 little-endian file")
    e_phoff, = struct.unpack_from("<Q", d, 32); e_phentsize, e_phnum = struct.unpack_from("<HH", d, 54)
    return [(t, f, o, v, sz) for t, f, o, v, _paddr, sz in
            (struct.unpack_from("<IIQQQQ", d, e_phoff + i * e_phentsize) for i in range(e_phnum))]
def elf_needed(path):
    with open(path, "rb") as fh: d = fh.read()
    ph = elf_phdrs(d); dyn = [p for p in ph if p[0] == PT_DYNAMIC]
    if not dyn: return []
    def off_of(vaddr):
        for t, _, o, v, sz in ph:
            if t == PT_LOAD and v <= vaddr < v + sz: return vaddr - v + o
        raise ValueError(f"vaddr {vaddr:#x} is not in any PT_LOAD")
    tags = []
    for o in range(dyn[0][2], dyn[0][2] + dyn[0][4], 16):
        tag, val = struct.unpack_from("<qQ", d, o)
        if tag == 0: break
        tags.append((tag, val))
    strtab = [v for t, v in tags if t == DT_STRTAB]
    if not strtab: raise ValueError("PT_DYNAMIC has no DT_STRTAB")
    base = off_of(strtab[0])
    return [d[base + v:d.index(b"\0", base + v)].decode("latin-1") for t, v in tags if t == DT_NEEDED]
def check_wx(path, name):
    try:
        with open(path, "rb") as fh:
            head = fh.read(64)
            e_phoff, = struct.unpack_from("<Q", head, 32); e_phentsize, e_phnum = struct.unpack_from("<HH", head, 54)
            fh.seek(0); ph = elf_phdrs(fh.read(e_phoff + e_phentsize * e_phnum))
    except (ValueError, struct.error) as e: return fail("ADT", name, f"cannot read program headers: {e}")
    rwx = [hex(v) for t, f, _, v, _ in ph if t == PT_LOAD and f & PF_W and f & PF_X]
    if rwx: fail("ADT", name, f"PT_LOAD both writable and executable at vaddr {rwx} (EC-3)")
    else: ok("ADT", name, "no W+X PT_LOAD")
def check_adt_zip(apk):
    z = zipfile.ZipFile(apk); names = {i.filename: i for i in z.infolist()}
    for lib in ADT_LIBS:
        i = names.get(f"lib/arm64-v8a/{lib}")
        if i is None: fail("ADT", f"lib/arm64-v8a/{lib}", "missing: libadrenotools cannot load the hooked Vulkan loader")
        elif i.compress_type == zipfile.ZIP_STORED:
            fail("ADT", i.filename, "STORED: not extracted into nativeLibraryDir, so libadrenotools cannot find its hooks (useLegacyPackaging = true)")
        else: ok("ADT", i.filename, "present, deflated (extracted into nativeLibraryDir at install)")
def check_adt_needed(found, require_all):
    """found: {basename: [paths]} for the ADT_LIBS present in the target."""
    for lib in ADT_LIBS:
        if lib not in found:
            if require_all: fail("ADT", lib, "missing from the target")
            continue
        for p in found[lib]:
            try: needed = elf_needed(p)
            except (OSError, ValueError, struct.error, IndexError) as e: fail("ADT", lib, f"cannot read DT_NEEDED: {e}"); continue
            vk = [n for n in needed if n.startswith("libvulkan")]
            if vk: fail("ADT", lib, f"needs {vk}; libadrenotools must open the system loader at run time only (GATE-C6)")
            elif lib == "libmain_hook.so" and "libhook_impl.so" not in needed:
                fail("ADT", lib, f"does not need libhook_impl.so (NEEDED={needed})")
            else: ok("ADT", lib, "NEEDED=" + ",".join(needed))

def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]; legacy = "--legacy-packaging" in sys.argv
    if len(args) != 1:
        print(__doc__, file=sys.stderr); sys.exit(2)
    if not pathlib.Path(args[0]).exists(): print(f"apk_audit.py: no such path {args[0]}", file=sys.stderr); sys.exit(2)
    src = pathlib.Path(args[0])
    with tempfile.TemporaryDirectory() as td:
        if src.is_file() and zipfile.is_zipfile(src):
            if "APK" in CHECKS: check_zip(str(src), legacy)
            if "REL" in CHECKS: check_release(str(src))
            if "ADT" in CHECKS: check_adt_zip(str(src))
            if "LIC" in CHECKS: check_notices(str(src))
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
            if "REL" in CHECKS: check_release_so(so, name)
            if "ADT" in CHECKS: check_wx(so, name)
        if "ADT" in CHECKS:
            single = src.is_file() and not zipfile.is_zipfile(src)
            in_apk = src.is_file() and not single
            found = {}
            for so in libs:
                if so.name in ADT_LIBS and (not in_apk or so.parent.name == "arm64-v8a"):
                    found.setdefault(so.name, []).append(so)
            # A directory must hold all three (check_adt_zip already reports a missing APK entry); a single .so is
            # checked for what it is.
            check_adt_needed(found, require_all=not single and not in_apk)
    print(f"\n{len(failures)} violation(s)"); sys.exit(1 if failures else 0)
main()
